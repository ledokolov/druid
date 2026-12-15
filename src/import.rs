//! Импорт закладок и истории из Chrome и браузеров на его движке
//! (Edge, Brave, Яндекс, Vivaldi, Chromium, Arc).
//!
//! Закладки лежат в профиле в файле `Bookmarks` (JSON), история — в `History` (SQLite).
//! Историю читаем из копии: пока браузер открыт, файл может быть занят.

use std::{
    fs,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    bookmarks::NewNode,
    history::{self, Entry},
};

/// Сколько записей истории забираем (самые свежие).
const HISTORY_LIMIT: usize = 20_000;

/// Профиль браузера, из которого можно импортировать.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Source {
    /// Путь к папке профиля — по нему импорт и запускается.
    pub path: String,
    /// «Google Chrome», «Google Chrome — Работа».
    pub name: String,
    pub has_bookmarks: bool,
    pub has_history: bool,
}

/// Папки данных браузеров для текущей ОС: (название, путь к «User Data»).
fn browser_dirs() -> Vec<(&'static str, PathBuf)> {
    let mut out = Vec::new();
    #[cfg(target_os = "macos")]
    if let Some(base) = dirs::data_dir() {
        // ~/Library/Application Support
        for (name, rel) in [
            ("Google Chrome", "Google/Chrome"),
            ("Chromium", "Chromium"),
            ("Microsoft Edge", "Microsoft Edge"),
            ("Brave", "BraveSoftware/Brave-Browser"),
            ("Яндекс Браузер", "Yandex/YandexBrowser"),
            ("Vivaldi", "Vivaldi"),
            ("Arc", "Arc/User Data"),
        ] {
            out.push((name, base.join(rel)));
        }
    }
    #[cfg(target_os = "windows")]
    if let Some(base) = dirs::data_local_dir() {
        // %LOCALAPPDATA%
        for (name, rel) in [
            ("Google Chrome", r"Google\Chrome\User Data"),
            ("Chromium", r"Chromium\User Data"),
            ("Microsoft Edge", r"Microsoft\Edge\User Data"),
            ("Brave", r"BraveSoftware\Brave-Browser\User Data"),
            ("Яндекс Браузер", r"Yandex\YandexBrowser\User Data"),
            ("Vivaldi", r"Vivaldi\User Data"),
        ] {
            out.push((name, base.join(rel)));
        }
    }
    #[cfg(target_os = "linux")]
    if let Some(base) = dirs::config_dir() {
        // ~/.config
        for (name, rel) in [
            ("Google Chrome", "google-chrome"),
            ("Chromium", "chromium"),
            ("Microsoft Edge", "microsoft-edge"),
            ("Brave", "BraveSoftware/Brave-Browser"),
            ("Яндекс Браузер", "yandex-browser"),
            ("Vivaldi", "vivaldi"),
        ] {
            out.push((name, base.join(rel)));
        }
    }
    out
}

/// Найти все профили всех установленных браузеров.
pub fn sources() -> Vec<Source> {
    browser_dirs().into_iter().flat_map(|(name, dir)| profiles(name, &dir)).collect()
}

/// Профили в одной папке «User Data»: `Default`, `Profile 1`, … .
/// Имена профилей берутся из `Local State`, если он есть.
fn profiles(browser: &str, user_data: &Path) -> Vec<Source> {
    let Ok(read) = fs::read_dir(user_data) else { return Vec::new() };
    let names: Value = fs::read_to_string(user_data.join("Local State"))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or(Value::Null);

    let mut dirs: Vec<PathBuf> = read.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    dirs.sort();
    let mut out = Vec::new();
    for dir in dirs {
        let has_bookmarks = dir.join("Bookmarks").is_file();
        let has_history = dir.join("History").is_file();
        if !has_bookmarks && !has_history {
            continue;
        }
        let folder = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let profile = names["profile"]["info_cache"][&folder]["name"].as_str().unwrap_or(&folder).to_string();
        out.push(Source { path: dir.to_string_lossy().into_owned(), name: format!("{browser} — {profile}"), has_bookmarks, has_history });
    }
    // Единственный профиль подписываем просто именем браузера.
    if out.len() == 1 {
        out[0].name = browser.to_string();
    }
    out
}

/// Проверить, что путь пришёл из нашего же списка профилей, а не откуда-то ещё.
pub fn find_source(path: &str) -> Option<Source> {
    sources().into_iter().find(|s| s.path == path)
}

// ---------- закладки ----------

/// Прочитать `Bookmarks`: (панель закладок, остальные и «мобильные»).
pub fn read_bookmarks(profile: &Path) -> Result<(Vec<NewNode>, Vec<NewNode>), String> {
    let text = fs::read_to_string(profile.join("Bookmarks")).map_err(|e| format!("не удалось открыть закладки: {e}"))?;
    parse_bookmarks(&text)
}

pub fn parse_bookmarks(text: &str) -> Result<(Vec<NewNode>, Vec<NewNode>), String> {
    let json: Value = serde_json::from_str(text).map_err(|_| "файл закладок повреждён".to_string())?;
    let roots = &json["roots"];
    let bar = children(&roots["bookmark_bar"]);
    let mut other = children(&roots["other"]);
    let synced = children(&roots["synced"]);
    if !synced.is_empty() {
        other.push(NewNode::Folder { title: "Мобильные закладки".into(), children: synced });
    }
    Ok((bar, other))
}

