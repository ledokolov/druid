//! Геометрия окна: где лежит панель интерфейса и где — страница.
//!
//! Панель (shell) — прозрачный WebView поверх страниц. Обычно он высотой с панель,
//! а когда открыт выпадающий список подсказок — вытягивается вниз поверх страницы.

use tao::window::Window;
use wry::{
    Rect, WebView,
    dpi::{LogicalPosition, LogicalSize},
};

use std::sync::atomic::{AtomicU32, Ordering};

/// Высота панели в логических пикселях. Зависит от раскладки: 82 в две строки, 46 в одну.
static CHROME_HEIGHT: AtomicU32 = AtomicU32::new(82);

pub fn chrome_height() -> u32 {
    CHROME_HEIGHT.load(Ordering::Relaxed)
}

pub fn set_chrome_height(height: u32) {
    CHROME_HEIGHT.store(height, Ordering::Relaxed);
}

fn logical_size(window: &Window) -> LogicalSize<u32> {
    window.inner_size().to_logical::<u32>(window.scale_factor())
}

/// Область панели: вся ширина, сверху, высотой `height` (не меньше панели и не больше окна).
pub fn shell_bounds(window: &Window, height: u32) -> Rect {
    let size = logical_size(window);
    let top = chrome_height();
    let height = height.clamp(top, size.height.max(top));
    Rect {
        position: LogicalPosition::new(0, 0).into(),
        size: LogicalSize::new(size.width, height).into(),
    }
}

/// Область страницы — всё, что ниже панели, кроме `right` пикселей справа (ИИ-панель).
pub fn content_bounds(window: &Window, right: u32) -> Rect {
    let size = logical_size(window);
    let top = chrome_height();
    Rect {
        position: LogicalPosition::new(0, top).into(),
        size: LogicalSize::new(size.width.saturating_sub(right), size.height.saturating_sub(top)).into(),
    }
}

/// Ширина ИИ-панели по умолчанию.
pub const AI_PANEL_WIDTH: u32 = 420;
/// Высота шапки ИИ-панели (над сайтом чата в режиме «сайт»).
pub const AI_HEADER_HEIGHT: u32 = 44;

/// Ширина ИИ-панели с учётом окна: странице оставляем хотя бы 360px.
pub fn ai_width(window: &Window, wanted: u32) -> u32 {
    let size = logical_size(window);
    wanted.min(size.width.saturating_sub(360)).max(280.min(size.width))
}

/// Интерфейс ИИ-панели: справа, под панелью. `full` — на всю высоту, иначе только шапка.
pub fn ai_ui_bounds(window: &Window, width: u32, full: bool) -> Rect {
    let size = logical_size(window);
    let top = chrome_height();
    let height = if full { size.height.saturating_sub(top) } else { AI_HEADER_HEIGHT };
    Rect {
        position: LogicalPosition::new(size.width.saturating_sub(width), top).into(),
        size: LogicalSize::new(width, height).into(),
    }
}

/// Сайт чата в ИИ-панели — под шапкой.
pub fn ai_site_bounds(window: &Window, width: u32) -> Rect {
    let size = logical_size(window);
    let top = chrome_height() + AI_HEADER_HEIGHT;
    Rect {
        position: LogicalPosition::new(size.width.saturating_sub(width), top).into(),
        size: LogicalSize::new(width, size.height.saturating_sub(top)).into(),
    }
}

/// Поднять панель над страницами. Новый WebView ложится поверх остальных,
/// поэтому после создания страницы вкладки панель нужно вернуть наверх.
pub fn raise(view: &WebView, window: &Window) {
    #[cfg(target_os = "macos")]
    {
        use tao::platform::macos::WindowExtMacOS;
        use wry::WebViewExtMacOS;
        let _ = view.reparent(window.ns_window() as *mut _);
    }
    #[cfg(windows)]
    {
        use tao::platform::windows::WindowExtWindows;
        use wry::WebViewExtWindows;
        let _ = view.reparent(window.hwnd() as isize);
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        // Linux: порядок слоёв настраивается на шаге сборки под Linux.
        let _ = (view, window);
    }
}
