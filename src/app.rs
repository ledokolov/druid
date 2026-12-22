//! Цикл событий приложения: окно, панель интерфейса и вкладки.

use tao::{
    event::{Event, StartCause, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy},
    window::{Window, WindowBuilder},
};
use std::time::Instant;

use wry::{NewWindowResponse, PageLoadEvent, WebView, WebViewBuilder, http::Request};

use crate::{
    bookmarks::Bookmarks,
    history::{self, History},
    import,
    settings::{self, Settings},
    default_browser, newtab, plugins, themes, tiles, update, vpn, weather,
    ai_panel::AiPanel,
    assets,
    ipc::{self, Command, ShellState},
    search,
    session::Session,
    tabs::{
        TabId, TabManager,
        sleep::{self, SleepPolicy},
    },
    window as layout,
};

/// События, которые приходят в цикл из обработчиков WebView и меню.
#[derive(Debug)]
pub enum UserEvent {
    /// Команда от панели или меню.
    Command(Command),
    /// Команда от страницы во вкладке (горячие клавиши, смена адреса).
    Page { tab: TabId, cmd: Command, url: String },
    PageLoad { tab: TabId, started: bool, url: String },
    Title { tab: TabId, title: String },
    /// Страница попросила новое окно (target=_blank, window.open).
    OpenTab { url: String },
    /// Пришли подсказки DuckDuckGo для запроса с номером `seq`.
    Suggestions { seq: u64, items: Vec<String> },
    /// Кусок ответа ИИ, конец ответа или ошибка.
    AiStream { id: u64, event: crate::ai::Stream },
    /// Сайт чата в ИИ-панели загрузился.
    AiSiteLoaded,
    /// Импорт прочитал файлы другого браузера (в фоновом потоке).
    ImportRead(ImportData),
    /// Новости от фоновой проверки или загрузки обновления.
    Update(UpdateEvent),
    /// Результат проверки VPN (номер проверки и состояние).
    VpnChecked(u64, crate::vpn::Status),
    /// Скачана подписка (для какой записи, адрес, название и серверы — или ошибка).
    VpnFetched { existing: Option<u64>, url: String, result: Result<(String, Vec<crate::vpn::Server>), String> },
    /// Пришла погода для новой вкладки.
    Weather(crate::settings::Region, Result<crate::weather::Weather, String>),
    /// Найдены города по запросу из настроек.
    Cities(String, Result<Vec<crate::settings::Region>, String>),
}

/// Флаг запуска после обновления: открыть прошлые вкладки, что бы ни стояло в настройках.
pub const RESTORE_FLAG: &str = "--restore-session";

#[derive(Debug)]
pub enum UpdateEvent {
    Checked(Result<Option<update::Available>, String>),
    Progress(u8),
    /// Новая версия уже на месте — пора перезапускаться.
    Installed(std::path::PathBuf),
    Failed(String),
}

/// Как часто проверять обновления, и через сколько после запуска — первый раз.
const UPDATE_EVERY: std::time::Duration = std::time::Duration::from_secs(6 * 3600);
const UPDATE_FIRST: std::time::Duration = std::time::Duration::from_secs(15);

/// Что прочитал импорт; объединяется с нашими данными уже в основном потоке.
#[derive(Debug)]
pub struct ImportData {
    report: import::Report,
    bookmarks: Option<(Vec<crate::bookmarks::NewNode>, Vec<crate::bookmarks::NewNode>)>,
    history: Option<Vec<history::Entry>>,
}

/// Скрипты, которые встраиваются в каждую страницу.
const PAGE_SCRIPT: &str = include_str!("../ui/inject/page.js");
const KEYS_SCRIPT: &str = include_str!("../ui/inject/keys.js");

struct App {
    window: Window,
    shell: WebView,
    /// Текущая высота панели: больше обычной, пока открыт список подсказок.
    shell_height: u32,
    tabs: TabManager,
    sleep: SleepPolicy,
    next_sleep_check: Instant,
    ai: AiPanel,
    bookmarks: Bookmarks,
    history: History,
    update: update::Status,
    /// Найденная, но ещё не установленная версия.
    update_found: Option<update::Available>,
    next_update_check: Instant,
    plugins: Vec<plugins::Plugin>,
    /// Код включённых плагинов для новых страниц.
    plugin_script: String,
    weather: weather::Cache,
    tiles: tiles::Tiles,
    vpn: vpn::Config,
    vpn_status: vpn::Status,
    /// Номер проверки VPN: ответ устаревшей проверки игнорируем.
    vpn_check: u64,
    /// Маршрут, который сейчас применён: чтобы не перезагружать сайты без нужды.
    vpn_applied: Option<vpn::Server>,
    favicons: tiles::Favicons,
    default_browser: default_browser::Status,
    /// Когда перепроверить, не стал ли Druid браузером по умолчанию.
    next_default_check: Option<Instant>,
    proxy: EventLoopProxy<UserEvent>,
    #[cfg(target_os = "macos")]
    _menu: muda::Menu,
}

impl App {
    // ---------- команды ----------

