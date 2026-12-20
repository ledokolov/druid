//! Обновление одной кнопкой.
//!
//! 1. Скачиваем `latest.json` (адрес задаётся при сборке: `DRUID_UPDATE_URL`).
//! 2. Если версия новее нашей — скачиваем файл для своей платформы.
//! 3. Проверяем размер, SHA-256 и подпись Ed25519. Открытый ключ вшит в сборку
//!    (`DRUID_UPDATE_PUBKEY`), закрытый есть только у того, кто выпускает релизы.
//!    Без верной подписи ничего не устанавливается — даже если подменён весь сервер.
//! 4. Кладём новый файл рядом со старым и атомарно переименовываем поверх.
//! 5. Перезапускаемся; сессия сохранена, так что вкладки те же.

use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    time::Duration,
};

use ed25519_dalek::{Signature, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Больше этого не скачиваем, что бы ни писал сервер.
const MAX_DOWNLOAD: u64 = 200 * 1024 * 1024;
const MAX_MANIFEST: u64 = 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Asset {
    pub url: String,
    /// SHA-256 файла, hex.
    pub sha256: String,
    pub size: u64,
    /// Подпись Ed25519 строки [`signed_message`], hex.
    pub signature: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Manifest {
    pub version: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub pub_date: String,
    pub platforms: std::collections::BTreeMap<String, Asset>,
}

/// Состояние обновления для интерфейса.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Status {
    /// Ещё не проверяли.
    #[default]
    Idle,
    /// Сборка без адреса или ключа обновлений.
    Disabled,
    Checking,
    UpToDate,
    Available { version: String, notes: String },
    Downloading { version: String, percent: u8 },
    /// Файл проверен и установлен, идёт перезапуск.
    Restarting { version: String },
    Error { message: String, version: Option<String> },
}

/// Найденное обновление.
#[derive(Debug, Clone, PartialEq)]
pub struct Available {
    pub version: String,
    pub notes: String,
    pub asset: Asset,
}

/// Что подписывается: версия, платформа, хеш и размер. Подпись от одной платформы
/// или версии не подойдёт к другой — старый файл нельзя выдать за новый.
pub fn signed_message(version: &str, platform: &str, sha256: &str, size: u64) -> String {
    format!("druid-update\n{version}\n{platform}\n{}\n{size}", sha256.to_ascii_lowercase())
}

// ---------- настройки сборки ----------

/// Адрес `latest.json`. Переменная окружения при запуске — для проверки на своём сервере;
/// подпись при этом всё равно проверяется вшитым ключом.
pub fn manifest_url() -> Option<String> {
    std::env::var("DRUID_UPDATE_URL")
        .ok()
        .or_else(|| option_env!("DRUID_UPDATE_URL").map(String::from))
        .filter(|u| !u.trim().is_empty())
}

fn public_key() -> Option<VerifyingKey> {
    let hex = option_env!("DRUID_UPDATE_PUBKEY")?;
    let bytes: [u8; 32] = decode_hex(hex)?.try_into().ok()?;
    VerifyingKey::from_bytes(&bytes).ok()
}

/// Обновления работают, только если сборке задали и адрес, и ключ.
pub fn configured() -> bool {
    manifest_url().is_some() && public_key().is_some()
}

/// Платформа в `latest.json`: `macos-aarch64`, `windows-x86_64`, `linux-x86_64`,
/// `linux-x86_64-appimage`.
pub fn platform() -> String {
    let os = match std::env::consts::OS {
        "macos" => "macos",
        "windows" => "windows",
        other => other,
    };
    let mut p = format!("{os}-{}", std::env::consts::ARCH);
    if cfg!(target_os = "linux") && std::env::var_os("APPIMAGE").is_some() {
        p.push_str("-appimage");
    }
    p
}

// ---------- версии ----------

fn parse_version(v: &str) -> Option<(u64, u64, u64)> {
    let v = v.trim().trim_start_matches('v');
    let v = v.split(['-', '+']).next()?;
    let mut parts = v.split('.').map(|p| p.parse::<u64>().ok());
    Some((parts.next()??, parts.next().flatten().unwrap_or(0), parts.next().flatten().unwrap_or(0)))
}

pub fn is_newer(candidate: &str, current: &str) -> bool {
    match (parse_version(candidate), parse_version(current)) {
        (Some(a), Some(b)) => a > b,
        _ => false,
    }
}

// ---------- сеть ----------

/// Только https; http — лишь для локального сервера при проверке.
fn allowed_url(url: &str) -> bool {
    if url.starts_with("https://") {
        return true;
    }
    let Some(rest) = url.strip_prefix("http://") else { return false };
    let host = rest.split(['/', ':']).next().unwrap_or("");
    matches!(host, "127.0.0.1" | "localhost" | "[::1]")
}

fn fetch(url: &str, limit: u64, timeout: Duration, mut progress: impl FnMut(u64)) -> Result<Vec<u8>, String> {
    if !allowed_url(url) {
        return Err("адрес обновления должен быть https".into());
    }
    let response = crate::net::agent()
        .get(url)
        .config()
        .timeout_global(Some(timeout))
        .http_status_as_error(false)
        .build()
        .call()
        .map_err(|e| format!("нет связи с сервером обновлений ({e})"))?;
    let status = response.status().as_u16();
    if status != 200 {
        return Err(format!("сервер обновлений ответил {status}"));
    }
    let mut reader = response.into_body().into_reader().take(limit + 1);
    let mut out = Vec::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = reader.read(&mut buf).map_err(|e| format!("загрузка прервалась ({e})"))?;
        if n == 0 {
            break;
        }
        out.extend_from_slice(&buf[..n]);
        if out.len() as u64 > limit {
            return Err("файл обновления больше ожидаемого".into());
        }
        progress(out.len() as u64);
    }
    Ok(out)
}

