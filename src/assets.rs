//! Встроенные в бинарник страницы интерфейса, которые отдаются по схеме `druid://`.

use std::borrow::Cow;

use wry::http::{Request, Response, header::CONTENT_TYPE};

pub const SCHEME: &str = "druid";

/// Адрес встроенной страницы с учётом платформы:
/// на macOS/Linux — `druid://localhost/<path>`, на Windows — `http://druid.localhost/<path>`.
pub fn url(path: &str) -> String {
    if cfg!(windows) {
        format!("http://{SCHEME}.localhost/{path}")
    } else {
        format!("{SCHEME}://localhost/{path}")
    }
}

/// Является ли адрес нашей встроенной страницей: ровно `druid://localhost/…`
/// или `http://druid.localhost/…`. Хост сравнивается целиком — иначе
/// `http://druid.localhost.evil.com/` или `http://druid.localhost:8080/` выдали бы себя за нас.
pub fn is_internal(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    let rest = if let Some(r) = lower.strip_prefix(&format!("{SCHEME}://")) {
        r
    } else if let Some(r) = lower.strip_prefix("http://") {
        r
    } else {
        return false;
    };
    let host = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
    if lower.starts_with("http://") { host == format!("{SCHEME}.localhost") } else { host == "localhost" }
}

pub fn library_url() -> String {
    url("library.html")
}

pub fn settings_url() -> String {
    url("settings.html")
}

pub fn newtab_url() -> String {
    url("newtab.html")
}

fn lookup(path: &str) -> Option<(&'static [u8], &'static str)> {
    let file: (&'static [u8], &'static str) = match path {
        "shell.html" => (include_bytes!("../ui/shell.html"), "text/html; charset=utf-8"),
        "shell.css" => (include_bytes!("../ui/shell.css"), "text/css; charset=utf-8"),
        "shell.js" => (include_bytes!("../ui/shell.js"), "text/javascript; charset=utf-8"),
        "omnibox.js" => (include_bytes!("../ui/omnibox.js"), "text/javascript; charset=utf-8"),
        "ai.html" => (include_bytes!("../ui/ai.html"), "text/html; charset=utf-8"),
        "ai.css" => (include_bytes!("../ui/ai.css"), "text/css; charset=utf-8"),
        "ai.js" => (include_bytes!("../ui/ai.js"), "text/javascript; charset=utf-8"),
        "base.css" => (include_bytes!("../ui/base.css"), "text/css; charset=utf-8"),
        "backgrounds.css" => (include_bytes!("../ui/backgrounds.css"), "text/css; charset=utf-8"),
        "bookmarks.js" => (include_bytes!("../ui/bookmarks.js"), "text/javascript; charset=utf-8"),
        "vpn.js" => (include_bytes!("../ui/vpn.js"), "text/javascript; charset=utf-8"),
        "library.html" => (include_bytes!("../ui/library.html"), "text/html; charset=utf-8"),
        "library.js" => (include_bytes!("../ui/library.js"), "text/javascript; charset=utf-8"),
        "settings.html" => (include_bytes!("../ui/settings.html"), "text/html; charset=utf-8"),
        "settings.js" => (include_bytes!("../ui/settings.js"), "text/javascript; charset=utf-8"),
        "keys.js" => (include_bytes!("../ui/inject/keys.js"), "text/javascript; charset=utf-8"),
        "newtab.html" => (include_bytes!("../ui/newtab.html"), "text/html; charset=utf-8"),
        _ => return None,
    };
    Some(file)
}

/// Обработчик схемы `druid://` для WebView.
pub fn handle(request: Request<Vec<u8>>) -> Response<Cow<'static, [u8]>> {
    let path = request.uri().path().trim_start_matches('/');
    let path = if path.is_empty() { "newtab.html" } else { path };
    // Своя картинка фона новой вкладки — лежит в папке данных.
    if path == "background-image" {
        return match crate::newtab::background_file() {
            Some((bytes, mime)) => Response::builder()
                .header(CONTENT_TYPE, mime)
                .header("Cache-Control", "no-store")
                .body(Cow::Owned(bytes))
                .unwrap(),
            None => Response::builder().status(404).body(Cow::Borrowed(&b""[..])).unwrap(),
        };
    }
    // Цвета текущей темы — собираются на лету, кешировать нельзя.
    if path == "theme.css" {
        return Response::builder()
            .header(CONTENT_TYPE, "text/css; charset=utf-8")
            .header("Cache-Control", "no-store")
            .body(Cow::Owned(crate::settings::current().theme_css().into_bytes()))
            .unwrap();
    }
    match lookup(path) {
        Some((body, mime)) => Response::builder()
            .header(CONTENT_TYPE, mime)
            .body(Cow::Borrowed(body))
            .unwrap(),
        None => Response::builder()
            .status(404)
            .header(CONTENT_TYPE, "text/plain; charset=utf-8")
            .body(Cow::Borrowed("not found".as_bytes()))
            .unwrap(),
    }
}

#[cfg(test)]
mod tests {
    use super::is_internal;

    #[test]
    fn internal_only_exact_host() {
        assert!(is_internal("druid://localhost/settings.html"));
        assert!(is_internal("druid://localhost"));
        assert!(is_internal("http://druid.localhost/newtab.html"));
        assert!(is_internal("HTTP://Druid.Localhost/x?y#z"));
        assert!(!is_internal("http://druid.localhost.evil.com/"));
        assert!(!is_internal("http://druid.localhost:8080/"));
        assert!(!is_internal("http://druid.localhost@evil.com/"));
        assert!(!is_internal("https://druid.localhost/"));
        assert!(!is_internal("druid://evil.com/"));
        assert!(!is_internal("druid://localhost.evil.com/"));
        assert!(!is_internal("https://example.com/?druid://localhost"));
    }
}