    fn handle_command(&mut self, cmd: Command) {
        match cmd {
            Command::Navigate { input } => self.navigate(&search::resolve(&input)),
            Command::Back => self.with_active_view(|v| v.go_back()),
            Command::Forward => self.with_active_view(|v| v.go_forward()),
            Command::Reload => self.with_active_view(|v| v.reload()),
            Command::Stop => self.with_active_view(|v| v.evaluate_script("window.stop()")),
            Command::Home => self.navigate(&assets::newtab_url()),
            Command::NewTab => self.open_tab(None),
            Command::CloseTab { id } => self.close_tab(id.unwrap_or(self.tabs.active_id())),
            Command::ReopenTab => {
                if let Some(id) = self.tabs.reopen() {
                    self.tabs.select(id);
                    self.tabs_changed();
                }
            }
            Command::SelectTab { id } => {
                if self.tabs.select(id) {
                    self.tabs_changed();
                }
            }
            Command::SelectIndex { index } => {
                let changed = if index >= 8 { self.tabs.select_last() } else { self.tabs.select_index(index) };
                if changed {
                    self.tabs_changed();
                }
            }
            Command::NextTab => {
                if self.tabs.select_relative(1) {
                    self.tabs_changed();
                }
            }
            Command::PrevTab => {
                if self.tabs.select_relative(-1) {
                    self.tabs_changed();
                }
            }
            Command::FocusAddress => self.focus_address(),
            Command::Quit => self.quit(),
            Command::ShellReady => {
                self.push_state();
                self.push_bookmarks();
            }
            Command::SleepInactive => {
                let now = Instant::now();
                if !sleep::put_to_sleep(&mut self.tabs, now, std::time::Duration::ZERO).is_empty() {
                    self.push_state();
                }
            }
            Command::Suggest { query, seq } => {
                self.show_local_matches(&query, seq);
                self.fetch_suggestions(query, seq);
            }
            Command::ShellHeight { height } => {
                self.shell_height = height;
                let _ = self.shell.set_bounds(layout::shell_bounds(&self.window, height));
            }
            // «Ищет DuckDuckGo. Отвечает ИИ»: результаты поиска во вкладке, ответ — в панели.
            Command::AskAi { query } => {
                self.navigate(&search::search_url(&query));
                self.ai.ask(query);
                self.ai_changed();
            }
            Command::ToggleAi => {
                self.ai.open = !self.ai.open;
                self.ai_changed();
            }
            Command::AiReady => self.ai.ui_ready(),
            Command::AiSend { id, messages } => self.ai.send(id, messages, &self.proxy),
            Command::AiStop => self.ai.stop(),
            Command::AiSaveSettings { settings } => {
                self.ai.save_settings(settings);
                self.ai_changed();
            }
            Command::OpenSettings { section } => self.open_settings(section),
            Command::SettingsReady => self.push_settings(),
            Command::SaveSettings { settings } => self.apply_settings(settings::update(settings)),
            Command::OpenUrl { url } => {
                if url.starts_with("https://") || url.starts_with("http://") {
                    self.open_tab(Some(url));
                }
            }
            Command::AiSettingsOpen { open } => {
                self.ai.set_settings_open(open);
                self.ai_changed();
            }
            Command::ToggleBookmark => self.toggle_bookmark(),
            Command::ToggleBookmarksBar => {
                let current = settings::current();
                let next = Settings { bookmarks_bar: !current.bookmarks_bar, ..current };
                self.apply_settings(settings::update(next));
            }
            Command::OpenLibrary => self.open_internal(assets::library_url()),
            Command::OpenBookmark { url, new_tab } => {
                if url.starts_with("https://") || url.starts_with("http://") {
                    if new_tab { self.open_tab(Some(url)) } else { self.navigate(&url) }
                }
            }
            Command::LibraryReady => self.push_library(),
            Command::RemoveBookmark { id } => {
                if self.bookmarks.remove(id) {
                    self.bookmarks_changed();
                }
            }
            Command::RenameBookmark { id, title } => {
                if self.bookmarks.rename(id, &title) {
                    self.bookmarks_changed();
                }
            }
            Command::SearchHistory { query } => self.push_history_search(&query),
            Command::RemoveHistory { url } => {
                self.history.remove(&url);
                self.history.save_if_dirty();
                self.favicons.save_if_dirty();
                self.push_library();
            }
            Command::ClearHistory => {
                self.history.clear();
                self.history.save_if_dirty();
                self.favicons.save_if_dirty();
                self.push_library();
            }
            Command::ImportScan => {
                let sources = serde_json::to_string(&import::sources()).unwrap_or_else(|_| "[]".into());
                self.eval_on_page(&assets::settings_url(), &format!("window.druidSettings && window.druidSettings.onImportSources({sources});"));
            }
            Command::ImportRun { path, bookmarks, history } => self.start_import(path, bookmarks, history),
            Command::NewtabReady => self.push_newtab(),
            Command::TileAdd { title, url } => match tile_url(&url) {
                Some(url) => {
                    self.tiles.add(&title, &url);
                    self.push_newtab();
                }
                None => self.newtab_error("Это не похоже на адрес сайта"),
            },
            Command::TileEdit { old_url, title, url } => match tile_url(&url) {
                Some(url) => {
                    self.tiles.edit(&old_url, &title, &url);
                    self.push_newtab();
                }
                None => self.newtab_error("Это не похоже на адрес сайта"),
            },
            Command::TileRemove { url } => {
                self.tiles.remove(&url);
                self.push_newtab();
            }
            Command::TilesReorder { urls } => {
                let shown = self.tiles.shown(self.history.entries(), &self.favicons);
                self.tiles.reorder(&urls, &shown);
                self.push_newtab();
            }
            Command::VpnToggle { enabled } => {
                let on = enabled.unwrap_or(!self.vpn.enabled);
                if on && !vpn::supported() {
                    self.push_state();
                    self.push_settings();
                } else if on && self.vpn.active_server().is_none() {
                    // Серверов нет — ведём в настройки, где их добавляют.
                    self.open_settings(Some("vpn".into()));
                } else {
                    self.vpn.set_enabled(on);
                    self.vpn_route_changed();
                }
            }
            Command::VpnSelect { id } => {
                if self.vpn.select(id) {
                    self.vpn_maybe_changed();
                }
            }
            Command::VpnAdd { server } => {
                if crate::xray::is_subscription(&server.link) {
                    self.fetch_subscription(None, server.link.trim().to_string());
                    return;
                }
                let result = self.vpn.add(server);
                self.vpn_maybe_changed();
                self.vpn_added(result.err());
            }
            Command::VpnRemove { id } => {
                self.vpn.remove(id);
                self.vpn_maybe_changed();
            }
            Command::VpnRefresh { id } => {
                if let Some(url) = self.vpn.subscription_url(id) {
                    self.fetch_subscription(Some(id), url);
                }
            }
            Command::VpnRemoveSubscription { id } => {
                self.vpn.remove_subscription(id);
                self.vpn_maybe_changed();
            }
            Command::VpnCheck => self.vpn_route_changed(),
            Command::TilesReset => {
                self.tiles.reset();
                self.push_newtab();
            }
            Command::RegionSearch { query } => {
                let proxy = self.proxy.clone();
                std::thread::spawn(move || {
                    let result = weather::search_city(&query);
                    let _ = proxy.send_event(UserEvent::Cities(query, result));
                });
            }
            Command::SetBackgroundImage { data_url } => {
                let result = newtab::save_background(&data_url);
                if result.is_ok() {
                    let next = Settings { newtab_background: "custom".into(), ..settings::current() };
                    self.apply_settings(settings::update(next));
                }
                let json = serde_json::to_string(&result.err()).unwrap_or_default();
                self.eval_on_page(&assets::settings_url(), &format!("window.druidSettings && window.druidSettings.onBackgroundSaved({json});"));
            }
            Command::DismissDefaultPrompt => {
                let next = Settings { default_browser_prompt: false, ..settings::current() };
                settings::update(next);
                self.push_newtab();
                self.push_settings();
            }
            Command::SetDefaultBrowser => {
                if let Err(e) = default_browser::make_default() {
                    eprintln!("druid: браузер по умолчанию: {e}");
                    let json = serde_json::to_string(&e).unwrap_or_default();
                    self.eval_on_page(&assets::settings_url(), &format!("window.druidSettings && window.druidSettings.onDefaultError({json});"));
                }
                // macOS спрашивает подтверждение в своём окне — перепроверим чуть позже.
                self.next_default_check = Some(Instant::now() + std::time::Duration::from_secs(3));
            }
            Command::PluginsReload => self.reload_plugins(),
            Command::OpenPluginsFolder => plugins::open_folder(),
            Command::CheckUpdate => self.check_update(),
            Command::InstallUpdate => self.install_update(),
            Command::UrlChanged | Command::Media { .. } | Command::Favicon { .. } => {}
        }
    }