/// Есть ли версия новее нашей.
pub fn check() -> Result<Option<Available>, String> {
    let url = manifest_url().ok_or("обновления не настроены для этой сборки")?;
    let body = fetch(&url, MAX_MANIFEST, Duration::from_secs(20), |_| {})?;
    let manifest: Manifest = serde_json::from_slice(&body).map_err(|_| "latest.json повреждён".to_string())?;
    pick(manifest, &platform(), VERSION)
}

fn pick(manifest: Manifest, platform: &str, current: &str) -> Result<Option<Available>, String> {
    if !is_newer(&manifest.version, current) {
        return Ok(None);
    }
    let asset = manifest
        .platforms
        .get(platform)
        .cloned()
        .ok_or_else(|| format!("в версии {} нет сборки для {platform}", manifest.version))?;
    Ok(Some(Available { version: manifest.version, notes: manifest.notes, asset }))
}

/// Скачать и проверить. `progress` получает проценты 0–100.
pub fn download(update: &Available, mut progress: impl FnMut(u8)) -> Result<Vec<u8>, String> {
    let asset = &update.asset;
    if asset.size == 0 || asset.size > MAX_DOWNLOAD {
        return Err("неверный размер файла обновления".into());
    }
    let size = asset.size;
    let bytes = fetch(&asset.url, size, Duration::from_secs(600), |n| progress((n * 100 / size).min(100) as u8))?;
    let key = public_key().ok_or("в сборке нет ключа проверки обновлений")?;
    verify(&bytes, &update.version, &platform(), asset, &key)?;
    Ok(bytes)
}

