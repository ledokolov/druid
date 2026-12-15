// Druid — лёгкий браузер на Rust поверх системного движка
// (WebView2 на Windows, WKWebView на macOS, WebKitGTK на Linux).

// На Windows в релизе не открывать консольное окно.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod ai;
mod ai_panel;
mod app;
mod assets;
mod bookmarks;
mod default_browser;
mod history;
mod import;
mod ipc;
#[cfg(target_os = "macos")]
mod menu;
mod net;
mod newtab;
mod plugins;
mod search;
mod session;
mod settings;
mod storage;
mod tabs;
mod themes;
mod tiles;
mod vpn;
mod update;
mod weather;
mod window;

fn main() -> wry::Result<()> {
    // `druid --update`: обновиться без окна (для проверки и для тех, кому так удобнее).
    if std::env::args().nth(1).as_deref() == Some("--update") {
        std::process::exit(update::run_cli());
    }
    update::cleanup();
    // Ретранслятор VPN — до первого сетевого запроса и до создания окон.
    vpn::start();
    // VPN был включён при выходе — страницы сразу идут через него, а не напрямую.
    vpn::set_route(vpn::Config::load().route());

    #[cfg(target_os = "linux")]
    gtk::init().expect("не удалось инициализировать GTK");

    app::run()
}