    fn page_command(&mut self, tab: TabId, cmd: Command, url: String) {
        match cmd {
            Command::UrlChanged => {
                if let Some(t) = self.tabs.get_mut(tab) {
                    if t.url != url && settings::current().save_history {
                        self.history.visit(&url, "", history::now());
                    }
                    t.url = url;
                }
                self.push_state();
            }
            Command::Media { playing } => {
                let active = self.tabs.active_id();
                if let Some(t) = self.tabs.get_mut(tab) {
                    t.playing = playing;
                    // Фоновая вкладка, где звук закончился, отсчитывает простой заново.
                    if !playing && t.id != active {
                        t.hidden_since = Some(Instant::now());
                    }
                }
                self.push_state();
            }
            Command::Favicon { url: icon } => {
                let ok = (icon.starts_with("https://") || icon.starts_with("http://") || icon.starts_with("data:image/"))
                    && icon.len() <= 100_000;
                if let Some(t) = self.tabs.get_mut(tab) {
                    if ok && t.favicon != icon {
                        // Запоминаем иконку сайта — она нужна плиткам новой вкладки.
                        self.favicons.set(&t.url, &icon);
                        t.favicon = icon;
                        self.push_state();
                    }
                }
            }
            // Горячие клавиши засчитываем только от активной вкладки.
            cmd if tab == self.tabs.active_id() => self.handle_command(cmd),
            _ => {}
        }
    }

    fn navigate(&mut self, url: &str) {
        if let Some(tab) = self.tabs.active_mut() {
            tab.url = url.to_string();
        }
        self.ensure_active_view();
        self.with_active_view(|v| v.load_url(url));
        self.with_active_view(|v| v.focus());
    }

    fn with_active_view(&self, f: impl FnOnce(&WebView) -> wry::Result<()>) {
        if let Some(view) = self.tabs.active().and_then(|t| t.webview.as_ref()) {
            if let Err(e) = f(view) {
                eprintln!("druid: ошибка WebView: {e}");
            }
        }
    }

    // ---------- вкладки ----------

    /// Открыть новую вкладку после активной. Без адреса — страница новой вкладки.
    fn open_tab(&mut self, url: Option<String>) {
        let blank = url.is_none();
        let url = url.unwrap_or_else(assets::newtab_url);
        let id = self.tabs.insert_after_active(url, String::new());
        self.tabs.select(id);
        self.tabs_changed();
        if blank {
            self.focus_address();
        }
    }

    fn close_tab(&mut self, id: TabId) {
        // Страница уничтожается вместе со вкладкой (WebView удаляется при drop).
        if self.tabs.close(id).is_none() {
            return;
        }
        if self.tabs.tabs().is_empty() {
            self.open_tab(None);
        } else {
            self.tabs_changed();
        }
    }

    /// После любого изменения набора вкладок или активной вкладки:
    /// показать нужную страницу, обновить панель и сохранить сессию.
    fn tabs_changed(&mut self) {
        self.ensure_active_view();
        let active = self.tabs.active_id();
        for tab in self.tabs.tabs() {
            if let Some(view) = &tab.webview {
                let _ = view.set_visible(tab.id == active);
            }
        }
        self.with_active_view(|v| v.focus());
        self.update_window_title();
        self.push_state();
        self.save_session();
    }

    /// У активной вкладки должна быть страница: создаём её, если вкладка спала.
    fn ensure_active_view(&mut self) {
        let Some(tab) = self.tabs.active() else { return };
        if tab.webview.is_some() {
            return;
        }
        let (id, url) = (tab.id, tab.url.clone());
        match self.build_tab_view(id, &url) {
            Ok(view) => {
                if let Some(tab) = self.tabs.get_mut(id) {
                    tab.webview = Some(view);
                }
                // Новая страница легла поверх панели — возвращаем панель наверх.
                layout::raise(&self.shell, &self.window);
            }
            Err(e) => eprintln!("druid: не удалось создать страницу: {e}"),
        }
    }

    fn build_tab_view(&self, tab: TabId, url: &str) -> wry::Result<WebView> {
        let ipc_proxy = self.proxy.clone();
        let load_proxy = self.proxy.clone();
        let title_proxy = self.proxy.clone();
        let window_proxy = self.proxy.clone();

        let mut builder = crate::net::as_browser(vpn::with_relay(WebViewBuilder::new()))
            .with_bounds(self.content_bounds())
            .with_custom_protocol(assets::SCHEME.into(), |_id, req| assets::handle(req))
            .with_url(url)
            .with_initialization_script(page_init_script(&self.plugin_script))
            .with_ipc_handler(move |req: Request<String>| {
                if let Ok(cmd) = serde_json::from_str::<Command>(req.body()) {
                    // Наши встроенные страницы во вкладке (настройки) — полное доверие.
                    if assets::is_internal(&req.uri().to_string()) {
                        let _ = ipc_proxy.send_event(UserEvent::Command(cmd));
                    } else if cmd.allowed_from_page() {
                        let url = req.uri().to_string();
                        let _ = ipc_proxy.send_event(UserEvent::Page { tab, cmd, url });
                    }
                }
            })
            .with_on_page_load_handler(move |event, url| {
                let started = matches!(event, PageLoadEvent::Started);
                let _ = load_proxy.send_event(UserEvent::PageLoad { tab, started, url });
            })
            .with_document_title_changed_handler(move |title| {
                let _ = title_proxy.send_event(UserEvent::Title { tab, title });
            })
            .with_new_window_req_handler(move |url, _features| {
                let _ = window_proxy.send_event(UserEvent::OpenTab { url });
                NewWindowResponse::Deny
            })
            .with_devtools(cfg!(debug_assertions));

        if !cfg!(target_os = "macos") {
            builder = builder.with_initialization_script(KEYS_SCRIPT);
        }
        let view = builder.build_as_child(&self.window)?;
        vpn::guard_webrtc(&view);
        Ok(view)
    }

    // ---------- события страниц ----------

