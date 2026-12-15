//! Плитки на новой вкладке: часто посещаемые сайты плюс то, что пользователь закрепил сам.
//! Закреплённые плитки и скрытые сайты лежат в `tiles.json`, иконки сайтов — в `favicons.json`.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::history::Entry;
use crate::storage;

const FILE: &str = "tiles.json";
const ICONS_FILE: &str = "favicons.json";
/// Сколько плиток показываем: две строки по четыре.
pub const MAX: usize = 8;
/// Если своих сайтов мало, добиваем подборкой по умолчанию до этого числа.
const MIN_FILLED: usize = 5;
/// Иконку в data: храним, только если она небольшая.
const MAX_DATA_ICON: usize = 32 * 1024;
/// Больше иконок не держим — лишние вытесняются.
const MAX_ICONS: usize = 400;

const DEFAULTS: [(&str, &str); 5] = [
    ("Почта", "https://mail.yandex.ru/"),
    ("YouTube", "https://www.youtube.com/"),
    ("Карты", "https://yandex.ru/maps/"),
    ("Музыка", "https://music.yandex.ru/"),
    ("Новости", "https://news.ycombinator.com/"),
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Tile {
    pub title: String,
    pub url: String,
}

/// Плитка, как её видит страница.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Shown {
    pub title: String,
    pub url: String,
    /// Иконка сайта, если мы её уже видели; иначе страница попробует /favicon.ico.
    pub icon: String,
    /// Закреплена пользователем (иначе — из истории или подборки).
    pub pinned: bool,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize, PartialEq)]
pub struct Tiles {
    #[serde(default)]
    pinned: Vec<Tile>,
    /// Сайты (схема + хост), которые пользователь убрал из подборки.
    #[serde(default)]
    hidden: Vec<String>,
}

/// Схема и хост: `https://mail.example.com`.
pub fn site(url: &str) -> String {
    let Some(i) = url.find("://") else { return String::new() };
    let rest = &url[i + 3..];
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    format!("{}://{}", &url[..i], &rest[..end]).to_lowercase()
}

fn host(url: &str) -> String {
    let s = site(url);
    s.split_once("://").map(|(_, h)| h.trim_start_matches("www.").to_string()).unwrap_or_default()
}

/// Короткое имя сайта из заголовка страницы: «Входящие — Почта» → «Входящие».
fn short_title(title: &str, url: &str) -> String {
    // Первая часть заголовка до разделителя.
    let cut = [" — ", " – ", " - ", " | ", " · ", ": "]
        .iter()
        .filter_map(|sep| title.find(sep))
        .min()
        .unwrap_or(title.len());
    let t = title[..cut].trim();
    if !t.is_empty() && t.chars().count() <= 24 {
        return t.to_string();
    }
    // Нет внятного заголовка — берём имя сайта: «github.com» → «Github».
    let h = host(url);
    let name = h.rsplitn(2, '.').nth(1).unwrap_or(&h);
    let name = name.rsplit('.').next().unwrap_or(name);
    let mut chars = name.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => h,
    }
}

impl Tiles {
    pub fn load() -> Self {
        storage::read_json(FILE).unwrap_or_default()
    }

    fn save(&self) {
        if let Err(e) = storage::write_private_json(FILE, self) {
            eprintln!("druid: не удалось сохранить плитки: {e}");
        }
    }

    /// Что показать: закреплённые, затем самые посещаемые сайты, затем подборка по умолчанию.
    pub fn shown(&self, history: &[Entry], icons: &Favicons) -> Vec<Shown> {
        let mut out: Vec<Shown> = Vec::new();
        let mut used: Vec<String> = Vec::new();
        let push = |title: String, url: String, pinned: bool, out: &mut Vec<Shown>, used: &mut Vec<String>| {
            let s = site(&url);
            if out.len() >= MAX || used.contains(&s) || (!pinned && self.hidden.contains(&s)) {
                return;
            }
            used.push(s);
            let icon = icons.get(&url);
            out.push(Shown { title, url, icon, pinned });
        };

        for t in &self.pinned {
            push(t.title.clone(), t.url.clone(), true, &mut out, &mut used);
        }
        for t in top_sites(history) {
            push(t.title, t.url, false, &mut out, &mut used);
        }
        if out.len() < MIN_FILLED {
            for (title, url) in DEFAULTS {
                if out.len() >= MIN_FILLED {
                    break;
                }
                push(title.to_string(), url.to_string(), false, &mut out, &mut used);
            }
        }
        out
    }

