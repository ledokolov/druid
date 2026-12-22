//! ИИ-панель справа от страницы.
//!
//! Состоит из двух WebView:
//! - `ui` — наш интерфейс (`ui/ai.html`): шапка, чат через API, настройки;
//! - `site` — сайт чата (DeepSeek или Qwen) под шапкой, в режиме «сайт».

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use tao::{event_loop::EventLoopProxy, window::Window};
use wry::{PageLoadEvent, WebView, WebViewBuilder};

use crate::{
    ai::{self, AiSettings, AiSettingsUpdate, Message, Stream},
    app::{UserEvent, internal_ipc_handler},
    assets, window as layout,
};

pub struct AiPanel {
    pub open: bool,
    width: u32,
    pub settings: AiSettings,
    ui: Option<WebView>,
    ui_ready: bool,
    /// Пользователь открыл настройки — интерфейсу нужна вся высота панели.
    settings_open: bool,
    site: Option<WebView>,
    site_url: String,
    site_loaded: bool,
    /// Запрос, который надо передать в интерфейс, когда он загрузится.
    pending_query: Option<String>,
    /// Запрос, который надо вписать в сайт чата, когда он загрузится.
    site_query: Option<String>,
    cancel: Option<Arc<AtomicBool>>,
}

impl AiPanel {
    pub fn new() -> Self {
        Self {
            open: false,
            width: layout::AI_PANEL_WIDTH,
            settings: AiSettings::load(),
            ui: None,
            ui_ready: false,
            settings_open: false,
            site: None,
            site_url: String::new(),
            site_loaded: false,
            pending_query: None,
            site_query: None,
            cancel: None,
        }
    }

    /// Сколько места справа занимает панель.
    pub fn reserved(&self, window: &Window) -> u32 {
        if self.open { layout::ai_width(window, self.width) } else { 0 }
    }

    fn site_mode(&self) -> bool {
        self.settings.effective_mode() == "site"
    }

    /// Привести WebView панели в соответствие с состоянием: создать недостающие,
    /// расставить, показать или спрятать. Возвращает `true`, если что-то создано
    /// (тогда панель браузера нужно поднять наверх).
    pub fn layout(&mut self, window: &Window, proxy: &EventLoopProxy<UserEvent>) -> bool {
        let mut created = false;
        if !self.open {
            if let Some(ui) = &self.ui {
                let _ = ui.set_visible(false);
            }
            if let Some(site) = &self.site {
                let _ = site.set_visible(false);
            }
            return false;
        }

        let width = layout::ai_width(window, self.width);
        let show_site = self.site_mode() && !self.settings_open;

        if self.ui.is_none() {
            match build_ui(window, proxy) {
                Ok(view) => {
                    self.ui = Some(view);
                    created = true;
                }
                Err(e) => eprintln!("druid: не удалось создать ИИ-панель: {e}"),
            }
        }

        if show_site {
            let url = ai::site_url(&self.settings.site).to_string();
            if self.site.is_none() {
                match build_site(window, proxy, &url) {
                    Ok(view) => {
                        self.site = Some(view);
                        self.site_url = url;
                        self.site_loaded = false;
                        created = true;
                    }
                    Err(e) => eprintln!("druid: не удалось открыть сайт чата: {e}"),
                }
            } else if self.site_url != url {
                if let Some(site) = &self.site {
                    let _ = site.load_url(&url);
                }
                self.site_url = url;
                self.site_loaded = false;
            }
        }

        if let Some(ui) = &self.ui {
            let _ = ui.set_bounds(layout::ai_ui_bounds(window, width, !show_site));
            let _ = ui.set_visible(true);
        }
        if let Some(site) = &self.site {
            let _ = site.set_bounds(layout::ai_site_bounds(window, width));
            let _ = site.set_visible(show_site);
        }
        created
    }

    // ---------- вопросы ----------

    /// Задать вопрос из адресной строки.
    pub fn ask(&mut self, query: String) {
        self.open = true;
        if self.site_mode() {
            self.site_query = Some(query);
            self.fill_site();
        } else if self.ui_ready {
            self.call_ui(&format!("druidAi.ask({})", js_string(&query)));
        } else {
            self.pending_query = Some(query);
        }
    }

    /// Интерфейс загрузился: отдать настройки и отложенный вопрос.
    /// VPN включили или выключили: сайт ИИ перезагружается по новому пути.
    pub fn vpn_changed(&self) {
        if let Some(site) = &self.site {
            crate::vpn::guard_webrtc(site);
            let _ = site.reload();
        }
    }

    pub fn ui_ready(&mut self) {
        self.ui_ready = true;
        self.push_settings();
        if let Some(query) = self.pending_query.take() {
            self.call_ui(&format!("druidAi.ask({})", js_string(&query)));
        }
    }

    pub fn site_loaded(&mut self) {
        self.site_loaded = true;
        self.fill_site();
    }

