//! История посещений: адрес, заголовок, число посещений и время последнего.
//! Хранится в памяти и сбрасывается на диск не чаще раза в проверку (и при выходе).

use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::storage;

const FILE: &str = "history.json";
/// Больше записей не храним — самые старые вытесняются.
const LIMIT: usize = 20_000;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Entry {
    pub url: String,
    pub title: String,
    pub visits: u32,
    /// Последнее посещение, секунды Unix.
    pub last: i64,
}

#[derive(Default)]
pub struct History {
    /// От новых к старым.
    entries: Vec<Entry>,
    dirty: bool,
}

pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// Что записываем: только обычные сайты, без встроенных страниц и data:/file:.
pub fn is_recordable(url: &str) -> bool {
    // На Windows встроенные страницы живут на http://druid.localhost — их не пишем.
    (url.starts_with("https://") || url.starts_with("http://")) && !crate::assets::is_internal(url)
}

impl History {
    pub fn load() -> Self {
        Self { entries: storage::read_json(FILE).unwrap_or_default(), dirty: false }
    }

    pub fn save_if_dirty(&mut self) {
        if !self.dirty {
            return;
        }
        match storage::write_private_json(FILE, &self.entries) {
            Ok(()) => self.dirty = false,
            Err(e) => eprintln!("druid: не удалось сохранить историю: {e}"),
        }
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// Страница загрузилась: поднять её наверх и увеличить счётчик.
    pub fn visit(&mut self, url: &str, title: &str, at: i64) {
        if !is_recordable(url) {
            return;
        }
        let mut entry = match self.entries.iter().position(|e| e.url == url) {
            Some(i) => self.entries.remove(i),
            None => Entry { url: url.to_string(), title: String::new(), visits: 0, last: at },
        };
        entry.visits += 1;
        entry.last = at;
        if !title.trim().is_empty() {
            entry.title = title.trim().to_string();
        }
        self.entries.insert(0, entry);
        self.entries.truncate(LIMIT);
        self.dirty = true;
    }

    /// Заголовок пришёл позже загрузки.
    pub fn set_title(&mut self, url: &str, title: &str) {
        let title = title.trim();
        if title.is_empty() {
            return;
        }
        if let Some(e) = self.entries.iter_mut().take(50).find(|e| e.url == url) {
            if e.title != title {
                e.title = title.to_string();
                self.dirty = true;
            }
        }
    }

    pub fn remove(&mut self, url: &str) {
        let before = self.entries.len();
        self.entries.retain(|e| e.url != url);
        self.dirty |= before != self.entries.len();
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.dirty = true;
    }

    /// Добавить импортированные записи; совпадающие адреса объединяются.
    /// Возвращает число новых адресов.
    pub fn import(&mut self, items: Vec<Entry>) -> usize {
        let mut index: std::collections::HashMap<String, usize> =
            self.entries.iter().enumerate().map(|(i, e)| (e.url.clone(), i)).collect();
        let mut added = 0;
        for item in items {
            if !is_recordable(&item.url) {
                continue;
            }
            match index.get(&item.url) {
                Some(&i) => {
                    let e = &mut self.entries[i];
                    e.visits = e.visits.max(item.visits);
                    if item.last > e.last {
                        e.last = item.last;
                    }
                    if e.title.is_empty() {
                        e.title = item.title;
                    }
                }
                None => {
                    index.insert(item.url.clone(), self.entries.len());
                    self.entries.push(item);
                    added += 1;
                }
            }
        }
        self.entries.sort_by(|a, b| b.last.cmp(&a.last));
        self.entries.truncate(LIMIT);
        self.dirty = true;
        added
    }
}

/// Совпадение для адресной строки: адрес, заголовок и закладка ли это.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Match {
    pub url: String,
    pub title: String,
    pub bookmark: bool,
}

/// Поиск по закладкам и истории: все слова запроса должны встретиться в адресе или заголовке.
/// Выше — закладки, частые и недавние страницы, и те, где запрос совпадает с началом домена.
pub fn search(query: &str, history: &[Entry], bookmarks: &[(&str, &str)], limit: usize) -> Vec<Match> {
    let q = query.trim().to_lowercase();
    let terms: Vec<&str> = q.split_whitespace().collect();
    if terms.is_empty() {
        return Vec::new();
    }
    let now = now();
    let matches = |url: &str, title: &str| {
        let hay = format!("{} {}", url.to_lowercase(), title.to_lowercase());
        terms.iter().all(|t| hay.contains(t))
    };
    let host_bonus = |url: &str| {
        let host = url.split("://").nth(1).unwrap_or("").trim_start_matches("www.");
        if host.starts_with(terms[0]) { 30.0 } else { 0.0 }
    };

    let mut scored: Vec<(f64, Match)> = Vec::new();
    for (url, title) in bookmarks {
        if matches(url, title) {
            scored.push((50.0 + host_bonus(url), Match { url: url.to_string(), title: title.to_string(), bookmark: true }));
        }
    }
    for e in history.iter() {
        if !matches(&e.url, &e.title) {
            continue;
        }
        let days = ((now - e.last).max(0) as f64) / 86_400.0;
        let score = (e.visits as f64).ln_1p() * 10.0 + 20.0 / (1.0 + days) + host_bonus(&e.url);
        match scored.iter_mut().find(|(_, m)| m.url == e.url) {
            Some((s, _)) => *s += score,
            None => scored.push((score, Match { url: e.url.clone(), title: e.title.clone(), bookmark: false })),
        }
    }
    scored.sort_by(|a, b| b.0.total_cmp(&a.0));
    scored.into_iter().take(limit).map(|(_, m)| m).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visit_moves_to_top_and_counts() {
        let mut h = History::default();
        h.visit("https://a.ru/", "A", 10);
        h.visit("https://b.ru/", "", 20);
        h.visit("https://a.ru/", "", 30);
        h.visit("druid://localhost/newtab.html", "", 40);
        h.visit("http://druid.localhost/newtab.html", "", 41);
        assert_eq!(h.entries().len(), 2);
        assert_eq!(h.entries()[0], Entry { url: "https://a.ru/".into(), title: "A".into(), visits: 2, last: 30 });
        h.set_title("https://b.ru/", "Бэ");
        assert_eq!(h.entries()[1].title, "Бэ");
    }

    #[test]
    fn import_merges() {
        let mut h = History::default();
        h.visit("https://a.ru/", "A", 100);
        let e = |u: &str, v, l| Entry { url: u.into(), title: "x".into(), visits: v, last: l };
        assert_eq!(h.import(vec![e("https://a.ru/", 7, 50), e("https://c.ru/", 1, 200), e("ftp://x", 1, 1)]), 1);
        assert_eq!(h.entries()[0].url, "https://c.ru/");
        assert_eq!((h.entries()[1].visits, h.entries()[1].last), (7, 100));
    }

    #[test]
    fn search_ranks() {
        let t = now();
        let hist = vec![
            Entry { url: "https://news.example.com/rust".into(), title: "Rust news".into(), visits: 1, last: t },
            Entry { url: "https://github.com/rust-lang/rust".into(), title: "Rust".into(), visits: 40, last: t },
        ];
        let bm = vec![("https://rust-lang.org/", "Язык Rust")];
        let r = search("rust", &hist, &bm, 5);
        assert_eq!(r[0].url, "https://rust-lang.org/");
        assert!(r[0].bookmark);
        assert_eq!(r[1].url, "https://github.com/rust-lang/rust");
        assert!(search("rust язык", &hist, &bm, 5).len() == 1);
        assert!(search("  ", &hist, &bm, 5).is_empty());
    }
}