    fn page_load(&mut self, id: TabId, started: bool, url: String) {
        let Some(tab) = self.tabs.get_mut(id) else { return };
        tab.loading = started;
        // Ушли на другой сайт — старая иконка больше не подходит.
        if site_of(&tab.url) != site_of(&url) {
            tab.favicon.clear();
        }
        tab.url = url;
        if !started {
            let title = tab.title.clone();
            if settings::current().save_history {
                self.history.visit(&tab.url, &title, history::now());
            }
            self.save_session();
            // Тёмный режим для сайтов: вкладка могла быть создана до переключения настройки.
            if let Some(view) = self.tabs.get(id).and_then(|t| t.webview.as_ref()) {
                let dark = settings::current().dark_sites;
                let _ = view.evaluate_script(&format!("window.__druidSetDark && window.__druidSetDark({dark});"));
            }
        }
        self.push_state();
    }

    fn title_changed(&mut self, id: TabId, title: String) {
        let Some(tab) = self.tabs.get_mut(id) else { return };
        self.history.set_title(&tab.url, &title);
        tab.title = title;
        if id == self.tabs.active_id() {
            self.update_window_title();
        }
        self.push_state();
    }

    // ---------- панель и окно ----------

    fn push_state(&self) {
        let active = self.tabs.active();
        let state = ShellState {
            tabs: self.tabs.views(),
            active: self.tabs.active_id(),
            url: active.map(|t| display_url(&t.url)).unwrap_or_default(),
            loading: active.is_some_and(|t| t.loading),
            memory_low: self.sleep.memory_low(),
            ai_open: self.ai.open,
            layout: settings::current().layout,
            chrome_height: layout::chrome_height(),
            bookmarked: active.is_some_and(|t| self.bookmarks.contains(&t.url)),
            bookmarks_bar: settings::current().bookmarks_bar,
            update: self.update.clone(),
            sleep_minutes: settings::current().sleep_minutes,
            search_name: search::engine(&settings::current().search_engine).name,
            vpn: self.vpn_view(),
        };
        let _ = self.shell.evaluate_script(&ipc::state_script(&state));
    }

