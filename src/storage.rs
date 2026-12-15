//! Папка данных пользователя и чтение/запись JSON-файлов в ней.

use std::{fs, io, path::PathBuf};

use serde::{Serialize, de::DeserializeOwned};

/// macOS: ~/Library/Application Support/Druid, Windows: %APPDATA%\Druid,
/// Linux: ~/.local/share/Druid.
pub fn data_dir() -> PathBuf {
    let dir = dirs::data_dir().unwrap_or_else(std::env::temp_dir).join("Druid");
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn read_json<T: DeserializeOwned>(name: &str) -> Option<T> {
    let text = fs::read_to_string(data_dir().join(name)).ok()?;
    serde_json::from_str(&text).ok()
}

/// Запись через временный файл, чтобы при сбое не остался обрезанный JSON.
pub fn write_json<T: Serialize>(name: &str, value: &T) -> io::Result<()> {
    let path = data_dir().join(name);
    let tmp = path.with_extension("json.tmp");
    let text = serde_json::to_string_pretty(value).map_err(io::Error::other)?;
    fs::write(&tmp, text)?;
    fs::rename(tmp, path)
}

/// То же, но файл доступен только владельцу (там лежит API-ключ).
/// Права выставляются ещё на временном файле, до того как в нём появится ключ.
pub fn write_private_json<T: Serialize>(name: &str, value: &T) -> io::Result<()> {
    let path = data_dir().join(name);
    let tmp = path.with_extension("json.tmp");
    let text = serde_json::to_string_pretty(value).map_err(io::Error::other)?;
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    use std::io::Write;
    options.open(&tmp)?.write_all(text.as_bytes())?;
    fs::rename(tmp, path)
}