/// Размер, хеш и подпись. Подпись проверяется строго (verify_strict).
pub fn verify(bytes: &[u8], version: &str, platform: &str, asset: &Asset, key: &VerifyingKey) -> Result<(), String> {
    if bytes.len() as u64 != asset.size {
        return Err("размер файла обновления не совпал".into());
    }
    let digest = hex(&Sha256::digest(bytes));
    if !digest.eq_ignore_ascii_case(asset.sha256.trim()) {
        return Err("контрольная сумма обновления не совпала".into());
    }
    let sig: [u8; 64] = decode_hex(&asset.signature)
        .and_then(|b| b.try_into().ok())
        .ok_or("подпись обновления повреждена")?;
    key.verify_strict(signed_message(version, platform, &digest, asset.size).as_bytes(), &Signature::from_bytes(&sig))
        .map_err(|_| "подпись обновления не прошла проверку".to_string())
}

// ---------- установка ----------

/// Что заменяем: AppImage целиком или свой исполняемый файл.
pub fn install_target() -> Result<PathBuf, String> {
    #[cfg(target_os = "linux")]
    if let Some(appimage) = std::env::var_os("APPIMAGE") {
        return Ok(PathBuf::from(appimage));
    }
    let exe = std::env::current_exe().map_err(|e| format!("не найден файл программы ({e})"))?;
    Ok(fs::canonicalize(&exe).unwrap_or(exe))
}

/// Положить новый файл на место старого. Сначала пишем рядом во временный файл —
/// при сбое старая версия остаётся целой.
pub fn install(bytes: &[u8], target: &Path) -> Result<(), String> {
    let dir = target.parent().ok_or("неверный путь к программе")?;
    let name = target.file_name().ok_or("неверный путь к программе")?.to_string_lossy();
    let tmp = dir.join(format!(".{name}.update"));
    let denied = |e: std::io::Error| {
        if e.kind() == std::io::ErrorKind::PermissionDenied {
            "нет прав на запись в папку программы — обновите Druid через пакетный менеджер или установщик".to_string()
        } else {
            format!("не удалось записать обновление ({e})")
        }
    };
    fs::write(&tmp, bytes).map_err(denied)?;
    if let Ok(meta) = fs::metadata(target) {
        let _ = fs::set_permissions(&tmp, meta.permissions());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o755));
    }
    // Windows не даёт перезаписать запущенный exe, но даёт переименовать его.
    #[cfg(windows)]
    {
        let old = old_path(target);
        let _ = fs::remove_file(&old);
        fs::rename(target, &old).map_err(denied)?;
        if let Err(e) = fs::rename(&tmp, target) {
            let _ = fs::rename(&old, target);
            return Err(denied(e));
        }
        Ok(())
    }
    // macOS: файл внутри подписанного .app. После замены бандл подписывается заново,
    // иначе его подпись не сойдётся и система может счесть программу повреждённой.
    // Не вышло — возвращаем прежнюю версию.
    #[cfg(target_os = "macos")]
    if let Some(bundle) = app_bundle(target) {
        // Запасная копия — вне бандла: лишний файл внутри испортил бы новую подпись.
        let backup = std::env::temp_dir().join(format!("druid-update-backup-{}", std::process::id()));
        fs::copy(target, &backup).map_err(denied)?;
        if let Err(e) = fs::rename(&tmp, target) {
            let _ = fs::remove_file(&tmp);
            let _ = fs::remove_file(&backup);
            return Err(denied(e));
        }
        let signed = std::process::Command::new("/usr/bin/codesign")
            .args(["--force", "--deep", "--sign", "-"])
            .arg(&bundle)
            .output()
            .map_err(|e| e.to_string())
            .and_then(|o| if o.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&o.stderr).trim().to_string()) });
        return match signed {
            Ok(()) => {
                let _ = fs::remove_file(&backup);
                Ok(())
            }
            Err(e) => {
                let _ = fs::copy(&backup, target);
                let _ = fs::remove_file(&backup);
                Err(format!("не удалось подписать обновлённую программу ({e})"))
            }
        };
    }
    #[cfg(not(windows))]
    {
        let result = fs::rename(&tmp, target).map_err(denied);
        if result.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        result
    }
}

