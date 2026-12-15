//! Ключи и `latest.json` для обновлений Druid. В саму программу не входит.
//!
//! Один раз — создать ключ:
//!     cargo run --example update_sign -- keygen druid-update.key
//! Файл ключа хранить в секрете (в CI — как secret), в репозиторий не класть.
//! Напечатанный открытый ключ задать при сборке: DRUID_UPDATE_PUBKEY=<hex>.
//!
//! На каждый релиз — подписать файлы и собрать latest.json:
//!     cargo run --example update_sign -- manifest \
//!         --key druid-update.key --version 0.2.0 --notes "Что нового" \
//!         --base-url https://github.com/<владелец>/<репозиторий>/releases/download/v0.2.0 \
//!         --out latest.json \
//!         macos-aarch64=dist/druid-macos-aarch64 windows-x86_64=dist/druid-windows-x86_64.exe
//!
//! Имя файла в релизе берётся из пути; адрес = base-url + "/" + имя.

use std::{collections::BTreeMap, fs, path::Path, process::exit};

use ed25519_dalek::{Signer, SigningKey};
use sha2::{Digest, Sha256};

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn decode_hex(s: &str) -> Option<Vec<u8>> {
    let s = s.trim();
    (s.len() % 2 == 0).then_some(())?;
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok()).collect()
}

/// Должно совпадать с `update::signed_message`.
fn signed_message(version: &str, platform: &str, sha256: &str, size: u64) -> String {
    format!("druid-update\n{version}\n{platform}\n{sha256}\n{size}")
}

fn fail(msg: &str) -> ! {
    eprintln!("ошибка: {msg}");
    exit(1)
}

fn load_key(path: &str) -> SigningKey {
    let text = fs::read_to_string(path).unwrap_or_else(|e| fail(&format!("не удалось прочитать {path}: {e}")));
    let bytes: [u8; 32] = decode_hex(&text).and_then(|b| b.try_into().ok()).unwrap_or_else(|| fail("файл ключа повреждён"));
    SigningKey::from_bytes(&bytes)
}

fn keygen(path: &str) {
    if Path::new(path).exists() {
        fail(&format!("{path} уже существует — старый ключ не перезаписываю"));
    }
    let mut seed = [0u8; 32];
    getrandom::fill(&mut seed).unwrap_or_else(|e| fail(&format!("нет случайных чисел: {e}")));
    let key = SigningKey::from_bytes(&seed);
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    use std::io::Write;
    options
        .open(path)
        .and_then(|mut f| f.write_all(hex(&seed).as_bytes()))
        .unwrap_or_else(|e| fail(&format!("не удалось записать {path}: {e}")));
    println!("Закрытый ключ записан в {path}. Храните его в секрете.");
    println!("Открытый ключ (DRUID_UPDATE_PUBKEY):");
    println!("{}", hex(key.verifying_key().as_bytes()));
}

fn manifest(args: &[String]) {
    let mut key = None;
    let mut version = None;
    let mut notes = String::new();
    let mut base = None;
    let mut out = "latest.json".to_string();
    let mut files = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut value = || it.next().cloned().unwrap_or_else(|| fail(&format!("нет значения для {a}")));
        match a.as_str() {
            "--key" => key = Some(value()),
            "--version" => version = Some(value()),
            "--notes" => notes = value(),
            "--base-url" => base = Some(value()),
            "--out" => out = value(),
            other => match other.split_once('=') {
                Some((platform, path)) => files.push((platform.to_string(), path.to_string())),
                None => fail(&format!("непонятный аргумент {other}")),
            },
        }
    }
    let key = load_key(&key.unwrap_or_else(|| fail("нужен --key")));
    let version = version.unwrap_or_else(|| fail("нужен --version"));
    let base = base.unwrap_or_else(|| fail("нужен --base-url"));
    if files.is_empty() {
        fail("укажите хотя бы один файл: платформа=путь");
    }

    let mut platforms = BTreeMap::new();
    for (platform, path) in files {
        let bytes = fs::read(&path).unwrap_or_else(|e| fail(&format!("не удалось прочитать {path}: {e}")));
        let sha256 = hex(&Sha256::digest(&bytes));
        let size = bytes.len() as u64;
        let signature = hex(&key.sign(signed_message(&version, &platform, &sha256, size).as_bytes()).to_bytes());
        let name = Path::new(&path).file_name().unwrap().to_string_lossy().into_owned();
        let url = format!("{}/{name}", base.trim_end_matches('/'));
        println!("{platform}: {name}, {size} байт");
        platforms.insert(platform, serde_json::json!({ "url": url, "sha256": sha256, "size": size, "signature": signature }));
    }
    let json = serde_json::json!({ "version": version, "notes": notes, "platforms": platforms });
    fs::write(&out, serde_json::to_string_pretty(&json).unwrap()).unwrap_or_else(|e| fail(&format!("не удалось записать {out}: {e}")));
    println!("Готово: {out}");
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("keygen") => keygen(args.get(1).map(String::as_str).unwrap_or("druid-update.key")),
        Some("manifest") => manifest(&args[1..]),
        _ => {
            eprintln!("использование: update_sign keygen <файл> | update_sign manifest --key … --version … --base-url … платформа=путь …");
            exit(2);
        }
    }
}