    /// Добавить свою плитку (или поправить уже закреплённую с тем же сайтом).
    pub fn add(&mut self, title: &str, url: &str) {
        let s = site(url);
        self.hidden.retain(|h| *h != s);
        let tile = Tile { title: clean_title(title, url), url: url.to_string() };
        match self.pinned.iter_mut().find(|t| site(&t.url) == s) {
            Some(t) => *t = tile,
            None => self.pinned.push(tile),
        }
        self.save();
    }

    /// Изменить плитку: она становится закреплённой, а старый сайт больше не подставляется.
    pub fn edit(&mut self, old_url: &str, title: &str, url: &str) {
        let old = site(old_url);
        let new = site(url);
        let tile = Tile { title: clean_title(title, url), url: url.to_string() };
        match self.pinned.iter().position(|t| site(&t.url) == old) {
            Some(i) => self.pinned[i] = tile,
            None => self.pinned.push(tile),
        }
        // Если новый адрес совпал с другой закреплённой плиткой — оставляем одну.
        let mut seen = Vec::new();
        self.pinned.retain(|t| {
            let s = site(&t.url);
            let keep = !seen.contains(&s);
            seen.push(s);
            keep
        });
        if old != new && !self.hidden.contains(&old) {
            self.hidden.push(old);
        }
        self.hidden.retain(|h| *h != new);
        self.save();
    }

    /// Убрать плитку. Сайт больше не появится в подборке из истории.
    pub fn remove(&mut self, url: &str) {
        let s = site(url);
        self.pinned.retain(|t| site(&t.url) != s);
        if !self.hidden.contains(&s) {
            self.hidden.push(s);
        }
        self.save();
    }

    /// Вернуть всё как было: без своих плиток и скрытых сайтов.
    pub fn reset(&mut self) {
        *self = Tiles::default();
        self.save();
    }

    /// Переставить закреплённые плитки в порядке `urls` (то, чего в списке нет, — в конец).
    pub fn reorder(&mut self, urls: &[String], shown: &[Shown]) {
        // Перетаскивают то, что видно, — значит, всё видимое становится закреплённым в новом порядке.
        let mut next: Vec<Tile> = Vec::new();
        for u in urls {
            let s = site(u);
            if let Some(t) = shown.iter().find(|t| site(&t.url) == s) {
                if !next.iter().any(|n| site(&n.url) == s) {
                    next.push(Tile { title: t.title.clone(), url: t.url.clone() });
                }
            }
        }
        for t in &self.pinned {
            if !next.iter().any(|n| site(&n.url) == site(&t.url)) {
                next.push(t.clone());
            }
        }
        self.pinned = next;
        self.save();
    }
}

fn clean_title(title: &str, url: &str) -> String {
    let t: String = title.trim().chars().filter(|c| !c.is_control()).take(40).collect();
    if t.is_empty() { short_title("", url) } else { t }
}

/// Самые посещаемые сайты: посещения страниц одного сайта складываются.
pub fn top_sites(history: &[Entry]) -> Vec<Tile> {
    struct Acc {
        visits: u32,
        last: i64,
        best: (u32, String),
    }
    let mut by_site: HashMap<String, Acc> = HashMap::new();
    for e in history {
        if !crate::history::is_recordable(&e.url) {
            continue;
        }
        let s = site(&e.url);
        let a = by_site.entry(s).or_insert(Acc { visits: 0, last: 0, best: (0, String::new()) });
        a.visits += e.visits;
        a.last = a.last.max(e.last);
        // Заголовок берём у самой посещаемой страницы сайта; главная страница в приоритете.
        let is_root = e.url.trim_end_matches('/') == site(&e.url);
        let weight = e.visits.saturating_mul(if is_root { 3 } else { 1 });
        if !e.title.is_empty() && weight >= a.best.0 {
            a.best = (weight, e.title.clone());
        }
    }
    let mut list: Vec<(String, Acc)> = by_site.into_iter().filter(|(_, a)| a.visits >= 2).collect();
    list.sort_by(|a, b| b.1.visits.cmp(&a.1.visits).then(b.1.last.cmp(&a.1.last)));
    list.into_iter()
        .map(|(s, a)| {
            let url = format!("{s}/");
            Tile { title: short_title(&a.best.1, &url), url }
        })
        .collect()
}

/// Иконки сайтов, которые прислали открытые страницы.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Favicons {
    #[serde(default)]
    icons: HashMap<String, String>,
    #[serde(skip)]
    dirty: bool,
}

