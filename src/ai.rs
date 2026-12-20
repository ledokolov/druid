//! ИИ: настройки и клиент OpenAI-совместимого API с потоковым ответом.
//!
//! Два режима панели:
//! - **API** — свой интерфейс, ответ приходит потоком от DeepSeek, Qwen, OpenRouter,
//!   локальной Ollama или любого OpenAI-совместимого сервера;
//! - **сайт** — в панели открывается chat.deepseek.com или chat.qwen.ai, вход через свой аккаунт.
//!
//! В режиме «авто» используется API, если он настроен, иначе сайт.

use std::{
    io::{BufRead, BufReader},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use serde::{Deserialize, Serialize};

use crate::storage;

const FILE: &str = "ai.json";

/// Подсказка модели: коротко, по делу, на языке вопроса.
const SYSTEM_PROMPT: &str = "Ты — ИИ-помощник браузера Druid. Отвечай на языке вопроса, \
кратко и по делу, используй Markdown: заголовки, списки, жирный текст. \
Если вопрос похож на поисковый запрос — дай сразу полезный ответ, без вступлений.";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AiSettings {
    /// "auto", "api" или "site".
    pub mode: String,
    /// Готовый провайдер API: deepseek, qwen, openrouter, ollama или custom.
    pub provider: String,
    pub base_url: String,
    pub model: String,
    pub api_key: String,
    /// Сайт чата для режима «сайт»: deepseek или qwen.
    pub site: String,
}

impl Default for AiSettings {
    fn default() -> Self {
        let (base_url, model) = preset("deepseek").unwrap();
        Self {
            mode: "auto".into(),
            provider: "deepseek".into(),
            base_url: base_url.into(),
            model: model.into(),
            api_key: String::new(),
            site: "deepseek".into(),
        }
    }
}

/// Адрес API и модель по умолчанию для готовых провайдеров.
pub fn preset(provider: &str) -> Option<(&'static str, &'static str)> {
    Some(match provider {
        "deepseek" => ("https://api.deepseek.com/v1", "deepseek-chat"),
        "qwen" => ("https://dashscope-intl.aliyuncs.com/compatible-mode/v1", "qwen-plus"),
        "openrouter" => ("https://openrouter.ai/api/v1", "deepseek/deepseek-chat"),
        "ollama" => ("http://localhost:11434/v1", "llama3.2"),
        _ => return None,
    })
}

pub fn site_url(site: &str) -> &'static str {
    match site {
        "qwen" => "https://chat.qwen.ai/",
        _ => "https://chat.deepseek.com/",
    }
}

impl AiSettings {
    pub fn load() -> Self {
        storage::read_json(FILE).unwrap_or_default()
    }

    pub fn save(&self) {
        if let Err(e) = storage::write_private_json(FILE, self) {
            eprintln!("druid: не удалось сохранить настройки ИИ: {e}");
        }
    }

    /// API можно использовать: есть адрес и модель, и есть ключ (локальной Ollama ключ не нужен).
    pub fn api_ready(&self) -> bool {
        let local = is_local_url(&self.base_url);
        !self.base_url.trim().is_empty() && !self.model.trim().is_empty() && (local || !self.api_key.trim().is_empty())
    }

    /// Какой режим действует сейчас: "api" или "site".
    pub fn effective_mode(&self) -> &'static str {
        match self.mode.as_str() {
            "api" => "api",
            "site" => "site",
            _ if self.api_ready() => "api",
            _ => "site",
        }
    }

    /// Настройки для интерфейса: без самого ключа, только признак, что он задан.
    pub fn public(&self) -> serde_json::Value {
        serde_json::json!({
            "mode": self.mode,
            "effective": self.effective_mode(),
            "provider": self.provider,
            "base_url": self.base_url,
            "model": self.model,
            "has_key": !self.api_key.trim().is_empty(),
            "site": self.site,
        })
    }
}

/// То, что присылает интерфейс при сохранении. Пустой `api_key` — оставить прежний ключ.
#[derive(Debug, Clone, Deserialize)]
pub struct AiSettingsUpdate {
    pub mode: String,
    pub provider: String,
    pub base_url: String,
    pub model: String,
    #[serde(default)]
    pub api_key: String,
    #[serde(default)]
    pub clear_key: bool,
    pub site: String,
}