    /// Подсказки запрашиваются в отдельном потоке, чтобы не тормозить окно.
    fn fetch_suggestions(&self, query: String, seq: u64) {
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let items = search::suggestions(&query);
            let _ = proxy.send_event(UserEvent::Suggestions { seq, items });
        });
    }

    fn show_suggestions(&self, seq: u64, items: Vec<String>) {
        let json = serde_json::to_string(&items).unwrap_or_else(|_| "[]".into());
        let _ = self.shell.evaluate_script(&format!("window.druid && window.druid.onSuggestions({seq}, {json});"));
    }

    fn focus_address(&self) {
        let _ = self.shell.focus();
        let _ = self.shell.evaluate_script("window.druid && window.druid.focusAddress();");
    }

    fn update_window_title(&self) {
        let title = self.tabs.active().map(|t| t.title.trim()).unwrap_or("");
        self.window.set_title(&if title.is_empty() { "Druid".into() } else { format!("{title} — Druid") });
    }

    fn content_bounds(&self) -> wry::Rect {
        layout::content_bounds(&self.window, self.ai.reserved(&self.window))
    }

    fn resize(&mut self) {
        let _ = self.shell.set_bounds(layout::shell_bounds(&self.window, self.shell_height));
        self.layout_pages();
    }

    /// Расставить страницы вкладок и ИИ-панель.
    fn layout_pages(&mut self) {
        let bounds = self.content_bounds();
        for tab in self.tabs.tabs() {
            if let Some(view) = &tab.webview {
                let _ = view.set_bounds(bounds);
            }
        }
        if self.ai.layout(&self.window, &self.proxy) {
            layout::raise(&self.shell, &self.window);
        }
    }

    // ---------- настройки ----------

    /// Открыть настройки; `section` — сразу на нужном разделе.
    fn open_settings(&mut self, section: Option<String>) {
        let base = assets::settings_url();
        let section = section.filter(|s| s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') && s.len() < 32);
        let existing = self.tabs.tabs().iter().find(|t| t.url.starts_with(&base)).map(|t| t.id);
        // Пока открыты настройки — узнаём, не стал ли Druid браузером по умолчанию.
        self.default_browser = default_browser::status();
        match existing {
            Some(id) => {
                self.tabs.select(id);
                self.tabs_changed();
                if let Some(section) = section {
                    self.eval_on_page(&base, &format!("window.druidSettings && window.druidSettings.show('{section}');"));
                }
                self.push_settings();
            }
            None => self.open_tab(Some(match section {
                Some(s) => format!("{base}#{s}"),
                None => base,
            })),
        }
    }

    /// Открыть встроенную страницу: переключиться на уже открытую вкладку или открыть новую.
    fn open_internal(&mut self, url: String) {
        let existing = self.tabs.tabs().iter().find(|t| t.url.starts_with(&url)).map(|t| t.id);
        match existing {
            Some(id) => {
                self.tabs.select(id);
                self.tabs_changed();
            }
            None => self.open_tab(Some(url)),
        }
    }

    /// Выполнить скрипт во всех открытых вкладках со встроенной страницей `url`.
    fn eval_on_page(&self, url: &str, script: &str) {
        for tab in self.tabs.tabs().iter().filter(|t| t.url.starts_with(url)) {
            if let Some(view) = &tab.webview {
                let _ = view.evaluate_script(script);
            }
        }
    }

    /// Отправить текущие настройки на открытые страницы настроек.
    fn push_settings(&self) {
        let state = serde_json::json!({
            "settings": settings::current(),
            "themes": themes::THEMES,
            "version": update::VERSION,
            "update": self.update,
            "engines": search::ENGINES,
            "sleep_choices": settings::SLEEP_CHOICES,
            "plugins": self.plugins.iter().map(|p| &p.info).collect::<Vec<_>>(),
            "plugins_dir": plugins::dir(),
            "default_browser": self.default_browser,
            "history_count": self.history.entries().len(),
            "platform": std::env::consts::OS,
            "has_custom": newtab::has_background(),
            "vpn": self.vpn_view(),
            "vpn_traffic": vpn::traffic(),
        });
        let script = format!("window.druidSettings && window.druidSettings.onState({state});");
        self.eval_on_page(&assets::settings_url(), &script);
    }

    // ---------- закладки и история ----------

    fn toggle_bookmark(&mut self) {
        let Some(tab) = self.tabs.active() else { return };
        if !history::is_recordable(&tab.url) {
            return;
        }
        let (url, title) = (tab.url.clone(), tab.title.clone());
        self.bookmarks.toggle(&url, &title);
        self.bookmarks_changed();
    }

    fn bookmarks_changed(&mut self) {
        self.bookmarks.save();
        self.push_state();
        self.push_bookmarks();
        self.push_library();
    }

    /// Панель закладок в интерфейсе.
    fn push_bookmarks(&self) {
        let json = serde_json::to_string(&self.bookmarks.bar).unwrap_or_else(|_| "[]".into());
        let _ = self.shell.evaluate_script(&format!("window.druid && window.druid.onBookmarks({json});"));
    }

    /// Совпадения из закладок и истории — сразу, не дожидаясь подсказок DuckDuckGo.
    fn show_local_matches(&self, query: &str, seq: u64) {
        let found = history::search(query, self.history.entries(), &self.bookmarks.links(), 4);
        let json = serde_json::to_string(&found).unwrap_or_else(|_| "[]".into());
        let _ = self.shell.evaluate_script(&format!("window.druid && window.druid.onLocal({seq}, {json});"));
    }

    /// Страница «Закладки и история»: всё дерево закладок и недавняя история.
    fn push_library(&self) {
        const RECENT: usize = 1500;
        let entries = self.history.entries();
        let state = serde_json::json!({
            "bar": self.bookmarks.bar,
            "other": self.bookmarks.other,
            "history": &entries[..entries.len().min(RECENT)],
            "history_total": entries.len(),
        });
        self.eval_on_page(&assets::library_url(), &format!("window.druidLibrary && window.druidLibrary.onState({state});"));
    }

    fn push_history_search(&self, query: &str) {
        let q = query.trim().to_lowercase();
        let found: Vec<&history::Entry> = self
            .history
            .entries()
            .iter()
            .filter(|e| q.is_empty() || e.url.to_lowercase().contains(&q) || e.title.to_lowercase().contains(&q))
            .take(1500)
            .collect();
        let json = serde_json::json!({ "query": query, "items": found });
        self.eval_on_page(&assets::library_url(), &format!("window.druidLibrary && window.druidLibrary.onSearch({json});"));
    }

    // ---------- обновления ----------

    fn set_update(&mut self, status: update::Status) {
        self.update = status;
        self.push_state();
        self.push_settings();
    }

    fn check_update(&mut self) {
        self.next_update_check = Instant::now() + UPDATE_EVERY;
        if !update::configured() {
            self.set_update(update::Status::Disabled);
            return;
        }
        if matches!(self.update, update::Status::Checking | update::Status::Downloading { .. } | update::Status::Restarting { .. }) {
            return;
        }
        self.set_update(update::Status::Checking);
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let _ = proxy.send_event(UserEvent::Update(UpdateEvent::Checked(update::check())));
        });
    }

    fn install_update(&mut self) {
        let Some(found) = self.update_found.clone() else {
            self.check_update();
            return;
        };
        if matches!(self.update, update::Status::Downloading { .. } | update::Status::Restarting { .. }) {
            return;
        }
        self.set_update(update::Status::Downloading { version: found.version.clone(), percent: 0 });
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let mut last = 0;
            let result = update::download(&found, |p| {
                if p != last {
                    last = p;
                    let _ = proxy.send_event(UserEvent::Update(UpdateEvent::Progress(p)));
                }
            })
            .and_then(|bytes| {
                let target = update::install_target()?;
                update::install(&bytes, &target)?;
                Ok(target)
            });
            let event = match result {
                Ok(target) => UpdateEvent::Installed(target),
                Err(e) => UpdateEvent::Failed(e),
            };
            let _ = proxy.send_event(UserEvent::Update(event));
        });
    }

    fn on_update(&mut self, event: UpdateEvent) {
        let found_version = || self.update_found.as_ref().map(|u| u.version.clone());
        match event {
            UpdateEvent::Checked(Ok(Some(found))) => {
                eprintln!("druid: доступна версия {}", found.version);
                let status = update::Status::Available { version: found.version.clone(), notes: found.notes.clone() };
                self.update_found = Some(found);
                self.set_update(status);
            }
            UpdateEvent::Checked(Ok(None)) => {
                self.update_found = None;
                self.set_update(update::Status::UpToDate);
            }
            UpdateEvent::Checked(Err(message)) => {
                eprintln!("druid: проверка обновлений: {message}");
                let version = found_version();
                self.set_update(update::Status::Error { message, version });
            }
            UpdateEvent::Progress(percent) => {
                if let update::Status::Downloading { version, .. } = &self.update {
                    let version = version.clone();
                    self.set_update(update::Status::Downloading { version, percent });
                }
            }
            UpdateEvent::Failed(message) => {
                eprintln!("druid: обновление не установлено: {message}");
                let version = found_version();
                self.set_update(update::Status::Error { message, version });
            }
            UpdateEvent::Installed(target) => {
                let version = found_version().unwrap_or_default();
                eprintln!("druid: установлена версия {version}, перезапуск");
                self.set_update(update::Status::Restarting { version: version.clone() });
                // Сессия и история — на диск до запуска новой версии: она откроет те же вкладки.
                self.save_session();
                self.history.save_if_dirty();
                self.favicons.save_if_dirty();
                match update::relaunch(&target) {
                    Ok(()) => std::process::exit(0),
                    Err(e) => self.set_update(update::Status::Error {
                        message: format!("версия {version} установлена, но {e}. Закройте и откройте Druid"),
                        version: None,
                    }),
                }
            }
        }
    }

    // ---------- импорт ----------

    /// Файлы другого браузера читаются в фоновом потоке — история бывает большой.
    fn start_import(&self, path: String, want_bookmarks: bool, want_history: bool) {
        // Импортируем только из профиля, который сами нашли, — путь со страницы не доверяем.
        let Some(source) = import::find_source(&path) else { return };
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let dir = std::path::PathBuf::from(&source.path);
            let mut report = import::Report { source: source.name.clone(), ..Default::default() };
            let bookmarks = (want_bookmarks && source.has_bookmarks)
                .then(|| import::read_bookmarks(&dir))
                .and_then(|r| r.map_err(|e| report.errors.push(e)).ok());
            let history = (want_history && source.has_history)
                .then(|| import::read_history(&dir))
                .and_then(|r| r.map_err(|e| report.errors.push(e)).ok());
            let _ = proxy.send_event(UserEvent::ImportRead(ImportData { report, bookmarks, history }));
        });
    }

    fn finish_import(&mut self, data: ImportData) {
        let mut report = data.report;
        if let Some((bar, other)) = data.bookmarks {
            let added = self.bookmarks.import(bar, other);
            report.links = added.links;
            report.folders = added.folders;
        }
        if let Some(entries) = data.history {
            report.history = self.history.import(entries);
            self.history.save_if_dirty();
                self.favicons.save_if_dirty();
        }
        eprintln!(
            "druid: импорт из «{}»: закладок {}, папок {}, записей истории {}",
            report.source, report.links, report.folders, report.history
        );
        self.bookmarks_changed();
        let json = serde_json::to_string(&report).unwrap_or_else(|_| "{}".into());
        self.eval_on_page(&assets::settings_url(), &format!("window.druidSettings && window.druidSettings.onImportDone({json});"));
    }

    // ---------- новая вкладка ----------

    /// Отправить новой вкладке фон, погоду и предложение стать браузером по умолчанию.
    fn push_newtab(&self) {
        let s = settings::current();
        let weather = s.region.as_ref().filter(|_| s.newtab_weather).and_then(|r| self.weather.get(r));
        let ask_default = s.default_browser_prompt && self.default_browser.is_default == Some(false) && self.default_browser.can_set;
        let state = serde_json::json!({
            "background": s.newtab_background,
            "shortcuts": s.newtab_shortcuts,
            "show_weather": s.newtab_weather,
            "region": s.region,
            "weather": weather,
            "ask_default": ask_default,
            "tiles": self.tiles.shown(self.history.entries(), &self.favicons),
            "max_tiles": tiles::MAX,
        });
        self.eval_on_page(&assets::newtab_url(), &format!("window.druidNewtab && window.druidNewtab.onState({state});"));
        // Погоды нет в кеше — спросим в фоне, страница обновится, когда придёт ответ.
        if let (Some(region), true, None) = (s.region.clone(), s.newtab_weather, weather) {
            let proxy = self.proxy.clone();
            std::thread::spawn(move || {
                let result = weather::fetch(&region);
                let _ = proxy.send_event(UserEvent::Weather(region, result));
            });
        }
    }

    // ---------- VPN ----------

    fn vpn_view(&self) -> vpn::View {
        vpn::View {
            status: self.vpn_status.clone(),
            server: self.vpn.active_server().map(|s| s.name.clone()).unwrap_or_default(),
            servers: self.vpn.views(),
            subscriptions: self.vpn.subscription_views(),
            xray: crate::xray::available(),
            device: crate::xray::device_id(),
            active: self.vpn.active,
            supported: vpn::supported(),
        }
    }

    /// Ответ странице настроек на «Добавить» (ошибка или `null`).
    fn vpn_added(&self, error: Option<String>) {
        let json = serde_json::to_string(&error).unwrap_or_default();
        self.eval_on_page(&assets::settings_url(), &format!("window.druidSettings && window.druidSettings.onVpnAdded({json});"));
    }

    /// Скачать подписку в фоне: новую (`existing` = None) или обновить сохранённую.
    fn fetch_subscription(&self, existing: Option<u64>, url: String) {
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let result = crate::xray::fetch_subscription(&url).map(|f| (f.name, f.servers));
            let _ = proxy.send_event(UserEvent::VpnFetched { existing, url, result });
        });
    }

    fn on_vpn_fetched(&mut self, existing: Option<u64>, url: String, result: Result<(String, Vec<vpn::Server>), String>) {
        let error = match result {
            Ok((name, servers)) => {
                // Подписку успели удалить, пока она обновлялась, — не возвращаем её.
                if existing.is_some_and(|id| self.vpn.subscription_url(id).is_none()) {
                    return;
                }
                self.vpn.set_subscription(existing, name, url, servers, history::now());
                self.vpn_maybe_changed();
                None
            }
            Err(e) => Some(format!("Подписка: {e}")),
        };
        self.push_state();
        self.push_settings();
        self.vpn_added(error);
    }

    /// Маршрут мог измениться (добавили, удалили, выбрали сервер) — применяем, только если правда изменился.
    fn vpn_maybe_changed(&mut self) {
        if self.vpn.route().filter(|_| vpn::supported()) != self.vpn_applied {
            self.vpn_route_changed();
        } else {
            self.push_state();
            self.push_settings();
        }
    }

    /// Маршрут сменился: перенастроить ретранслятор, перезагрузить страницы
    /// и проверить, какой IP теперь видят сайты.
    fn vpn_route_changed(&mut self) {
        let route = self.vpn.route().filter(|_| vpn::supported());
        self.vpn_applied = route.clone();
        self.vpn_check += 1;
        let (n, proxy) = (self.vpn_check, self.proxy.clone());
        match route {
            None => {
                crate::xray::stop();
                vpn::set_route(n, None);
                self.vpn_status = vpn::Status::Off;
                self.reload_sites();
            }
            // VLESS и др.: пока запускается Xray, соединения ждут его (не уходят напрямую),
            // если не запустился — отказывают.
            Some(server) if server.kind.needs_xray() => {
                vpn::set_route(n, Some(vpn::pending()));
                self.vpn_status = vpn::Status::Connecting;
                std::thread::spawn(move || {
                    let status = match crate::xray::start(n, &server.link) {
                        Ok(local) => {
                            if !vpn::set_route(n, Some(local.clone())) {
                                crate::xray::stop_if(n);
                                return;
                            }
                            vpn::check(&local)
                        }
                        Err(message) => {
                            vpn::set_route(n, Some(vpn::blocked()));
                            vpn::Status::Error { message }
                        }
                    };
                    let _ = proxy.send_event(UserEvent::VpnChecked(n, status));
                });
                self.reload_sites();
            }
            Some(server) => {
                crate::xray::stop();
                vpn::set_route(n, Some(server.clone()));
                self.vpn_status = vpn::Status::Connecting;
                std::thread::spawn(move || {
                    let status = vpn::check(&server);
                    let _ = proxy.send_event(UserEvent::VpnChecked(n, status));
                });
                self.reload_sites();
            }
        }
        self.push_state();
        self.push_settings();
    }

    /// Ретранслятор оборвал старые соединения — перезагружаем все открытые сайты,
    /// уже с новым путём и с WebRTC, включённым или выключенным под VPN.
    fn reload_sites(&self) {
        for tab in self.tabs.tabs() {
            if let Some(view) = tab.webview.as_ref().filter(|_| history::is_recordable(&tab.url)) {
                vpn::guard_webrtc(view);
                let _ = view.reload();
            }
        }
        self.ai.vpn_changed();
    }

    fn on_vpn_checked(&mut self, n: u64, status: vpn::Status) {
        if n != self.vpn_check || !self.vpn.enabled {
            return;
        }
        if let vpn::Status::Error { message } = &status {
            eprintln!("druid: VPN: {message}");
        }
        self.vpn_status = status;
        self.push_state();
        self.push_settings();
    }

    fn newtab_error(&self, message: &str) {
        let json = serde_json::to_string(message).unwrap_or_default();
        self.eval_on_page(&assets::newtab_url(), &format!("window.druidNewtab && window.druidNewtab.onError({json});"));
    }

    fn on_weather(&mut self, region: crate::settings::Region, result: Result<weather::Weather, String>) {
        match result {
            Ok(w) => {
                self.weather.put(region, w);
                self.push_newtab();
            }
            Err(e) => eprintln!("druid: погода: {e}"),
        }
    }

    fn on_cities(&self, query: String, result: Result<Vec<crate::settings::Region>, String>) {
        let json = match result {
            Ok(list) => serde_json::json!({ "query": query, "items": list }),
            Err(e) => serde_json::json!({ "query": query, "error": e }),
        };
        self.eval_on_page(&assets::settings_url(), &format!("window.druidSettings && window.druidSettings.onCities({json});"));
    }

    // ---------- плагины ----------

    /// Перечитать папку плагинов. Фоновые вкладки засыпают, чтобы при пробуждении
    /// получить новый код; открытая вкладка подхватит его после перезагрузки.
    fn reload_plugins(&mut self) {
        self.plugins = plugins::scan(&settings::current().disabled_plugins);
        self.plugin_script = plugins::init_script(&self.plugins);
        let active = self.tabs.active_id();
        for tab in self.tabs.tabs_mut() {
            if tab.id != active && !tab.is_asleep() && !tab.playing {
                tab.sleep();
            }
        }
        self.push_state();
        self.push_settings();
    }

    // ---------- ссылки из других программ ----------

    fn open_urls(&mut self, urls: Vec<String>) {
        for url in urls {
            if url.starts_with("https://") || url.starts_with("http://") || url.starts_with("file://") {
                self.open_tab(Some(url));
            }
        }
    }

    /// Применить новые настройки ко всему окну.
    fn apply_settings(&mut self, next: Settings) {
        // Включили или выключили плагин — перечитываем.
        let plugins_changed = self.plugins.iter().any(|p| p.info.enabled == next.disabled_plugins.contains(&p.info.id));
        apply_window_theme(&self.window, &next);
        let height = next.chrome_height();
        if height != layout::chrome_height() {
            layout::set_chrome_height(height);
            self.shell_height = height;
            let _ = self.shell.set_bounds(layout::shell_bounds(&self.window, height));
            self.layout_pages();
        }
        // Встроенные страницы перечитывают theme.css, сайты — включают или выключают тёмный режим.
        const RELOAD_THEME: &str = "document.querySelectorAll('link[href^=\"theme.css\"]').forEach(function (l) { l.href = 'theme.css?' + Date.now(); });";
        let _ = self.shell.evaluate_script(RELOAD_THEME);
        self.ai.eval_ui(RELOAD_THEME);
        let dark = format!("window.__druidSetDark && window.__druidSetDark({});", next.dark_sites);
        for tab in self.tabs.tabs() {
            if let Some(view) = &tab.webview {
                let script = if assets::is_internal(&tab.url) { RELOAD_THEME } else { dark.as_str() };
                let _ = view.evaluate_script(script);
            }
        }
        self.push_state();
        self.push_settings();
        self.push_newtab();
        if plugins_changed {
            self.reload_plugins();
        }
    }

    /// ИИ-панель открылась, закрылась или сменила режим.
    fn ai_changed(&mut self) {
        self.layout_pages();
        self.push_state();
    }

    // ---------- сессия ----------

    fn restore_session(&mut self) {
        // «При запуске: новая вкладка» — прошлые вкладки не открываем (кроме перезапуска после обновления).
        let restore = settings::current().startup == "restore" || std::env::args().any(|a| a == RESTORE_FLAG);
        match Session::load().filter(|_| restore) {
            Some(session) => {
                for saved in session.tabs {
                    let url = if saved.url.is_empty() { assets::newtab_url() } else { saved.url };
                    self.tabs.insert(None, url, saved.title);
                }
                self.tabs.select_index(session.active);
            }
            None => {
                self.tabs.insert(None, assets::newtab_url(), String::new());
            }
        }
        // Страница создаётся только у активной вкладки, остальные спят до первого клика.
        self.tabs_changed();
    }

    fn save_session(&self) {
        Session::capture(&self.tabs).save();
    }

    /// Периодическая проверка: усыпить вкладки, которые долго в фоне.
    fn sleep_check(&mut self) {
        let was_low = self.sleep.memory_low();
        let slept = self.sleep.check(&mut self.tabs, Instant::now());
        for id in &slept {
            let title = self.tabs.get(*id).map(|t| t.title.as_str()).unwrap_or("");
            eprintln!("druid: вкладка «{title}» уснула");
        }
        if !slept.is_empty() || was_low != self.sleep.memory_low() {
            self.push_state();
        }
        self.history.save_if_dirty();
                self.favicons.save_if_dirty();
        if settings::current().auto_update && Instant::now() >= self.next_update_check {
            self.check_update();
        }
        if self.next_default_check.is_some_and(|at| Instant::now() >= at) {
            self.next_default_check = None;
            self.default_browser = default_browser::status();
            self.push_settings();
            self.push_newtab();
        }
        self.next_sleep_check = Instant::now() + self.sleep.check_every;
    }

    fn quit(&mut self) -> ! {
        crate::xray::stop();
        self.save_session();
        self.history.save_if_dirty();
                self.favicons.save_if_dirty();
        std::process::exit(0);
    }
}