impl Favicons {
    pub fn load() -> Self {
        storage::read_json(ICONS_FILE).unwrap_or_default()
    }

    pub fn get(&self, url: &str) -> String {
        self.icons.get(&site(url)).cloned().unwrap_or_default()
    }

    /// Запомнить иконку сайта. Большие data:-картинки не храним.
    pub fn set(&mut self, page_url: &str, icon: &str) {
        let s = site(page_url);
        if s.is_empty() || !crate::history::is_recordable(page_url) {
            return;
        }
        let ok = icon.starts_with("https://") || icon.starts_with("http://") || (icon.starts_with("data:image/") && icon.len() <= MAX_DATA_ICON);
        if !ok || self.icons.get(&s).is_some_and(|i| i == icon) {
            return;
        }
        if self.icons.len() >= MAX_ICONS && !self.icons.contains_key(&s) {
            if let Some(k) = self.icons.keys().next().cloned() {
                self.icons.remove(&k);
            }
        }
        self.icons.insert(s, icon.to_string());
        self.dirty = true;
    }

    pub fn save_if_dirty(&mut self) {
        if !self.dirty {
            return;
        }
        self.dirty = false;
        if let Err(e) = storage::write_private_json(ICONS_FILE, self) {
            eprintln!("druid: не удалось сохранить иконки сайтов: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(url: &str, title: &str, visits: u32) -> Entry {
        Entry { url: url.into(), title: title.into(), visits, last: 0 }
    }

    #[test]
    fn site_keeps_scheme_and_host() {
        assert_eq!(site("https://Mail.Example.com/inbox?x=1"), "https://mail.example.com");
        assert_eq!(site("http://a.b:8080#x"), "http://a.b:8080");
        assert_eq!(site("нет"), "");
    }

    #[test]
    fn top_sites_sum_visits_per_site() {
        let h = vec![
            e("https://news.example.com/a", "Статья — Новости", 2),
            e("https://news.example.com/b", "Другая — Новости", 2),
            e("https://mail.example.com/", "Почта", 3),
            e("https://once.example.com/", "Один раз", 1),
            e("druid://localhost/newtab.html", "", 9),
        ];
        let top = top_sites(&h);
        assert_eq!(top.iter().map(|t| t.url.as_str()).collect::<Vec<_>>(), ["https://news.example.com/", "https://mail.example.com/"]);
        assert_eq!(top[1].title, "Почта");
    }

    #[test]
    fn short_titles() {
        assert_eq!(short_title("Входящие — Яндекс Почта", "https://mail.yandex.ru/"), "Входящие");
        assert_eq!(short_title("", "https://www.github.com/"), "Github");
        assert_eq!(short_title("", "https://mail.yandex.ru/"), "Yandex");
    }

    #[test]
    fn edits_pin_and_hide() {
        let mut t = Tiles::default();
        let h = vec![e("https://a.example.com/", "A", 5), e("https://b.example.com/", "B", 4)];
        let icons = Favicons::default();
        // Без своих плиток: сайты из истории, добитые подборкой.
        let shown = t.shown(&h, &icons);
        assert_eq!(shown.len(), MIN_FILLED);
        assert_eq!(shown[0].url, "https://a.example.com/");

        // Убрали сайт из истории — больше не появляется.
        t.hidden.push(site("https://a.example.com/"));
        assert!(t.shown(&h, &icons).iter().all(|s| !s.url.contains("a.example")));

        // Изменили плитку B на C: C закреплена первой, B скрыта.
        t.pinned.push(Tile { title: "C".into(), url: "https://c.example.com/".into() });
        t.hidden.push(site("https://b.example.com/"));
        let shown = t.shown(&h, &icons);
        assert_eq!(shown[0].url, "https://c.example.com/");
        assert!(shown[0].pinned);
        assert!(shown.iter().all(|s| !s.url.contains("b.example")));
    }

    #[test]
    fn favicons_skip_big_data_icons() {
        let mut f = Favicons::default();
        f.set("https://a.example.com/x", "https://a.example.com/icon.png");
        f.set("https://b.example.com/", &format!("data:image/png;base64,{}", "A".repeat(MAX_DATA_ICON)));
        f.set("druid://localhost/newtab.html", "https://x/icon.png");
        assert_eq!(f.get("https://a.example.com/"), "https://a.example.com/icon.png");
        assert_eq!(f.get("https://b.example.com/"), "");
        assert_eq!(f.icons.len(), 1);
    }
}