impl AiSettings {
    /// Применить настройки из интерфейса. Ключ привязан к серверу: сменили сервер и не дали
    /// новый ключ — старый стирается, чтобы он не ушёл на чужой адрес.
    pub fn apply(&mut self, update: AiSettingsUpdate) -> Result<(), String> {
        let base_url = update.base_url.trim().trim_end_matches('/').to_string();
        if !base_url.is_empty() && !is_safe_url(&base_url) {
            return Err("Адрес API должен начинаться с https:// — http:// можно только для localhost".into());
        }
        let same_server = origin(&base_url) == origin(&self.base_url);
        self.mode = update.mode;
        self.provider = update.provider;
        self.base_url = base_url;
        self.model = update.model.trim().to_string();
        if !update.api_key.trim().is_empty() && !update.clear_key {
            self.api_key = update.api_key.trim().to_string();
        } else if update.clear_key || !same_server {
            self.api_key.clear();
        }
        self.site = update.site;
        Ok(())
    }
}

/// Схема и хост с портом: `https://api.deepseek.com`.
fn origin(url: &str) -> String {
    let lower = url.trim().to_ascii_lowercase();
    let (scheme, rest) = lower.split_once("://").unwrap_or(("", &lower));
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    format!("{scheme}://{host}")
}

/// Адрес этого компьютера (локальная модель вроде Ollama).
pub fn is_local_url(url: &str) -> bool {
    let o = origin(url);
    let host = o.split_once("://").map(|(_, h)| h).unwrap_or("");
    let host = if host.starts_with('[') { host.split(']').next().map(|h| &h[1..]).unwrap_or("") } else { host.split(':').next().unwrap_or("") };
    matches!(host, "localhost" | "127.0.0.1" | "::1")
}