/// Светлая или тёмная рамка окна по теме. Сайты с собственной тёмной темой
/// (prefers-color-scheme) тоже следуют за ней.
fn apply_window_theme(window: &Window, settings: &Settings) {
    let theme = if settings.is_dark_theme() { tao::window::Theme::Dark } else { tao::window::Theme::Light };
    window.set_theme(Some(theme));
}

/// Скрипт, который встраивается в каждую страницу: настройки, служебный скрипт и плагины.
fn page_init_script(plugin_script: &str) -> String {
    let s = settings::current();
    // Global Privacy Control: сайт видит, что пользователь против продажи и передачи данных.
    let gpc = if s.gpc {
        "try { Object.defineProperty(Navigator.prototype, 'globalPrivacyControl', { get: () => true, configurable: true }); } catch (_) {}\n"
    } else {
        ""
    };
    format!("window.__DRUID_DARK_SITES = {};\n{gpc}{PAGE_SCRIPT}\n{plugin_script}", s.dark_sites)
}

/// Адрес для плитки: «youtube.com» → «https://youtube.com». Поисковые запросы не принимаем.
fn tile_url(input: &str) -> Option<String> {
    let input = input.trim();
    if input.is_empty() || (!input.contains("://") && !search::is_url_like(input)) {
        return None;
    }
    let url = search::resolve(input);
    (url.starts_with("https://") || url.starts_with("http://")).then_some(url)
}

