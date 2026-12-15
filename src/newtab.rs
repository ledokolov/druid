//! Новая вкладка: своя картинка фона.

use std::fs;

use crate::storage;

/// Больше не принимаем — картинка грузится при каждой новой вкладке.
const MAX_IMAGE: usize = 15 * 1024 * 1024;
const KINDS: [(&str, &str); 4] = [("png", "image/png"), ("jpg", "image/jpeg"), ("webp", "image/webp"), ("gif", "image/gif")];

/// Сохранить картинку из `data:image/…;base64,…`.
pub fn save_background(data_url: &str) -> Result<(), String> {
    let (header, data) = data_url.split_once(',').ok_or("это не картинка")?;
    let mime = header.strip_prefix("data:").and_then(|h| h.strip_suffix(";base64")).ok_or("это не картинка")?;
    let ext = match mime {
        "image/png" => "png",
        "image/jpeg" | "image/jpg" => "jpg",
        "image/webp" => "webp",
        "image/gif" => "gif",
        _ => return Err("поддерживаются PNG, JPEG, WebP и GIF".into()),
    };
    if data.len() > MAX_IMAGE / 3 * 4 + 4 {
        return Err("картинка больше 15 МБ".into());
    }
    let bytes = decode_base64(data).ok_or("картинка повреждена")?;
    if !looks_like(ext, &bytes) {
        return Err("файл не похож на картинку".into());
    }
    let dir = storage::data_dir();
    for (e, _) in KINDS {
        let _ = fs::remove_file(dir.join(format!("background.{e}")));
    }
    fs::write(dir.join(format!("background.{ext}")), bytes).map_err(|e| format!("не удалось сохранить ({e})"))
}

/// Картинка фона и её тип, если она есть.
pub fn background_file() -> Option<(Vec<u8>, &'static str)> {
    let dir = storage::data_dir();
    KINDS.iter().find_map(|(ext, mime)| fs::read(dir.join(format!("background.{ext}"))).ok().map(|b| (b, *mime)))
}

/// Есть ли своя картинка фона (без чтения файла).
pub fn has_background() -> bool {
    let dir = storage::data_dir();
    KINDS.iter().any(|(ext, _)| dir.join(format!("background.{ext}")).is_file())
}

/// Сверка по сигнатуре файла, чтобы под видом картинки не сохранили что-то другое.
fn looks_like(ext: &str, b: &[u8]) -> bool {
    match ext {
        "png" => b.starts_with(&[0x89, b'P', b'N', b'G']),
        "jpg" => b.starts_with(&[0xFF, 0xD8, 0xFF]),
        "gif" => b.starts_with(b"GIF8"),
        "webp" => b.len() > 12 && &b[..4] == b"RIFF" && &b[8..12] == b"WEBP",
        _ => false,
    }
}

fn decode_base64(s: &str) -> Option<Vec<u8>> {
    fn val(c: u8) -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        } as u32)
    }
    let clean: Vec<u8> = s.bytes().filter(|c| !c.is_ascii_whitespace() && *c != b'=').collect();
    let mut out = Vec::with_capacity(clean.len() * 3 / 4);
    for chunk in clean.chunks(4) {
        let mut n = 0u32;
        for (i, &c) in chunk.iter().enumerate() {
            n |= val(c)? << (18 - 6 * i);
        }
        let bytes = [(n >> 16) as u8, (n >> 8) as u8, n as u8];
        match chunk.len() {
            4 => out.extend_from_slice(&bytes),
            3 => out.extend_from_slice(&bytes[..2]),
            2 => out.push(bytes[0]),
            _ => return None,
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64() {
        assert_eq!(decode_base64("aGVsbG8=").unwrap(), b"hello");
        assert_eq!(decode_base64("aGVsbG8hIQ==").unwrap(), b"hello!!");
        assert_eq!(decode_base64("YWJj").unwrap(), b"abc");
        assert!(decode_base64("a").is_none() && decode_base64("@@@@").is_none());
    }

    #[test]
    fn checks_signature() {
        assert!(looks_like("png", &[0x89, b'P', b'N', b'G', 0, 0]));
        assert!(!looks_like("png", b"<script>"));
        assert!(save_background("data:text/html;base64,PGI+").is_err());
        assert!(save_background("data:image/png;base64,PHNjcmlwdD4=").is_err());
    }
}
