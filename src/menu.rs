//! Меню приложения на macOS. Без меню «Правка» в WKWebView не работают ⌘C/⌘V,
//! а пункты с сочетаниями клавиш дают горячие клавиши, которые срабатывают
//! независимо от того, где фокус. На Windows/Linux клавиши ловит `ui/inject/keys.js`.

use std::sync::Mutex;

use muda::{
    AboutMetadata, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu,
    accelerator::{Accelerator, Code, Modifiers},
};
use tao::event_loop::EventLoopProxy;

use crate::{app::UserEvent, ipc::Command};

const CMD: Modifiers = Modifiers::META;
const CMD_SHIFT: Modifiers = Modifiers::META.union(Modifiers::SHIFT);

fn item(id: &str, text: &str, mods: Modifiers, key: Code) -> MenuItem {
    MenuItem::with_id(id, text, true, Some(Accelerator::new(mods, key)))
}

fn command_for(id: &str) -> Option<Command> {
    Some(match id {
        "new_tab" => Command::NewTab,
        "close_tab" => Command::CloseTab { id: None },
        "reopen_tab" => Command::ReopenTab,
        "focus_address" => Command::FocusAddress,
        "toggle_ai" => Command::ToggleAi,
        "settings" => Command::OpenSettings { section: None },
        "bookmark" => Command::ToggleBookmark,
        "bookmarks_bar" => Command::ToggleBookmarksBar,
        "library" => Command::OpenLibrary,
        "reload" => Command::Reload,
        "back" => Command::Back,
        "forward" => Command::Forward,
        "next_tab" => Command::NextTab,
        "prev_tab" => Command::PrevTab,
        "quit" => Command::Quit,
        other => {
            let n: usize = other.strip_prefix("tab_")?.parse().ok()?;
            Command::SelectIndex { index: n - 1 }
        }
    })
}

/// Создаёт меню и направляет нажатия в цикл событий. Меню нужно держать живым.
pub fn install(proxy: EventLoopProxy<UserEvent>) -> Menu {
    let menu = Menu::new();

    let app = Submenu::with_items(
        "Druid",
        true,
        &[
            &PredefinedMenuItem::about(
                Some("О Druid"),
                Some(AboutMetadata {
                    name: Some("Druid".into()),
                    version: Some(env!("CARGO_PKG_VERSION").into()),
                    ..Default::default()
                }),
            ),
            &PredefinedMenuItem::separator(),
            &item("settings", "Настройки…", CMD, Code::Comma),
            &PredefinedMenuItem::separator(),
            &PredefinedMenuItem::hide(Some("Скрыть Druid")),
            &PredefinedMenuItem::hide_others(Some("Скрыть остальные")),
            &PredefinedMenuItem::show_all(Some("Показать все")),
            &PredefinedMenuItem::separator(),
            &item("quit", "Завершить Druid", CMD, Code::KeyQ),
        ],
    )
    .unwrap();

    let file = Submenu::with_items(
        "Файл",
        true,
        &[
            &item("new_tab", "Новая вкладка", CMD, Code::KeyT),
            &item("reopen_tab", "Открыть закрытую вкладку", CMD_SHIFT, Code::KeyT),
            &PredefinedMenuItem::separator(),
            &item("focus_address", "Открыть адрес…", CMD, Code::KeyL),
            &PredefinedMenuItem::separator(),
            &item("close_tab", "Закрыть вкладку", CMD, Code::KeyW),
        ],
    )
    .unwrap();

    let edit = Submenu::with_items(
        "Правка",
        true,
        &[
            &PredefinedMenuItem::undo(Some("Отменить")),
            &PredefinedMenuItem::redo(Some("Повторить")),
            &PredefinedMenuItem::separator(),
            &PredefinedMenuItem::cut(Some("Вырезать")),
            &PredefinedMenuItem::copy(Some("Копировать")),
            &PredefinedMenuItem::paste(Some("Вставить")),
            &PredefinedMenuItem::select_all(Some("Выбрать всё")),
        ],
    )
    .unwrap();

    let view = Submenu::with_items(
        "Вид",
        true,
        &[
            &item("reload", "Обновить страницу", CMD, Code::KeyR),
            &PredefinedMenuItem::separator(),
            &item("back", "Назад", CMD, Code::BracketLeft),
            &item("forward", "Вперёд", CMD, Code::BracketRight),
            &PredefinedMenuItem::separator(),
            &item("toggle_ai", "ИИ-панель", CMD_SHIFT, Code::KeyA),
            &item("bookmarks_bar", "Панель закладок", CMD_SHIFT, Code::KeyB),
            &PredefinedMenuItem::separator(),
            &PredefinedMenuItem::fullscreen(Some("Во весь экран")),
        ],
    )
    .unwrap();

    let digits = [
        Code::Digit1, Code::Digit2, Code::Digit3, Code::Digit4, Code::Digit5,
        Code::Digit6, Code::Digit7, Code::Digit8, Code::Digit9,
    ];
    let tab_items: Vec<MenuItem> = digits
        .iter()
        .enumerate()
        .map(|(i, code)| {
            let title = if i == 8 { "Последняя вкладка".to_string() } else { format!("Вкладка {}", i + 1) };
            item(&format!("tab_{}", i + 1), &title, CMD, *code)
        })
        .collect();

    let bookmarks = Submenu::with_items(
        "Закладки",
        true,
        &[
            &item("bookmark", "Добавить в закладки", CMD, Code::KeyD),
            &item("library", "Закладки и история", CMD, Code::KeyY),
        ],
    )
    .unwrap();

    let window = Submenu::with_items(
        "Окно",
        true,
        &[
            &PredefinedMenuItem::minimize(Some("Свернуть")),
            &PredefinedMenuItem::separator(),
            &item("next_tab", "Следующая вкладка", CMD_SHIFT, Code::BracketRight),
            &item("prev_tab", "Предыдущая вкладка", CMD_SHIFT, Code::BracketLeft),
            &PredefinedMenuItem::separator(),
        ],
    )
    .unwrap();
    for tab_item in &tab_items {
        window.append(tab_item).unwrap();
    }

    menu.append_items(&[&app, &file, &edit, &view, &bookmarks, &window]).unwrap();
    menu.init_for_nsapp();
    window.set_as_windows_menu_for_nsapp();

    let proxy = Mutex::new(proxy);
    MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |event: MenuEvent| {
        if let Some(cmd) = command_for(event.id.as_ref()) {
            if let Ok(proxy) = proxy.lock() {
                let _ = proxy.send_event(UserEvent::Command(cmd));
            }
        }
    })));

    menu
}