fn children(folder: &Value) -> Vec<NewNode> {
    let Some(items) = folder["children"].as_array() else { return Vec::new() };
    items
        .iter()
        .filter_map(|item| {
            let title = item["name"].as_str().unwrap_or("").to_string();
            match item["type"].as_str() {
                Some("url") => {
                    let url = item["url"].as_str()?;
                    // javascript:-закладки (букмарклеты) не переносим.
                    let ok = url.starts_with("http://") || url.starts_with("https://");
                    ok.then(|| NewNode::Link { title, url: url.to_string() })
                }
                Some("folder") => Some(NewNode::Folder { title, children: children(item) }),
                _ => None,
            }
        })
        .collect()
}

// ---------- история ----------

/// Время Chrome: микросекунды с 1601-01-01 → секунды Unix.
fn chrome_time(t: i64) -> i64 {
    t / 1_000_000 - 11_644_473_600
}

pub fn read_history(profile: &Path) -> Result<Vec<Entry>, String> {
    let src = profile.join("History");
    let copy = std::env::temp_dir().join(format!("druid-import-{}.sqlite", std::process::id()));
    fs::copy(&src, &copy).map_err(|e| format!("не удалось скопировать историю: {e}"))?;
    let result = query_history(&copy);
    let _ = fs::remove_file(&copy);
    result
}

fn query_history(db: &Path) -> Result<Vec<Entry>, String> {
    use rusqlite::{Connection, OpenFlags};
    let fail = |e: rusqlite::Error| format!("не удалось прочитать историю: {e}");
    let conn = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(fail)?;
    let mut stmt = conn
        .prepare(
            "SELECT url, title, visit_count, last_visit_time FROM urls \
             WHERE hidden = 0 AND (url LIKE 'http://%' OR url LIKE 'https://%') \
             ORDER BY last_visit_time DESC LIMIT ?1",
        )
        .map_err(fail)?;
    let rows = stmt
        .query_map([HISTORY_LIMIT as i64], |row| {
            Ok(Entry {
                url: row.get(0)?,
                title: row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                visits: row.get::<_, i64>(2)?.clamp(0, u32::MAX as i64) as u32,
                last: chrome_time(row.get(3)?),
            })
        })
        .map_err(fail)?;
    Ok(rows.flatten().filter(|e| history::is_recordable(&e.url)).collect())
}

/// Итог импорта для страницы настроек.
#[derive(Debug, Default, Clone, Serialize)]
pub struct Report {
    pub source: String,
    pub links: usize,
    pub folders: usize,
    pub history: usize,
    pub errors: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{
      "roots": {
        "bookmark_bar": { "type": "folder", "name": "Панель", "children": [
          { "type": "url", "name": "Почта", "url": "https://mail.example.com/" },
          { "type": "folder", "name": "Учёба", "children": [
            { "type": "url", "name": "Курс", "url": "https://learn.example.com/" },
            { "type": "url", "name": "Букмарклет", "url": "javascript:alert(1)" }
          ]}
        ]},
        "other": { "type": "folder", "children": [ { "type": "url", "name": "Рецепты", "url": "https://food.example.com/" } ] },
        "synced": { "type": "folder", "children": [ { "type": "url", "name": "С телефона", "url": "https://m.example.com/" } ] }
      }
    }"#;

    #[test]
    fn parses_chrome_bookmarks() {
        let (bar, other) = parse_bookmarks(SAMPLE).unwrap();
        assert_eq!(bar.len(), 2);
        let NewNode::Folder { title, children } = &bar[1] else { panic!() };
        assert_eq!((title.as_str(), children.len()), ("Учёба", 1));
        assert_eq!(other.len(), 2);
        assert!(matches!(&other[1], NewNode::Folder { title, .. } if title == "Мобильные закладки"));
        assert!(parse_bookmarks("{oops").is_err());
    }

    #[test]
    fn reads_chrome_history_and_profiles() {
        let dir = std::env::temp_dir().join(format!("druid-test-profile-{}", std::process::id()));
        let profile = dir.join("Default");
        fs::create_dir_all(&profile).unwrap();
        fs::write(profile.join("Bookmarks"), SAMPLE).unwrap();
        fs::write(dir.join("Local State"), r#"{"profile":{"info_cache":{"Default":{"name":"Личный"}}}}"#).unwrap();
        {
            let conn = rusqlite::Connection::open(profile.join("History")).unwrap();
            conn.execute_batch(
                "CREATE TABLE urls (id INTEGER PRIMARY KEY, url TEXT, title TEXT, visit_count INTEGER, last_visit_time INTEGER, hidden INTEGER);
                 INSERT INTO urls VALUES (1, 'https://a.example.com/', 'A', 3, 13400000000000000, 0);
                 INSERT INTO urls VALUES (2, 'https://b.example.com/', NULL, 1, 13500000000000000, 0);
                 INSERT INTO urls VALUES (3, 'https://hidden.example.com/', 'H', 1, 13500000000000000, 1);
                 INSERT INTO urls VALUES (4, 'chrome://settings/', 'S', 1, 13500000000000000, 0);",
            )
            .unwrap();
        }
        let found = profiles("Google Chrome", &dir);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, "Google Chrome");
        assert!(found[0].has_bookmarks && found[0].has_history);

        let h = read_history(&profile).unwrap();
        assert_eq!(h.len(), 2);
        assert_eq!(h[0].url, "https://b.example.com/");
        assert_eq!(h[1].visits, 3);
        assert_eq!(h[1].last, 13_400_000_000 - 11_644_473_600);
        let _ = fs::remove_dir_all(&dir);
    }
}