    /// Вписать вопрос в поле ввода сайта чата и отправить. Работает, пока сайт
    /// не поменял вёрстку: ищем первое текстовое поле и нажимаем Enter.
    fn fill_site(&mut self) {
        if !self.site_loaded {
            return;
        }
        let (Some(site), Some(query)) = (&self.site, self.site_query.take()) else { return };
        let script = format!(
            r#"(function (q) {{
  function attempt(left) {{
    var el = document.querySelector('textarea') || document.querySelector('[contenteditable="true"]');
    if (!el) {{ if (left > 0) setTimeout(function () {{ attempt(left - 1); }}, 400); return; }}
    el.focus();
    if (el.tagName === 'TEXTAREA') {{
      var setter = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set;
      setter.call(el, q);
    }} else {{
      el.textContent = q;
    }}
    el.dispatchEvent(new Event('input', {{ bubbles: true }}));
    setTimeout(function () {{
      var opts = {{ key: 'Enter', code: 'Enter', keyCode: 13, which: 13, bubbles: true, cancelable: true }};
      el.dispatchEvent(new KeyboardEvent('keydown', opts));
      el.dispatchEvent(new KeyboardEvent('keypress', opts));
      el.dispatchEvent(new KeyboardEvent('keyup', opts));
    }}, 350);
  }}
  attempt(25);
}})({});"#,
            js_string(&query)
        );
        let _ = site.evaluate_script(&script);
        let _ = site.focus();
    }

    /// Отправить переписку модели. `id` — номер ответа, чтобы интерфейс знал, куда писать.
    pub fn send(&mut self, id: u64, messages: Vec<Message>, proxy: &EventLoopProxy<UserEvent>) {
        self.stop();
        if !self.settings.api_ready() {
            self.on_stream(id, Stream::Error("API не настроен: укажите адрес, модель и ключ в настройках.".into()));
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel = Some(cancel.clone());
        let proxy = proxy.clone();
        ai::ask(self.settings.clone(), messages, cancel, move |event| {
            let _ = proxy.send_event(UserEvent::AiStream { id, event });
        });
    }

    pub fn stop(&mut self) {
        if let Some(cancel) = self.cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
    }

    pub fn on_stream(&self, id: u64, event: Stream) {
        let call = match event {
            Stream::Chunk(text) => format!("druidAi.onChunk({id}, {})", js_string(&text)),
            Stream::Done => format!("druidAi.onDone({id})"),
            Stream::Error(message) => format!("druidAi.onError({id}, {})", js_string(&message)),
        };
        self.call_ui(&call);
    }

    // ---------- настройки ----------

    pub fn save_settings(&mut self, update: AiSettingsUpdate) {
        match self.settings.apply(update) {
            Ok(()) => {
                self.settings.save();
                self.push_settings();
            }
            Err(message) => self.call_ui(&format!("druidAi.onSettingsError({})", js_string(&message))),
        }
    }

    pub fn set_settings_open(&mut self, open: bool) {
        self.settings_open = open;
    }

    fn push_settings(&self) {
        self.call_ui(&format!("druidAi.onSettings({})", self.settings.public()));
    }

    /// Выполнить скрипт в интерфейсе панели, если он создан.
    pub fn eval_ui(&self, script: &str) {
        if let Some(ui) = &self.ui {
            let _ = ui.evaluate_script(script);
        }
    }

    fn call_ui(&self, script: &str) {
        if let Some(ui) = &self.ui {
            let _ = ui.evaluate_script(&format!("window.druidAi && {script};"));
        }
    }
}

/// Строка как литерал JavaScript (JSON-строка подходит).
fn js_string(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into())
}

fn build_ui(window: &Window, proxy: &EventLoopProxy<UserEvent>) -> wry::Result<WebView> {
    crate::vpn::with_relay(WebViewBuilder::new())
        .with_bounds(layout::ai_ui_bounds(window, layout::AI_PANEL_WIDTH, true))
        .with_custom_protocol(assets::SCHEME.into(), |_id, req| assets::handle(req))
        .with_url(assets::url("ai.html"))
        .with_ipc_handler(internal_ipc_handler(proxy.clone()))
        .with_devtools(cfg!(debug_assertions))
        .build_as_child(window)
}

fn build_site(window: &Window, proxy: &EventLoopProxy<UserEvent>, url: &str) -> wry::Result<WebView> {
    let load_proxy = proxy.clone();
    let open_proxy = proxy.clone();
    crate::net::as_browser(crate::vpn::with_relay(WebViewBuilder::new()))
        .with_bounds(layout::ai_site_bounds(window, layout::AI_PANEL_WIDTH))
        .with_url(url)
        .with_on_page_load_handler(move |event, _url| {
            if matches!(event, PageLoadEvent::Finished) {
                let _ = load_proxy.send_event(UserEvent::AiSiteLoaded);
            }
        })
        // Ссылки из чата, которые открываются в новом окне, открываем вкладкой.
        .with_new_window_req_handler(move |url, _| {
            let _ = open_proxy.send_event(UserEvent::OpenTab { url });
            wry::NewWindowResponse::Deny
        })
        .with_devtools(cfg!(debug_assertions))
        .build_as_child(window)
        .inspect(crate::vpn::guard_webrtc)
}