/// Папка `Druid.app`, если программа запущена из бандла: `…/Druid.app/Contents/MacOS/druid`.
#[cfg(target_os = "macos")]
fn app_bundle(target: &Path) -> Option<PathBuf> {
    let macos = target.parent()?;
    let contents = macos.parent()?;
    let bundle = contents.parent()?;
    let ok = macos.file_name()? == "MacOS"
        && contents.file_name()? == "Contents"
        && bundle.extension().is_some_and(|e| e.eq_ignore_ascii_case("app"));
    ok.then(|| bundle.to_path_buf())
}

#[cfg(windows)]
fn old_path(target: &Path) -> PathBuf {
    let mut s = target.as_os_str().to_owned();
    s.push(".old");
    PathBuf::from(s)
}

/// При запуске: убрать файл прошлой версии (только Windows его оставляет).
pub fn cleanup() {
    #[cfg(windows)]
    if let Ok(target) = install_target() {
        let _ = fs::remove_file(old_path(&target));
    }
}

/// Запустить новую версию с теми же аргументами.
pub fn relaunch(target: &Path) -> Result<(), String> {
    // Новая версия открывает те же вкладки, что бы ни стояло в «При запуске».
    let args = std::env::args_os().skip(1).filter(|a| a != crate::app::RESTORE_FLAG);
    std::process::Command::new(target)
        .args(args)
        .arg(crate::app::RESTORE_FLAG)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("не удалось перезапустить ({e})"))
}

// ---------- hex ----------

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn decode_hex(s: &str) -> Option<Vec<u8>> {
    let s = s.trim();
    if s.len() % 2 != 0 {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok()).collect()
}

// ---------- для `druid --update` ----------

