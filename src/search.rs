//! Превращение ввода из адресной строки в адрес страницы и поисковые системы.

use serde::Serialize;

/// Поисковая система: адрес поиска и подсказок (формат OpenSearch: `["q", ["…", …]]`).
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Engine {
    pub id: &'static str,
    pub name: &'static str,
    #[serde(skip)]
    search: &'static str,
    #[serde(skip)]
    suggest: &'static str,
}

pub const ENGINES: [Engine; 6] = [
    Engine { id: "duckduckgo", name: "DuckDuckGo", search: "https://duckduckgo.com/?q=", suggest: "https://duckduckgo.com/ac/?type=list&q=" },
    Engine { id: "google", name: "Google", search: "https://www.google.com/search?q=", suggest: "https://suggestqueries.google.com/complete/search?client=firefox&q=" },
    Engine { id: "yandex", name: "Яндекс", search: "https://yandex.ru/search/?text=", suggest: "https://suggest.yandex.ru/suggest-ff.cgi?part=" },
    Engine { id: "bing", name: "Bing", search: "https://www.bing.com/search?q=", suggest: "https://api.bing.com/osjson.aspx?query=" },
    Engine { id: "brave", name: "Brave Search", search: "https://search.brave.com/search?q=", suggest: "https://search.brave.com/api/suggest?q=" },
    Engine { id: "startpage", name: "Startpage", search: "https://www.startpage.com/do/search?q=", suggest: "https://duckduckgo.com/ac/?type=list&q=" },
];

pub fn engine(id: &str) -> &'static Engine {
    ENGINES.iter().find(|e| e.id == id).unwrap_or(&ENGINES[0])
}

fn current_engine() -> &'static Engine {
    engine(&crate::settings::current().search_engine)
}

/// Адрес или поисковый запрос → URL для загрузки.
pub fn resolve(input: &str) -> String {
    resolve_with(current_engine(), input)
}

fn resolve_with(engine: &Engine, input: &str) -> String {
    let input = input.trim();
    if input.is_empty() {
        return crate::assets::newtab_url();
    }
    if has_scheme(input) {
        return input.to_string();
    }
    if looks_like_host(input) {
        let scheme = if is_local(input) { "http" } else { "https" };
        return format!("{scheme}://{input}");
    }
    search_url_with(engine, input)
}

/// Адрес страницы поиска по запросу в выбранной поисковой системе.
pub fn search_url(query: &str) -> String {
    search_url_with(current_engine(), query)
}

fn search_url_with(engine: &Engine, query: &str) -> String {
    format!("{}{}", engine.search, encode(query.trim()))
}

/// Похоже ли на адрес, а не на поисковый запрос.
pub fn is_url_like(input: &str) -> bool {
    let input = input.trim();
    has_scheme(input) || looks_like_host(input)
}

/// Подсказки поисковика для запроса. Адреса не отправляем — только поисковые запросы,
/// и только если подсказки не выключены в настройках.
pub fn suggestions(query: &str) -> Vec<String> {
    let query = query.trim();
    if query.is_empty() || is_url_like(query) || !crate::settings::current().search_suggestions {
        return Vec::new();
    }
    let url = format!("{}{}", current_engine().suggest, encode(query));
    let body = crate::net::agent()
        .get(&url)
        .call()
        .and_then(|mut r| r.body_mut().read_to_string());
    match body {
        Ok(body) => parse_suggestions(&body),
        Err(e) => {
            eprintln!("druid: подсказки недоступны: {e}");
            Vec::new()
        }
    }
}

/// Ответ имеет вид `["запрос", ["подсказка 1", "подсказка 2", ...]]`.
fn parse_suggestions(body: &str) -> Vec<String> {
    let value: serde_json::Value = serde_json::from_str(body).unwrap_or_default();
    value
        .get(1)
        .and_then(|v| v.as_array())
        .map(|items| items.iter().filter_map(|i| i.as_str().map(str::to_owned)).collect())
        .unwrap_or_default()
}

fn has_scheme(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    ["http://", "https://", "file://", "about:", "data:", "druid://"]
        .iter()
        .any(|p| lower.starts_with(p))
}

fn is_local(s: &str) -> bool {
    let host = s.split(['/', ':']).next().unwrap_or("");
    host == "localhost" || host.parse::<std::net::Ipv4Addr>().is_ok()
}

/// «example.com», «localhost:3000», «192.168.0.1/path» — адреса; «рецепт сырников» — запрос.
fn looks_like_host(s: &str) -> bool {
    if s.contains(char::is_whitespace) {
        return false;
    }
    let host = s.split('/').next().unwrap_or("");
    let host_no_port = host.split(':').next().unwrap_or("");
    if host_no_port == "localhost" || host_no_port.parse::<std::net::Ipv4Addr>().is_ok() {
        return true;
    }
    match host_no_port.rsplit_once('.') {
        Some((name, tld)) => {
            !name.is_empty()
                && tld.chars().count() >= 2
                && tld.chars().all(|c| c.is_alphabetic())
        }
        None => false,
    }
}

/// Процентное кодирование для строки запроса.
fn encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{ENGINES, engine, resolve_with};

    fn resolve(s: &str) -> String {
        resolve_with(&ENGINES[0], s)
    }

    #[test]
    fn urls() {
        assert_eq!(resolve("example.com"), "https://example.com");
        assert_eq!(resolve("https://a.b/c"), "https://a.b/c");
        assert_eq!(resolve("localhost:3000"), "http://localhost:3000");
        assert_eq!(resolve("яндекс.рф"), "https://яндекс.рф");
    }

    /// Живой запрос к DuckDuckGo: `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn suggestions_live() {
        let items = super::suggestions("рецепт сырников");
        println!("{items:?}");
        assert!(!items.is_empty());
    }

    #[test]
    fn suggestions_parse() {
        let body = r#"["рецепт",["рецепт борща","рецепт блинов"]]"#;
        assert_eq!(super::parse_suggestions(body), vec!["рецепт борща", "рецепт блинов"]);
        assert!(super::parse_suggestions("oops").is_empty());
    }

    #[test]
    fn queries() {
        assert_eq!(resolve("rust lang"), "https://duckduckgo.com/?q=rust+lang");
        assert!(resolve("рецепт сырников").starts_with("https://duckduckgo.com/?q=%D1%80"));
        assert!(resolve("hello").starts_with("https://duckduckgo.com/?q=hello"));
        assert_eq!(resolve_with(engine("yandex"), "погода"), "https://yandex.ru/search/?text=%D0%BF%D0%BE%D0%B3%D0%BE%D0%B4%D0%B0");
        assert_eq!(engine("нет такого").id, "duckduckgo");
    }
}