/// Ссылки и файлы из аргументов запуска.
fn command_line_urls() -> Vec<String> {
    std::env::args()
        .skip(1)
        .filter(|a| !a.starts_with("--"))
        .filter_map(|a| {
            if a.starts_with("https://") || a.starts_with("http://") || a.starts_with("file://") {
                return Some(a);
            }
            let path = std::fs::canonicalize(&a).ok().filter(|p| p.is_file())?;
            // На Windows canonicalize даёт путь вида \\?\C:\… — убираем префикс.
            let path = path.to_string_lossy().trim_start_matches(r"\\?\").replace('\\', "/");
            Some(if path.starts_with('/') { format!("file://{path}") } else { format!("file:///{path}") })
        })
        .collect()
}

/// Схема и хост адреса — чтобы понять, что вкладка ушла на другой сайт.
fn site_of(url: &str) -> &str {
    let rest = url.find("://").map(|i| i + 3).unwrap_or(0);
    let end = url[rest..].find('/').map(|i| rest + i).unwrap_or(url.len());
    &url[..end]
}

/// Встроенные страницы в адресной строке не показываем.
pub fn display_url(url: &str) -> String {
    if assets::is_internal(url) { String::new() } else { url.to_string() }
}

/// Обработчик IPC для наших собственных страниц (панель, ИИ-панель):
/// команды принимаются только со встроенных адресов `druid://`.
pub fn internal_ipc_handler(proxy: EventLoopProxy<UserEvent>) -> impl Fn(Request<String>) + 'static {
    move |req: Request<String>| {
        if !assets::is_internal(&req.uri().to_string()) {
            return;
        }
        match serde_json::from_str::<Command>(req.body()) {
            Ok(cmd) => {
                let _ = proxy.send_event(UserEvent::Command(cmd));
            }
            Err(e) => eprintln!("druid: непонятное сообщение от интерфейса: {e}"),
        }
    }
}

