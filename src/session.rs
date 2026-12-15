//! Сохранение и восстановление открытых вкладок.

use serde::{Deserialize, Serialize};

use crate::{assets, storage, tabs::TabManager};

const FILE: &str = "session.json";

#[derive(Serialize, Deserialize, Default)]
pub struct Session {
    pub active: usize,
    pub tabs: Vec<SavedTab>,
}

#[derive(Serialize, Deserialize)]
pub struct SavedTab {
    /// Пустая строка — новая вкладка.
    pub url: String,
    #[serde(default)]
    pub title: String,
}

impl Session {
    pub fn capture(tabs: &TabManager) -> Self {
        Self {
            active: tabs.active_index(),
            tabs: tabs
                .tabs()
                .iter()
                .map(|t| SavedTab {
                    url: if assets::is_internal(&t.url) { String::new() } else { t.url.clone() },
                    title: t.title.clone(),
                })
                .collect(),
        }
    }

    pub fn load() -> Option<Self> {
        storage::read_json::<Session>(FILE).filter(|s| !s.tabs.is_empty())
    }

    pub fn save(&self) {
        if let Err(e) = storage::write_json(FILE, self) {
            eprintln!("druid: не удалось сохранить сессию: {e}");
        }
    }
}
