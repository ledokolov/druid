//! Настройки браузера. Текущие настройки доступны глобально — их читают, например,
//! обработчик `druid://theme.css` и проверка сна вкладок.

use std::sync::{OnceLock, RwLock};

use serde::{Deserialize, Serialize};

use crate::{search, storage, themes};

const FILE: &str = "settings.json";

/// Высота панели закладок.
pub const BOOKMARKS_BAR_HEIGHT: u32 = 30;

/// Варианты времени до сна, минуты (0 — не усыплять).
pub const SLEEP_CHOICES: [u32; 8] = [1, 2, 5, 10, 15, 30, 60, 0];

/// Раскладки панели.
pub const LAYOUTS: [&str; 3] = ["one-row", "two-rows", "compact"];

/// Фоны новой вкладки; `custom` — своя картинка.
pub const BACKGROUNDS: [&str; 8] = ["none", "aurora", "dusk", "forest", "ocean", "sand", "mono", "custom"];

/// Город для погоды на новой вкладке.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Region {
    pub name: String,
    /// Область или край.
    #[serde(default)]
    pub admin: String,
    #[serde(default)]
    pub country: String,
    pub latitude: f64,
    pub longitude: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    // ----- основные -----
    /// Что открывать при запуске: `restore` — прошлые вкладки, `newtab` — новую вкладку.
    pub startup: String,
    pub search_engine: String,
    /// Подсказки поисковика при наборе в адресной строке.
    pub search_suggestions: bool,
    /// Ещё не отказались от предложения сделать Druid браузером по умолчанию.
    pub default_browser_prompt: bool,
    // ----- внешний вид -----
    pub theme: String,
    /// Свой цвет акцента `#rrggbb`; пусто — акцент темы.
    pub accent: String,
    pub layout: String,
    /// Тёмная тема для сайтов, у которых её нет.
    pub dark_sites: bool,
    /// Панель закладок под адресной строкой.
    pub bookmarks_bar: bool,
    // ----- новая вкладка -----
    pub newtab_background: String,
    pub newtab_weather: bool,
    pub newtab_shortcuts: bool,
    pub region: Option<Region>,
    // ----- вкладки -----
    /// Через сколько минут фоновая вкладка засыпает; 0 — никогда.
    pub sleep_minutes: u32,
    // ----- конфиденциальность -----
    pub save_history: bool,
    /// Global Privacy Control: просить сайты не продавать и не передавать данные.
    pub gpc: bool,
    // ----- обновления и плагины -----
    /// Проверять обновления при запуске и раз в несколько часов.
    pub auto_update: bool,
    pub disabled_plugins: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            startup: "restore".into(),
            search_engine: "duckduckgo".into(),
            search_suggestions: true,
            default_browser_prompt: true,
            theme: "graphite".into(),
            accent: String::new(),
            layout: "two-rows".into(),
            dark_sites: false,
            bookmarks_bar: true,
            newtab_background: "aurora".into(),
            newtab_weather: true,
            newtab_shortcuts: true,
            region: None,
            sleep_minutes: 5,
            save_history: true,
            gpc: true,
            auto_update: true,
            disabled_plugins: Vec::new(),
        }
    }
}

impl Settings {
    /// Привести к допустимым значениям (данные приходят из файла и из интерфейса).
    pub fn normalized(mut self) -> Self {
        let d = Settings::default();
        if !["restore", "newtab"].contains(&self.startup.as_str()) {
            self.startup = d.startup;
        }
        self.search_engine = search::engine(&self.search_engine).id.to_string();
        self.theme = themes::find(&self.theme).id.to_string();
        if !themes::is_valid_color(&self.accent) {
            self.accent.clear();
        }
        if !LAYOUTS.contains(&self.layout.as_str()) {
            self.layout = d.layout;
        }
        if !BACKGROUNDS.contains(&self.newtab_background.as_str()) {
            self.newtab_background = d.newtab_background;
        }
        if let Some(r) = &self.region {
            let ok = r.latitude.abs() <= 90.0 && r.longitude.abs() <= 180.0 && !r.name.trim().is_empty() && r.name.len() < 200;
            if !ok {
                self.region = None;
            }
        }
        if !SLEEP_CHOICES.contains(&self.sleep_minutes) {
            self.sleep_minutes = d.sleep_minutes;
        }
        self.disabled_plugins.retain(|id| id.len() < 100);
        self
    }

    pub fn is_dark_theme(&self) -> bool {
        themes::find(&self.theme).dark
    }

    /// Высота панели в этой раскладке, вместе с панелью закладок.
    pub fn chrome_height(&self) -> u32 {
        let main = match self.layout.as_str() {
            "two-rows" => 82,
            _ => 46,
        };
        main + if self.bookmarks_bar { BOOKMARKS_BAR_HEIGHT } else { 0 }
    }

    pub fn theme_css(&self) -> String {
        themes::css(&self.theme, &self.accent)
    }
}

fn cell() -> &'static RwLock<Settings> {
    static CELL: OnceLock<RwLock<Settings>> = OnceLock::new();
    CELL.get_or_init(|| RwLock::new(storage::read_json::<Settings>(FILE).unwrap_or_default().normalized()))
}

pub fn current() -> Settings {
    cell().read().map(|s| s.clone()).unwrap_or_default()
}

/// Заменить настройки и сохранить на диск. Файл доступен только владельцу:
/// в нём город пользователя.
pub fn update(next: Settings) -> Settings {
    let next = next.normalized();
    if let Ok(mut s) = cell().write() {
        *s = next.clone();
    }
    if let Err(e) = storage::write_private_json(FILE, &next) {
        eprintln!("druid: не удалось сохранить настройки: {e}");
    }
    next
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_bad_values() {
        let s = Settings {
            theme: "x".into(),
            accent: "red".into(),
            layout: "y".into(),
            dark_sites: true,
            sleep_minutes: 7,
            startup: "?".into(),
            search_engine: "altavista".into(),
            newtab_background: "../../etc".into(),
            region: Some(Region { name: "X".into(), admin: String::new(), country: String::new(), latitude: 200.0, longitude: 0.0 }),
            ..Default::default()
        }
        .normalized();
        assert_eq!(s, Settings { dark_sites: true, ..Default::default() });
        assert_eq!(Settings { layout: "compact".into(), bookmarks_bar: false, ..Default::default() }.chrome_height(), 46);
        assert_eq!(Settings::default().chrome_height(), 112);
    }

    #[test]
    fn old_settings_file_still_loads() {
        let s: Settings = serde_json::from_str(r#"{"theme":"moss","accent":"","layout":"compact","dark_sites":false}"#).unwrap();
        let s = s.normalized();
        assert_eq!((s.theme.as_str(), s.layout.as_str(), s.search_engine.as_str()), ("moss", "compact", "duckduckgo"));
    }
}