fn build_shell(window: &Window, proxy: EventLoopProxy<UserEvent>) -> wry::Result<WebView> {
    vpn::with_relay(WebViewBuilder::new())
        .with_bounds(layout::shell_bounds(window, layout::chrome_height()))
        // Прозрачный фон: когда панель вытянута под список подсказок, сбоку видна страница.
        .with_transparent(true)
        .with_custom_protocol(assets::SCHEME.into(), |_id, req| assets::handle(req))
        .with_url(assets::url("shell.html"))
        .with_ipc_handler(internal_ipc_handler(proxy))
        .with_devtools(cfg!(debug_assertions))
        .build_as_child(window)
}

pub fn run() -> wry::Result<()> {
    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let window = WindowBuilder::new()
        .with_title("Druid")
        .with_inner_size(tao::dpi::LogicalSize::new(1200.0, 800.0))
        .with_min_inner_size(tao::dpi::LogicalSize::new(480.0, 320.0))
        .build(&event_loop)
        .expect("не удалось создать окно");

    let initial = settings::current();
    layout::set_chrome_height(initial.chrome_height());
    apply_window_theme(&window, &initial);
    let shell = build_shell(&window, proxy.clone())?;
    plugins::install_example();
    let plugin_list = plugins::scan(&initial.disabled_plugins);

    let mut app = App {
        window,
        shell,
        shell_height: layout::chrome_height(),
        tabs: TabManager::new(),
        sleep: SleepPolicy::new(),
        next_sleep_check: Instant::now(),
        ai: AiPanel::new(),
        bookmarks: Bookmarks::load(),
        history: History::load(),
        update: if update::configured() { update::Status::Idle } else { update::Status::Disabled },
        update_found: None,
        next_update_check: Instant::now() + UPDATE_FIRST,
        plugin_script: plugins::init_script(&plugin_list),
        plugins: plugin_list,
        weather: weather::Cache::default(),
        tiles: tiles::Tiles::load(),
        vpn: vpn::Config::load(),
        vpn_status: vpn::Status::Off,
        vpn_check: 0,
        vpn_applied: None,
        favicons: tiles::Favicons::load(),
        default_browser: default_browser::status(),
        next_default_check: None,
        #[cfg(target_os = "macos")]
        _menu: crate::menu::install(proxy.clone()),
        proxy,
    };
    app.restore_session();
    // VPN был включён при выходе: маршрут уже задан в main, здесь — проверка и значок.
    if app.vpn.route().is_some() {
        app.vpn_route_changed();
    }
    // Ссылки из командной строки: `druid https://example.com` или файл страницы.
    app.open_urls(command_line_urls());

    event_loop.run(move |event, _, control_flow| {
        match event {
            Event::NewEvents(StartCause::ResumeTimeReached { .. }) => app.sleep_check(),
            // macOS: ссылку открыли в Druid из другой программы (Druid — браузер по умолчанию).
            #[cfg(target_os = "macos")]
            Event::Opened { urls } => app.open_urls(urls.into_iter().map(|u| u.to_string()).collect()),
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => app.quit(),
            Event::LoopDestroyed => crate::xray::stop(),
            Event::WindowEvent { event: WindowEvent::Resized(_), .. }
            | Event::WindowEvent { event: WindowEvent::ScaleFactorChanged { .. }, .. } => app.resize(),
            Event::UserEvent(event) => match event {
                UserEvent::Command(cmd) => app.handle_command(cmd),
                UserEvent::Page { tab, cmd, url } => app.page_command(tab, cmd, url),
                UserEvent::PageLoad { tab, started, url } => app.page_load(tab, started, url),
                UserEvent::Title { tab, title } => app.title_changed(tab, title),
                UserEvent::OpenTab { url } => app.open_tab(Some(url)),
                UserEvent::Suggestions { seq, items } => app.show_suggestions(seq, items),
                UserEvent::AiStream { id, event } => app.ai.on_stream(id, event),
                UserEvent::AiSiteLoaded => app.ai.site_loaded(),
                UserEvent::ImportRead(data) => app.finish_import(data),
                UserEvent::Update(event) => app.on_update(event),
                UserEvent::Weather(region, result) => app.on_weather(region, result),
                UserEvent::VpnChecked(n, status) => app.on_vpn_checked(n, status),
                UserEvent::VpnFetched { existing, url, result } => app.on_vpn_fetched(existing, url, result),
                UserEvent::Cities(query, result) => app.on_cities(query, result),
            },
            _ => {}
        }
        *control_flow = ControlFlow::WaitUntil(app.next_sleep_check);
    });
}