/// Проверить, скачать и установить без окна. Печатает, что происходит.
pub fn run_cli() -> i32 {
    println!("Druid {VERSION}, платформа {}", platform());
    if !configured() {
        eprintln!("Обновления не настроены для этой сборки.");
        return 2;
    }
    let update = match check() {
        Ok(Some(u)) => u,
        Ok(None) => {
            println!("Установлена последняя версия.");
            return 0;
        }
        Err(e) => {
            eprintln!("Ошибка: {e}");
            return 1;
        }
    };
    println!("Доступна версия {}. Скачиваю…", update.version);
    let result = download(&update, |_| {}).and_then(|bytes| {
        let target = install_target()?;
        install(&bytes, &target)?;
        Ok(target)
    });
    match result {
        Ok(target) => {
            println!("Готово: {} обновлён до {}.", target.display(), update.version);
            0
        }
        Err(e) => {
            eprintln!("Ошибка: {e}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    fn signed(bytes: &[u8], version: &str, platform: &str, key: &SigningKey) -> Asset {
        let sha256 = hex(&Sha256::digest(bytes));
        let size = bytes.len() as u64;
        let sig = key.sign(signed_message(version, platform, &sha256, size).as_bytes());
        Asset { url: "https://example.com/druid".into(), sha256, size, signature: hex(&sig.to_bytes()) }
    }

    #[test]
    fn versions() {
        assert!(is_newer("0.2.0", "0.1.9"));
        assert!(is_newer("v1.0", "0.9.9"));
        assert!(is_newer("0.1.10", "0.1.9"));
        assert!(!is_newer("0.1.0", "0.1.0"));
        assert!(!is_newer("0.0.9", "0.1.0"));
        assert!(!is_newer("мусор", "0.1.0"));
    }

    #[test]
    fn hex_roundtrip_and_urls() {
        assert_eq!(decode_hex(&hex(&[0, 15, 255])).unwrap(), vec![0, 15, 255]);
        assert!(decode_hex("abc").is_none() && decode_hex("zz").is_none());
        assert!(allowed_url("https://github.com/x"));
        assert!(allowed_url("http://127.0.0.1:8767/latest.json"));
        assert!(!allowed_url("http://evil.example.com/latest.json"));
        assert!(!allowed_url("file:///etc/passwd"));
    }

    #[test]
    fn signature_checks() {
        let key = SigningKey::from_bytes(&[7u8; 32]);
        let other = SigningKey::from_bytes(&[8u8; 32]);
        let bytes = b"new druid binary".to_vec();
        let asset = signed(&bytes, "0.2.0", "macos-aarch64", &key);
        let vk = key.verifying_key();
        assert!(verify(&bytes, "0.2.0", "macos-aarch64", &asset, &vk).is_ok());
        // Подмена файла, версии, платформы или ключа — отказ.
        assert!(verify(b"new druid binarY", "0.2.0", "macos-aarch64", &asset, &vk).is_err());
        assert!(verify(&bytes, "0.3.0", "macos-aarch64", &asset, &vk).is_err());
        assert!(verify(&bytes, "0.2.0", "windows-x86_64", &asset, &vk).is_err());
        assert!(verify(&bytes, "0.2.0", "macos-aarch64", &signed(&bytes, "0.2.0", "macos-aarch64", &other), &vk).is_err());
        let mut tampered = asset.clone();
        tampered.size += 1;
        assert!(verify(&bytes, "0.2.0", "macos-aarch64", &tampered, &vk).is_err());
    }

    #[test]
    fn picks_platform_and_skips_old() {
        let key = SigningKey::from_bytes(&[7u8; 32]);
        let asset = signed(b"x", "0.2.0", "linux-x86_64", &key);
        let manifest = Manifest {
            version: "0.2.0".into(),
            notes: "Новое".into(),
            pub_date: String::new(),
            platforms: [("linux-x86_64".to_string(), asset.clone())].into(),
        };
        assert_eq!(pick(manifest.clone(), "linux-x86_64", "0.1.0").unwrap().unwrap().asset, asset);
        assert!(pick(manifest.clone(), "macos-aarch64", "0.1.0").is_err());
        assert_eq!(pick(manifest, "linux-x86_64", "0.2.0").unwrap(), None);
    }

    #[test]
    fn install_replaces_file() {
        let dir = std::env::temp_dir().join(format!("druid-update-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let target = dir.join("druid");
        fs::write(&target, b"old").unwrap();
        install(b"new", &target).unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"new");
        assert!(!dir.join(".druid.update").exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&target).unwrap().permissions().mode() & 0o777, 0o755);
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn update_keeps_app_bundle_signed() {
        let root = std::env::temp_dir().join(format!("druid-update-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let bundle = root.join("Druid.app");
        let macos = bundle.join("Contents/MacOS");
        fs::create_dir_all(&macos).unwrap();
        fs::write(
            bundle.join("Contents/Info.plist"),
            r#"<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>druid</string><key>CFBundleIdentifier</key><string>test.druid.update</string>
</dict></plist>"#,
        )
        .unwrap();
        let exe = macos.join("druid");
        fs::copy("/usr/bin/true", &exe).unwrap();
        let sign = |args: &[&str]| std::process::Command::new("/usr/bin/codesign").args(args).arg(&bundle).status().unwrap().success();
        assert!(sign(&["--force", "--deep", "--sign", "-"]));
        assert_eq!(app_bundle(&exe).as_deref(), Some(bundle.as_path()));

        install(&fs::read("/usr/bin/false").unwrap(), &exe).unwrap();
        // Подпись переписывает файл, поэтому сравниваем не байты, а то, что это уже не старая программа.
        assert!(!std::process::Command::new(&exe).status().unwrap().success());
        assert!(sign(&["--verify", "--strict"]), "подпись бандла должна сходиться после обновления");
        assert_eq!(fs::read_dir(&macos).unwrap().count(), 1, "в бандле не должно остаться лишних файлов");
        let _ = fs::remove_dir_all(&root);
    }
}
