//! Команды и состояние, которыми обмениваются интерфейс, страницы, меню и ядро.

use serde::{Deserialize, Serialize};

use crate::tabs::{TabId, TabView};

/// Команда браузеру. Приходит из панели (`window.ipc.postMessage`), из горячих клавиш
/// на странице или из меню приложения.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Command {
    /// Пользователь ввёл адрес или запрос в адресную строку.
    Navigate { input: String },
    Back,
    Forward,
    Reload,
    Stop,
    Home,
    NewTab,
    /// Закрыть вкладку `id` или активную.
    CloseTab { id: Option<TabId> },
    ReopenTab,
    SelectTab { id: TabId },
    /// Вкладка по номеру (0…7), 8 и больше — последняя.
    SelectIndex { index: usize },
    NextTab,
    PrevTab,
    FocusAddress,
    Quit,
    /// Страница сменила адрес без перезагрузки (history.pushState и т. п.).
    UrlChanged,
    /// Панель загрузилась и ждёт состояние.
    ShellReady,
    /// На странице начал или перестал играть звук/видео.
    Media { playing: bool },
    /// Страница нашла свою иконку.
    Favicon { url: String },
    /// Усыпить все фоновые вкладки прямо сейчас.
    SleepInactive,
    /// Запросить подсказки для текста в адресной строке. `seq` — номер запроса,
    /// чтобы панель могла отбросить устаревшие ответы.
    Suggest { query: String, seq: u64 },
    /// Панель просит новую высоту (открыт или закрыт список подсказок).
    ShellHeight { height: u32 },
    /// Спросить ИИ: поиск в текущей вкладке и ответ в ИИ-панели.
    AskAi { query: String },
    /// Открыть или закрыть ИИ-панель.
    ToggleAi,
    // ----- от ИИ-панели -----
    AiReady,
    /// Отправить переписку модели; `id` — номер ответа.
    AiSend { id: u64, messages: Vec<crate::ai::Message> },
    AiStop,
    AiSaveSettings { settings: crate::ai::AiSettingsUpdate },
    /// Открыты или закрыты настройки (им нужна вся высота панели).
    AiSettingsOpen { open: bool },
    /// Открыть ссылку в новой вкладке (ссылки из ответа ИИ, подсказки в настройках).
    OpenUrl { url: String },
    // ----- настройки -----
    /// Открыть настройки, при желании сразу на разделе (`newtab`, `tabs`, …).
    OpenSettings {
        #[serde(default)]
        section: Option<String>,
    },
    /// Страница настроек загрузилась и ждёт текущие значения.
    SettingsReady,
    SaveSettings { settings: crate::settings::Settings },
    // ----- закладки и история -----
    /// Звёздочка: добавить текущую страницу в закладки или убрать.
    ToggleBookmark,
    /// Показать или скрыть панель закладок.
    ToggleBookmarksBar,
    /// Открыть страницу «Закладки и история».
    OpenLibrary,
    /// Открыть закладку: в текущей вкладке или в новой.
    OpenBookmark { url: String, new_tab: bool },
    LibraryReady,
    RemoveBookmark { id: crate::bookmarks::NodeId },
    RenameBookmark { id: crate::bookmarks::NodeId, title: String },
    /// Поиск по всей истории со страницы «Закладки и история».
    SearchHistory { query: String },
    RemoveHistory { url: String },
    ClearHistory,
    // ----- импорт -----
    /// Найти браузеры, из которых можно импортировать.
    ImportScan,
    /// Импортировать из профиля `path` (путь из списка ImportScan).
    ImportRun { path: String, bookmarks: bool, history: bool },
    // ----- новая вкладка -----
    NewtabReady,
    /// Плитки новой вкладки: добавить, изменить, убрать, переставить, сбросить.
    TileAdd { title: String, url: String },
    TileEdit { old_url: String, title: String, url: String },
    TileRemove { url: String },
    TilesReorder { urls: Vec<String> },
    TilesReset,
    // ----- VPN -----
    /// Включить или выключить; без `enabled` — переключить.
    VpnToggle { #[serde(default)] enabled: Option<bool> },
    VpnSelect { id: u64 },
    VpnAdd { server: crate::vpn::NewServer },
    VpnRemove { id: u64 },
    VpnRefresh { id: u64 },
    VpnRemoveSubscription { id: u64 },
    VpnCheck,
    /// Найти город для погоды.
    RegionSearch { query: String },
    /// Своя картинка фона новой вкладки: `data:image/…;base64,…`.
    SetBackgroundImage { data_url: String },
    /// «Не сейчас» на предложении сделать Druid браузером по умолчанию.
    DismissDefaultPrompt,
    SetDefaultBrowser,
    // ----- плагины -----
    PluginsReload,
    OpenPluginsFolder,
    // ----- обновления -----
    CheckUpdate,
    /// Скачать, проверить, установить и перезапуститься.
    InstallUpdate,
}

impl Command {
    /// Что разрешено присылать обычной веб-странице: только горячие клавиши
    /// и уведомление о смене адреса. Переходы и управление чужими вкладками — нет.
    pub fn allowed_from_page(&self) -> bool {
        matches!(
            self,
            Command::Back
                | Command::Forward
                | Command::Reload
                | Command::NewTab
                | Command::CloseTab { id: None }
                | Command::ReopenTab
                | Command::SelectIndex { .. }
                | Command::NextTab
                | Command::PrevTab
                | Command::FocusAddress
                | Command::ToggleAi
                | Command::OpenSettings { .. }
                | Command::ToggleBookmark
                | Command::ToggleBookmarksBar
                | Command::OpenLibrary
                | Command::UrlChanged
                | Command::Media { .. }
                | Command::Favicon { .. }
        )
    }
}

/// Состояние окна для панели интерфейса.
#[derive(Serialize)]
pub struct ShellState {
    pub tabs: Vec<TabView>,
    pub active: TabId,
    pub url: String,
    pub loading: bool,
    /// В системе мало памяти — вкладки засыпают через минуту.
    pub memory_low: bool,
    pub ai_open: bool,
    /// Раскладка панели и её высота.
    pub layout: String,
    pub chrome_height: u32,
    /// Текущая страница в закладках (звёздочка).
    pub bookmarked: bool,
    pub bookmarks_bar: bool,
    pub update: crate::update::Status,
    pub sleep_minutes: u32,
    /// Название поисковика — для подписи в адресной строке.
    pub search_name: &'static str,
    pub vpn: crate::vpn::View,
}

pub fn state_script(state: &ShellState) -> String {
    let json = serde_json::to_string(state).unwrap_or_else(|_| "{}".into());
    format!("window.druid && window.druid.onState({json});")
}