/// Ключ можно отправлять только по https или на этот же компьютер.
fn is_safe_url(url: &str) -> bool {
    let o = origin(url);
    o.starts_with("https://") && o.len() > "https://".len() || (o.starts_with("http://") && is_local_url(url))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Message {
    pub role: String,
    pub content: String,
}

/// Событие потокового ответа.
#[derive(Debug)]
pub enum Stream {
    Chunk(String),
    Done,
    Error(String),
}

/// Запрос к модели в отдельном потоке. `cancel` — флаг остановки.
/// Каждый кусок ответа передаётся в `emit`.
pub fn ask(
    settings: AiSettings,
    history: Vec<Message>,
    cancel: Arc<AtomicBool>,
    emit: impl Fn(Stream) + Send + 'static,
) {
    std::thread::spawn(move || {
        let result = stream_chat(&settings, history, &cancel, &emit);
        match result {
            Ok(()) => emit(Stream::Done),
            Err(e) if cancel.load(Ordering::Relaxed) => {
                let _ = e;
                emit(Stream::Done)
            }
            Err(e) => emit(Stream::Error(e)),
        }
    });
}

fn stream_chat(
    settings: &AiSettings,
    history: Vec<Message>,
    cancel: &AtomicBool,
    emit: &impl Fn(Stream),
) -> Result<(), String> {
    let mut messages = vec![Message { role: "system".into(), content: SYSTEM_PROMPT.into() }];
    messages.extend(history);
    let body = serde_json::json!({
        "model": settings.model,
        "messages": messages,
        "stream": true,
    })
    .to_string();

    let url = format!("{}/chat/completions", settings.base_url.trim_end_matches('/'));
    let mut request = crate::net::agent()
        .post(&url)
        .config()
        .http_status_as_error(false)
        .timeout_global(None)
        .timeout_recv_response(Some(Duration::from_secs(60)))
        .build()
        .header("Accept", "text/event-stream")
        .content_type("application/json");
    if !is_safe_url(&settings.base_url) {
        return Err("Адрес API должен начинаться с https:// — откройте настройки ИИ".into());
    }
    if !settings.api_key.trim().is_empty() {
        request = request.header("Authorization", format!("Bearer {}", settings.api_key.trim()));
    }

    let mut response = request.send(body).map_err(|e| format!("Не удалось связаться с {url}: {e}"))?;
    let status = response.status();
    if !status.is_success() {
        let text = response.body_mut().read_to_string().unwrap_or_default();
        return Err(api_error(status.as_u16(), &text));
    }

    let reader = BufReader::new(response.into_body().into_reader());
    for line in reader.lines() {
        if cancel.load(Ordering::Relaxed) {
            return Ok(());
        }
        let line = line.map_err(|e| format!("Обрыв соединения: {e}"))?;
        let Some(data) = line.strip_prefix("data:") else { continue };
        let data = data.trim();
        if data == "[DONE]" {
            break;
        }
        if let Some(text) = delta_text(data) {
            if !text.is_empty() {
                emit(Stream::Chunk(text));
            }
        }
    }
    Ok(())
}

/// Текст из одного SSE-события `{"choices":[{"delta":{"content":"..."}}]}`.
fn delta_text(data: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(data).ok()?;
    value["choices"][0]["delta"]["content"].as_str().map(str::to_owned)
}

/// Понятное сообщение об ошибке API.
fn api_error(status: u16, body: &str) -> String {
    let detail = serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|v| v["error"]["message"].as_str().or(v["message"].as_str()).map(str::to_owned))
        .unwrap_or_else(|| body.chars().take(200).collect());
    let hint = match status {
        401 | 403 => "Проверьте API-ключ в настройках ИИ.",
        402 => "На счёте провайдера закончились деньги.",
        404 => "Проверьте адрес API и название модели.",
        429 => "Слишком много запросов — подождите немного.",
        _ => "",
    };
    format!("Ошибка {status}. {hint} {detail}").trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_stream_delta() {
        let data = r#"{"choices":[{"delta":{"content":"Привет"}}]}"#;
        assert_eq!(delta_text(data).as_deref(), Some("Привет"));
        assert_eq!(delta_text(r#"{"choices":[{"delta":{}}]}"#), None);
    }

    #[test]
    fn effective_mode() {
        let mut s = AiSettings::default();
        assert_eq!(s.effective_mode(), "site");
        s.api_key = "sk-1".into();
        assert_eq!(s.effective_mode(), "api");
        s.mode = "site".into();
        assert_eq!(s.effective_mode(), "site");
        let mut local = AiSettings { mode: "auto".into(), ..Default::default() };
        local.base_url = "http://localhost:11434/v1".into();
        assert_eq!(local.effective_mode(), "api");
    }

    /// Против локальной заглушки на 127.0.0.1:8766: `cargo test ai_live -- --ignored`.
    #[test]
    #[ignore]
    fn ai_live_stream() {
        use std::sync::mpsc;
        let settings = AiSettings { base_url: "http://127.0.0.1:8766/v1".into(), model: "m".into(), ..Default::default() };
        for (key, expect_ok) in [("", true), ("bad", false)] {
            let mut s = settings.clone();
            s.api_key = key.into();
            let (tx, rx) = mpsc::channel();
            let msg = Message { role: "user".into(), content: "сырники".into() };
            ask(s, vec![msg], Arc::new(AtomicBool::new(false)), move |e| { let _ = tx.send(e); });
            let mut text = String::new();
            let mut ok = false;
            for e in rx.iter() {
                match e {
                    Stream::Chunk(t) => text.push_str(&t),
                    Stream::Done => { ok = true; break; }
                    Stream::Error(m) => { println!("ошибка: {m}"); break; }
                }
            }
            println!("ответ: {text:?}");
            assert_eq!(ok, expect_ok);
            if expect_ok { assert!(text.contains("400 г") && text.contains("сырники")); }
        }
    }

    #[test]
    fn api_error_message() {
        let msg = api_error(401, r#"{"error":{"message":"Invalid key"}}"#);
        assert!(msg.contains("401") && msg.contains("Invalid key") && msg.contains("ключ"));
    }

    #[test]
    fn key_stays_with_its_server() {
        let update = |base: &str, key: &str| AiSettingsUpdate {
            mode: "api".into(),
            provider: "custom".into(),
            base_url: base.into(),
            model: "m".into(),
            api_key: key.into(),
            clear_key: false,
            site: "deepseek".into(),
        };
        let mut s = AiSettings::default();
        s.apply(update("https://api.deepseek.com/v1", "sk-1")).unwrap();
        assert_eq!(s.api_key, "sk-1");
        // Тот же сервер, другой путь — ключ остаётся.
        s.apply(update("https://api.deepseek.com/v2", "")).unwrap();
        assert_eq!(s.api_key, "sk-1");
        // Другой сервер без нового ключа — ключ стирается.
        s.apply(update("https://evil.example/v1", "")).unwrap();
        assert!(s.api_key.is_empty());
        // Ключ по http на чужой сервер не принимаем вовсе.
        assert!(s.apply(update("http://evil.example/v1", "sk-2")).is_err());
        assert!(s.apply(update("http://localhost:11434/v1", "")).is_ok());
        assert!(s.apply(update("http://localhost.evil.example/v1", "")).is_err());
        assert!(is_local_url("http://[::1]:8080/v1"));
    }
}
