use std::time::Instant;

use serde::Serialize;
use wry::WebView;

pub type TabId = u32;

/// Одна вкладка. Если `webview` пуст — страница не загружена (вкладка спит):
/// от неё остались только адрес и заголовок, памяти она не занимает.
pub struct Tab {
    pub id: TabId,
    pub url: String,
    pub title: String,
    pub loading: bool,
    /// На странице играет видео или звук — такую вкладку не усыпляем.
    pub playing: bool,
    /// Адрес иконки сайта (https или data:image).
    pub favicon: String,
    pub webview: Option<WebView>,
    /// С какого момента вкладка в фоне. `None` — вкладка сейчас открыта.
    pub hidden_since: Option<Instant>,
}

impl Tab {
    pub fn new(id: TabId, url: String, title: String) -> Self {
        Self {
            id,
            url,
            title,
            loading: false,
            playing: false,
            favicon: String::new(),
            webview: None,
            hidden_since: Some(Instant::now()),
        }
    }

    pub fn is_asleep(&self) -> bool {
        self.webview.is_none()
    }

    /// Усыпить: уничтожить страницу, оставив адрес и заголовок.
    pub fn sleep(&mut self) {
        self.webview = None;
        self.loading = false;
        self.playing = false;
    }

    pub fn view(&self) -> TabView {
        TabView {
            id: self.id,
            title: self.title.clone(),
            url: crate::app::display_url(&self.url),
            loading: self.loading,
            playing: self.playing,
            asleep: self.is_asleep(),
            favicon: self.favicon.clone(),
        }
    }
}

/// Вкладка в том виде, в котором её видит интерфейс.
#[derive(Serialize)]
pub struct TabView {
    pub id: TabId,
    pub title: String,
    pub url: String,
    pub loading: bool,
    pub playing: bool,
    pub asleep: bool,
    pub favicon: String,
}
