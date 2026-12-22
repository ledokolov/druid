//! Серверы VLESS, VMess, Trojan и Shadowsocks через встроенное ядро Xray-core.
//!
//! Xray лежит рядом с druid (`xray`/`xray.exe`, в .app — `Contents/MacOS/xray`).
//! Druid запускает его в фоне с одним сервером из ссылки и с локальным входом SOCKS5
//! на 127.0.0.1 по случайному логину и паролю. Ретранслятор Druid (src/vpn.rs) ходит
//! в интернет через этот вход — так что защита от утечек и проверка IP работают как с
//! обычным SOCKS5. Настройки передаются Xray через stdin и на диск не пишутся.
//!
//! Подписка (`https://…`) — адрес, по которому провайдер отдаёт список таких ссылок,
//! обычно в base64.

use std::{
    collections::hash_map::RandomState,
    hash::{BuildHasher, Hasher},
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{Mutex, OnceLock},
    thread,
    time::{Duration, Instant},
};

use serde_json::{Map, Value, json};

use crate::vpn::{Kind, Server};

/// Сколько ждать, пока Xray откроет вход.
const START_TIMEOUT: Duration = Duration::from_secs(8);
/// Подписка больше этого — что-то не то.
const MAX_SUBSCRIPTION: u64 = 2 * 1024 * 1024;
/// Больше серверов из одной подписки не берём.
const MAX_SERVERS: usize = 300;
/// Идентификатор этой копии Druid для провайдеров.
const DEVICE_FILE: &str = "device.json";

// ---------------------------------------------------------------------------
// Ссылки серверов
// ---------------------------------------------------------------------------

/// Ссылка сервера, который работает через Xray.
pub fn is_xray_link(link: &str) -> bool {
    let lower = link.trim().to_ascii_lowercase();
    ["vless://", "vmess://", "trojan://", "ss://"].iter().any(|s| lower.starts_with(s))
}

/// Сервер из ссылки `vless://`, `vmess://`, `trojan://` или `ss://`.
/// Ссылка целиком хранится в `Server::link`, в интерфейс уходят только имя, адрес и порт.
pub fn parse_link(link: &str) -> Result<Server, String> {
    let link = link.trim();
    let outbound = outbound(link)?;
    let (kind, host, port, name) = describe(link, &outbound)?;
    Ok(Server { id: 0, name, kind, host, port, username: String::new(), password: String::new(), link: link.to_string(), source: None })
}

/// Тип, адрес, порт и имя — для списка серверов.
fn describe(link: &str, out: &Value) -> Result<(Kind, String, u16, String), String> {
    let protocol = out["protocol"].as_str().unwrap_or("");
    let target = match protocol {
        "vless" | "vmess" => &out["settings"]["vnext"][0],
        _ => &out["settings"]["servers"][0],
    };
    let host = target["address"].as_str().unwrap_or("").to_string();
    let port = target["port"].as_u64().unwrap_or(0) as u16;
    let kind = match protocol {
        "vless" => Kind::Vless,
        "vmess" => Kind::Vmess,
        "trojan" => Kind::Trojan,
        _ => Kind::Shadowsocks,
    };
    let name = match kind {
        Kind::Vmess => vmess_json(link).ok().and_then(|v| v["ps"].as_str().map(str::to_string)).unwrap_or_default(),
        _ => link.split_once('#').map(|(_, n)| percent_decode(n)).unwrap_or_default(),
    };
    let name = name.trim();
    let name = if name.is_empty() { format!("{host}:{port}") } else { name.chars().take(60).collect() };
    Ok((kind, host, port, name))
}

/// Настройки исходящего соединения Xray для ссылки.
pub fn outbound(link: &str) -> Result<Value, String> {
    let (scheme, _) = link.split_once("://").ok_or("это не ссылка сервера")?;
    match scheme.to_ascii_lowercase().as_str() {
        "vless" => vless_or_trojan(link, "vless"),
        "trojan" => vless_or_trojan(link, "trojan"),
        "vmess" => vmess(link),
        "ss" => shadowsocks(link),
        other => Err(format!("тип «{other}» не поддерживается")),
    }
}

/// Разобранная ссылка вида `scheme://user@host:port?query#name`.
struct Url {
    user: String,
    host: String,
    port: u16,
    query: Vec<(String, String)>,
}

impl Url {
    fn parse(link: &str) -> Result<Url, String> {
        let rest = link.split_once("://").map(|(_, r)| r).unwrap_or(link);
        let rest = rest.split('#').next().unwrap_or("");
        let (main, query) = rest.split_once('?').unwrap_or((rest, ""));
        let main = main.trim_end_matches('/');
        let (user, addr) = main.rsplit_once('@').ok_or("в ссылке нет «@»")?;
        let (host, port) = if let Some(r) = addr.strip_prefix('[') {
            r.split_once("]:").ok_or("неверный адрес в ссылке")?
        } else {
            addr.rsplit_once(':').ok_or("в ссылке нет порта")?
        };
        let port = port.parse::<u16>().ok().filter(|p| *p > 0).ok_or("неверный порт в ссылке")?;
        if host.is_empty() {
            return Err("в ссылке нет адреса сервера".into());
        }
        let query = query
            .split('&')
            .filter(|p| !p.is_empty())
            .map(|p| {
                let (k, v) = p.split_once('=').unwrap_or((p, ""));
                (percent_decode(k), percent_decode(v))
            })
            .collect();
        Ok(Url { user: percent_decode(user), host: host.to_string(), port, query })
    }

    fn get(&self, key: &str) -> &str {
        self.query.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str()).unwrap_or("")
    }
}

fn vless_or_trojan(link: &str, protocol: &str) -> Result<Value, String> {
    let u = Url::parse(link)?;
    if u.user.is_empty() {
        return Err("в ссылке нет ключа доступа".into());
    }
    let default_security = if protocol == "trojan" { "tls" } else { "none" };
    let security = Some(u.get("security")).filter(|s| !s.is_empty()).unwrap_or(default_security);
    let stream = stream_settings(
        u.get("type"),
        security,
        &Transport {
            host: u.get("host"),
            path: u.get("path"),
            service_name: u.get("serviceName"),
            mode: u.get("mode"),
            header_type: u.get("headerType"),
            seed: u.get("seed"),
            sni: u.get("sni"),
            fingerprint: u.get("fp"),
            alpn: u.get("alpn"),
            public_key: u.get("pbk"),
            short_id: u.get("sid"),
            spider_x: u.get("spx"),
            fallback_host: &u.host,
        },
    )?;
    let settings = if protocol == "vless" {
        let mut user = Map::new();
        user.insert("id".into(), json!(u.user));
        user.insert("encryption".into(), json!(Some(u.get("encryption")).filter(|e| !e.is_empty()).unwrap_or("none")));
        if !u.get("flow").is_empty() {
            user.insert("flow".into(), json!(u.get("flow")));
        }
        json!({ "vnext": [{ "address": u.host, "port": u.port, "users": [user] }] })
    } else {
        json!({ "servers": [{ "address": u.host, "port": u.port, "password": u.user }] })
    };
    Ok(json!({ "protocol": protocol, "settings": settings, "streamSettings": stream }))
}

fn vmess_json(link: &str) -> Result<Value, String> {
    let body = link.split_once("://").map(|(_, r)| r).unwrap_or("");
    let body = body.split('#').next().unwrap_or("");
    let text = base64_decode(body).ok_or("ссылка vmess повреждена")?;
    serde_json::from_slice(&text).map_err(|_| "ссылка vmess повреждена".to_string())
}

fn vmess(link: &str) -> Result<Value, String> {
    let v = vmess_json(link)?;
    let s = |k: &str| match &v[k] {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    };
    let host = s("add");
    let port = s("port").parse::<u16>().ok().filter(|p| *p > 0).ok_or("неверный порт в ссылке vmess")?;
    if host.is_empty() || s("id").is_empty() {
        return Err("в ссылке vmess нет адреса или ключа".into());
    }
    let network = s("net");
    let security = if s("tls") == "tls" { "tls" } else if s("tls") == "reality" { "reality" } else { "none" };
    let path = s("path");
    let stream = stream_settings(
        &network,
        security,
        &Transport {
            host: &s("host"),
            path: &path,
            service_name: &path,
            mode: "",
            header_type: &s("type"),
            seed: "",
            sni: &s("sni"),
            fingerprint: &s("fp"),
            alpn: &s("alpn"),
            public_key: &s("pbk"),
            short_id: &s("sid"),
            spider_x: "",
            fallback_host: &host,
        },
    )?;
    let alter_id = s("aid").parse::<u32>().unwrap_or(0);
    let security_kind = Some(s("scy")).filter(|x| !x.is_empty()).unwrap_or_else(|| "auto".into());
    Ok(json!({
        "protocol": "vmess",
        "settings": { "vnext": [{ "address": host, "port": port, "users": [{ "id": s("id"), "alterId": alter_id, "security": security_kind }] }] },
        "streamSettings": stream,
    }))
}

fn shadowsocks(link: &str) -> Result<Value, String> {
    let body = link.split_once("://").map(|(_, r)| r).unwrap_or("");
    let body = body.split('#').next().unwrap_or("");
    let (body, query) = body.split_once('?').unwrap_or((body, ""));
    if query.split('&').any(|p| p.starts_with("plugin=")) {
        return Err("Shadowsocks с плагином пока не поддерживается".into());
    }
    let body = body.trim_end_matches('/');
    // SIP002: ss://base64(method:password)@host:port или ss://method:password@host:port.
    // Старый вид: ss://base64(method:password@host:port).
    let full = if body.contains('@') {
        let (user, addr) = body.rsplit_once('@').unwrap_or_default();
        let user = base64_decode(user)
            .and_then(|b| String::from_utf8(b).ok())
            .filter(|t| t.contains(':'))
            .unwrap_or_else(|| percent_decode(user));
        format!("{user}@{addr}")
    } else {
        base64_decode(body).and_then(|b| String::from_utf8(b).ok()).ok_or("ссылка ss повреждена")?
    };
    let u = Url::parse(&format!("ss://{full}"))?;
    let (method, password) = u.user.split_once(':').ok_or("в ссылке ss нет шифра и пароля")?;
    Ok(json!({
        "protocol": "shadowsocks",
        "settings": { "servers": [{ "address": u.host, "port": u.port, "method": method, "password": password }] },
    }))
}

/// Параметры транспорта и шифрования из ссылки.
struct Transport<'a> {
    host: &'a str,
    path: &'a str,
    service_name: &'a str,
    mode: &'a str,
    header_type: &'a str,
    seed: &'a str,
    sni: &'a str,
    fingerprint: &'a str,
    alpn: &'a str,
    public_key: &'a str,
    short_id: &'a str,
    spider_x: &'a str,
    fallback_host: &'a str,
}

fn stream_settings(network: &str, security: &str, t: &Transport) -> Result<Value, String> {
    let network = match network {
        "" | "tcp" | "raw" => "raw",
        "splithttp" => "xhttp",
        other => other,
    };
    let mut stream = Map::new();
    stream.insert("network".into(), json!(network));
    let path = if t.path.is_empty() { "/" } else { t.path };
    match network {
        "raw" if t.header_type == "http" => {
            let mut request = json!({ "path": [path] });
            if !t.host.is_empty() {
                request["headers"] = json!({ "Host": t.host.split(',').map(str::trim).collect::<Vec<_>>() });
            }
            stream.insert("rawSettings".into(), json!({ "header": { "type": "http", "request": request } }));
        }
        "raw" => {}
        "ws" => {
            stream.insert("wsSettings".into(), json!({ "path": path, "host": t.host }));
        }
        "httpupgrade" => {
            stream.insert("httpupgradeSettings".into(), json!({ "path": path, "host": t.host }));
        }
        "xhttp" => {
            let mode = if t.mode.is_empty() { "auto" } else { t.mode };
            stream.insert("xhttpSettings".into(), json!({ "path": path, "host": t.host, "mode": mode }));
        }
        "grpc" => {
            stream.insert("grpcSettings".into(), json!({ "serviceName": t.service_name, "multiMode": t.mode == "multi" }));
        }
        "kcp" | "mkcp" => {
            let mut kcp = json!({ "header": { "type": if t.header_type.is_empty() { "none" } else { t.header_type } } });
            if !t.seed.is_empty() {
                kcp["seed"] = json!(t.seed);
            }
            stream.insert("network".into(), json!("kcp"));
            stream.insert("kcpSettings".into(), kcp);
        }
        other => return Err(format!("транспорт «{other}» не поддерживается")),
    }
    let sni = if t.sni.is_empty() { if t.host.is_empty() { t.fallback_host } else { t.host } } else { t.sni };
    match security {
        "" | "none" => {}
        "tls" => {
            let mut tls = Map::new();
            tls.insert("serverName".into(), json!(sni));
            if !t.fingerprint.is_empty() {
                tls.insert("fingerprint".into(), json!(t.fingerprint));
            }
            if !t.alpn.is_empty() {
                tls.insert("alpn".into(), json!(t.alpn.split(',').map(str::trim).collect::<Vec<_>>()));
            }
            stream.insert("security".into(), json!("tls"));
            stream.insert("tlsSettings".into(), Value::Object(tls));
        }
        "reality" => {
            if t.public_key.is_empty() {
                return Err("в ссылке Reality нет ключа pbk".into());
            }
            let fingerprint = if t.fingerprint.is_empty() { "chrome" } else { t.fingerprint };
            stream.insert("security".into(), json!("reality"));
            stream.insert(
                "realitySettings".into(),
                json!({ "serverName": sni, "fingerprint": fingerprint, "publicKey": t.public_key, "shortId": t.short_id, "spiderX": t.spider_x }),
            );
        }
        other => return Err(format!("шифрование «{other}» не поддерживается")),
    }
    Ok(Value::Object(stream))
}

// ---------------------------------------------------------------------------
// Подписки
// ---------------------------------------------------------------------------

/// Похоже ли на ссылку-подписку, а не на HTTP-прокси вида `http://host:port`.
pub fn is_subscription(link: &str) -> bool {
    let lower = link.trim().to_ascii_lowercase();
    if lower.starts_with("https://") {
        return true;
    }
    lower.strip_prefix("http://").is_some_and(|rest| rest.split_once('/').is_some_and(|(_, path)| !path.is_empty()))
}

/// Скачанная подписка: название и серверы.
pub struct Fetched {
    pub name: String,
    pub servers: Vec<Server>,
}

/// Идентификатор этой копии Druid для провайдеров, которые ограничивают число устройств (HWID).
/// Это случайное число, а не серийный номер или другие сведения о компьютере. Оно создаётся один раз:
/// новое число провайдер посчитал бы новым устройством.
pub fn device_id() -> &'static str {
    static ID: OnceLock<String> = OnceLock::new();
    ID.get_or_init(|| {
        if let Some(id) = crate::storage::read_json::<String>(DEVICE_FILE).filter(|id| valid_device_id(id)) {
            return id;
        }
        let id = token();
        if let Err(e) = crate::storage::write_private_json(DEVICE_FILE, &id) {
            eprintln!("druid: не удалось сохранить идентификатор устройства: {e}");
        }
        id
    })
}

/// Панель Remnawave принимает 10–64 латинских букв, цифр, `=` и `-`.
fn valid_device_id(id: &str) -> bool {
    (10..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'=' || b == b'-')
}

/// Скачать подписку и разобрать серверы. Идёт тем же путём, что и страницы (при включённом VPN — через него).
pub fn fetch_subscription(url: &str) -> Result<Fetched, String> {
    fetch_as(url, device_id())
}

fn fetch_as(url: &str, device: &str) -> Result<Fetched, String> {
    let url = url.trim();
    let host = url.split_once("://").map(|(_, r)| r).unwrap_or(url).split(['/', '?', '#']).next().unwrap_or("").to_string();
    // Часть панелей отдаёт список только «знакомым» клиентам — тогда спрашиваем ещё раз.
    let mut last = String::from("подписка пустая");
    for agent in [concat!("Druid/", env!("CARGO_PKG_VERSION")), "v2rayN/7.10.0"] {
        let reply = download(url, agent, device)?;
        let mut servers = if reply.status == 200 { parse_subscription(&reply.body) } else { Vec::new() };
        // Вместо отказа панели часто присылают «серверы» с пустым адресом, а сообщение пишут в названии.
        let mut notes = Vec::new();
        servers.retain(|s| {
            let real = !is_placeholder(s);
            if !real {
                notes.push(s.name.clone());
            }
            real
        });
        if servers.is_empty() {
            last = refusal(&reply, &notes);
            // Лимит устройств от имени клиента не зависит.
            if reply.device_limit {
                break;
            }
            continue;
        }
        let name = reply.title.filter(|t| !t.trim().is_empty()).unwrap_or(host.clone());
        return Ok(Fetched { name: name.chars().take(60).collect(), servers });
    }
    Err(last)
}

/// «Сервер», к которому нельзя подключиться: им панель передаёт сообщение.
fn is_placeholder(server: &Server) -> bool {
    matches!(server.host.as_str(), "0.0.0.0" | "[::]" | "::") || server.port == 0
        || (server.port == 1 && matches!(server.host.as_str(), "127.0.0.1" | "localhost"))
}

/// Почему провайдер не дал серверы.
fn refusal(reply: &Reply, notes: &[String]) -> String {
    let reason = if reply.device_limit {
        "достигнут лимит устройств — удалите лишнее устройство в личном кабинете или боте провайдера и попробуйте снова".to_string()
    } else if reply.needs_device {
        "провайдер не принял идентификатор этого устройства (HWID)".into()
    } else if !notes.is_empty() {
        "провайдер не выдал серверы".into()
    } else if reply.status == 404 {
        "провайдер ответил 404: ссылка устарела или это устройство не разрешено".into()
    } else if reply.status != 200 {
        format!("сервер подписки ответил {}", reply.status)
    } else if reply.body.trim_start().starts_with('<') {
        "по адресу открылась веб-страница, а не подписка".into()
    } else {
        "в подписке нет серверов, которые понимает Druid".into()
    };
    let said = if notes.is_empty() { reply.announce.clone().unwrap_or_default() } else { notes.join(" · ") };
    let said: String = said.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(200).collect();
    if said.is_empty() { reason } else { format!("{reason}. Сообщение провайдера: «{said}»") }
}

/// Ответ сервера подписки.
struct Reply {
    status: u16,
    body: String,
    title: Option<String>,
    announce: Option<String>,
    /// Достигнут лимит устройств.
    device_limit: bool,
    /// Панель не увидела HWID.
    needs_device: bool,
}

fn download(url: &str, agent: &str, device: &str) -> Result<Reply, String> {
    let os = match std::env::consts::OS {
        "macos" => "macOS",
        "windows" => "Windows",
        _ => "Linux",
    };
    let response = crate::net::agent()
        .get(url)
        .header("User-Agent", agent)
        // Имена заголовков общие для Happ, v2RayTun и панели Remnawave.
        .header("x-hwid", device)
        .header("x-device-os", os)
        .header("x-device-model", "Druid")
        .config()
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(25)))
        .build()
        .call()
        .map_err(|e| format!("не удалось скачать подписку ({e})"))?;
    let status = response.status().as_u16();
    let headers = response.headers();
    let text = |name: &str| {
        headers.get(name).and_then(|v| v.to_str().ok()).map(|t| match t.strip_prefix("base64:") {
            Some(b) => base64_decode(b).and_then(|d| String::from_utf8(d).ok()).unwrap_or_default(),
            None => percent_decode(t),
        })
    };
    let flag = |name: &str| headers.get(name).is_some_and(|v| v.as_bytes().eq_ignore_ascii_case(b"true"));
    let mut reply = Reply {
        status,
        body: String::new(),
        title: text("profile-title"),
        announce: text("announce"),
        device_limit: flag("x-hwid-max-devices-reached") || flag("x-hwid-limit"),
        needs_device: flag("x-hwid-not-supported"),
    };
    let mut body = Vec::new();
    response
        .into_body()
        .into_reader()
        .take(MAX_SUBSCRIPTION + 1)
        .read_to_end(&mut body)
        .map_err(|e| format!("подписка не скачалась ({e})"))?;
    if body.len() as u64 > MAX_SUBSCRIPTION {
        return Err("подписка слишком большая".into());
    }
    reply.body = String::from_utf8_lossy(&body).into_owned();
    Ok(reply)
}

/// Список ссылок: обычным текстом или в base64. Непонятные строки пропускаются.
pub fn parse_subscription(body: &str) -> Vec<Server> {
    let compact: String = body.split_whitespace().collect();
    let text = if body.contains("://") {
        body.to_string()
    } else {
        base64_decode(&compact).and_then(|b| String::from_utf8(b).ok()).unwrap_or_default()
    };
    let mut out = Vec::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let parsed = if is_xray_link(line) {
            parse_link(line)
        } else {
            crate::vpn::parse_server(&crate::vpn::NewServer { link: line.into(), ..Default::default() })
        };
        if let Ok(server) = parsed {
            out.push(server);
            if out.len() >= MAX_SERVERS {
                break;
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Процесс Xray
// ---------------------------------------------------------------------------

/// Запущенный Xray и номер маршрута, для которого он запущен.
static RUNNING: Mutex<Option<(u64, Child)>> = Mutex::new(None);

/// Где лежит ядро: рядом с druid (или путь из `DRUID_XRAY` — для разработки).
pub fn binary() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("DRUID_XRAY").map(PathBuf::from).filter(|p| p.is_file()) {
        return Some(p);
    }
    let exe = std::env::current_exe().ok()?;
    let exe = std::fs::canonicalize(&exe).unwrap_or(exe);
    // На Linux ядро лежит в общей папке программ (/usr/bin, ~/.local/bin) и называется
    // druid-xray, чтобы не спорить с отдельно установленным Xray.
    let names: &[&str] = if cfg!(windows) { &["xray.exe"] } else { &["xray", "druid-xray"] };
    let dir = exe.parent()?;
    names.iter().map(|n| dir.join(n)).find(|p| p.is_file())
}

pub fn available() -> bool {
    binary().is_some()
}

/// Запустить Xray для сервера `link`. Возвращает локальный SOCKS5-вход как сервер для ретранслятора.
/// `seq` — номер маршрута: если его успели сменить, запущенное ядро останавливается.
pub fn start(seq: u64, link: &str) -> Result<Server, String> {
    let bin = binary().ok_or("ядро Xray не найдено — скачайте установщик Druid заново")?;
    let outbound = outbound(link)?;
    let port = TcpListener::bind("127.0.0.1:0").and_then(|l| l.local_addr()).map_err(|e| e.to_string())?.port();
    let (user, pass) = (token(), token());
    let config = json!({
        "log": { "loglevel": "warning" },
        "inbounds": [{
            "listen": "127.0.0.1",
            "port": port,
            "protocol": "socks",
            "settings": { "auth": "password", "accounts": [{ "user": user, "pass": pass }], "udp": false },
        }],
        "outbounds": [outbound],
    });

    let mut command = Command::new(&bin);
    command.args(["run", "-config", "stdin:"]).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut guard = RUNNING.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, mut old)) = guard.take() {
        let _ = old.kill();
        let _ = old.wait();
    }
    let mut child = command.spawn().map_err(|e| format!("не удалось запустить Xray ({e})"))?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(config.to_string().as_bytes());
    }
    let stderr = child.stderr.take();
    remember_pid(child.id());

    // Ждём, пока откроется вход; если Xray сразу завершился — показываем его причину.
    let started = Instant::now();
    loop {
        if let Ok(Some(_)) = child.try_wait() {
            let mut log = String::new();
            if let Some(mut e) = stderr {
                let _ = e.read_to_string(&mut log);
            }
            forget_pid();
            return Err(explain(&log));
        }
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            break;
        }
        if started.elapsed() > START_TIMEOUT {
            let _ = child.kill();
            let _ = child.wait();
            forget_pid();
            return Err("Xray не запустился вовремя".into());
        }
        thread::sleep(Duration::from_millis(60));
    }
    if let Some(e) = stderr {
        thread::spawn(move || {
            for line in BufReader::new(e).lines().map_while(Result::ok) {
                eprintln!("druid: xray: {line}");
            }
        });
    }
    *guard = Some((seq, child));
    Ok(Server {
        id: 0,
        name: "xray".into(),
        kind: Kind::Socks5,
        host: "127.0.0.1".into(),
        port,
        username: user,
        password: pass,
        link: String::new(),
        source: None,
    })
}

/// Остановить ядро (VPN выключили, выбрали обычный сервер или закрыли Druid).
pub fn stop() {
    if let Some((_, mut child)) = RUNNING.lock().unwrap_or_else(|e| e.into_inner()).take() {
        let _ = child.kill();
        let _ = child.wait();
        forget_pid();
    }
}

/// Остановить, только если ядро запущено для маршрута `seq` (маршрут успели сменить).
pub fn stop_if(seq: u64) {
    let mut guard = RUNNING.lock().unwrap_or_else(|e| e.into_inner());
    if guard.as_ref().is_some_and(|(s, _)| *s == seq) {
        if let Some((_, mut child)) = guard.take() {
            let _ = child.kill();
            let _ = child.wait();
            forget_pid();
        }
    }
}

/// Последняя строка ошибки Xray, без отметки времени.
fn explain(log: &str) -> String {
    let line = log.lines().rev().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    let line = line.split_once("] ").map(|(_, rest)| rest).unwrap_or(line);
    if line.is_empty() { "Xray завершился с ошибкой".into() } else { format!("Xray: {}", line.chars().take(200).collect::<String>()) }
}

/// Случайная строка для логина и пароля локального входа.
fn token() -> String {
    let mut out = String::new();
    for _ in 0..2 {
        let mut h = RandomState::new().build_hasher();
        h.write_u64(std::process::id() as u64);
        out.push_str(&format!("{:016x}", h.finish()));
    }
    out
}

// ---------- если Druid закрылся аварийно, ядро не должно остаться висеть ----------

fn pid_file() -> PathBuf {
    crate::storage::data_dir().join("xray.pid")
}

fn remember_pid(pid: u32) {
    let _ = std::fs::write(pid_file(), pid.to_string());
}

fn forget_pid() {
    let _ = std::fs::remove_file(pid_file());
}

/// При запуске: остановить Xray, оставшийся от прошлого сеанса.
pub fn cleanup_stale() {
    let Some(pid) = std::fs::read_to_string(pid_file()).ok().and_then(|s| s.trim().parse::<u32>().ok()) else { return };
    forget_pid();
    #[cfg(unix)]
    {
        let name = Command::new("ps").args(["-p", &pid.to_string(), "-o", "comm="]).output().ok();
        if name.is_some_and(|o| String::from_utf8_lossy(&o.stdout).trim().ends_with("xray")) {
            let _ = Command::new("kill").arg(pid.to_string()).status();
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let list = Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/NH"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .ok();
        if list.is_some_and(|o| String::from_utf8_lossy(&o.stdout).to_ascii_lowercase().contains("xray.exe")) {
            let _ = Command::new("taskkill").args(["/PID", &pid.to_string(), "/F"]).creation_flags(CREATE_NO_WINDOW).status();
        }
    }
}

// ---------------------------------------------------------------------------
// Мелочи
// ---------------------------------------------------------------------------

pub fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Some(v) = std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// base64 обоих алфавитов (`+/` и `-_`), с `=` в конце или без.
pub fn base64_decode(s: &str) -> Option<Vec<u8>> {
    let s = s.trim().trim_end_matches('=');
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'\r' | b'\n' | b' ' => continue,
            _ => return None,
        } as u32;
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const VLESS: &str = "vless://11111111-2222-3333-4444-555555555555@nl.example.com:443?type=tcp&security=reality&pbk=V3ScZDGcv1A8LsNcFRz9v8C0D1yfkpnz5wzcSRgeMy0&fp=chrome&sni=www.microsoft.com&sid=ab12&spx=%2F&flow=xtls-rprx-vision&encryption=none#%F0%9F%87%B3%F0%9F%87%B1%20Netherlands";

    #[test]
    fn parses_vless_reality() {
        let s = parse_link(VLESS).unwrap();
        assert_eq!((s.kind, s.host.as_str(), s.port), (Kind::Vless, "nl.example.com", 443));
        assert_eq!(s.name, "🇳🇱 Netherlands");
        let o = outbound(VLESS).unwrap();
        assert_eq!(o["settings"]["vnext"][0]["users"][0]["flow"], "xtls-rprx-vision");
        assert_eq!(o["streamSettings"]["security"], "reality");
        assert_eq!(o["streamSettings"]["realitySettings"]["publicKey"], "V3ScZDGcv1A8LsNcFRz9v8C0D1yfkpnz5wzcSRgeMy0");
        assert_eq!(o["streamSettings"]["realitySettings"]["spiderX"], "/");
        assert_eq!(o["streamSettings"]["network"], "raw");
    }

    #[test]
    fn parses_vless_ws_tls_and_trojan() {
        let o = outbound("vless://id@h.com:443?type=ws&security=tls&path=%2Fws&host=cdn.h.com#x").unwrap();
        assert_eq!(o["streamSettings"]["wsSettings"]["path"], "/ws");
        assert_eq!(o["streamSettings"]["tlsSettings"]["serverName"], "cdn.h.com");
        let t = outbound("trojan://secret@t.com:443?sni=t.com#T").unwrap();
        assert_eq!(t["settings"]["servers"][0]["password"], "secret");
        assert_eq!(t["streamSettings"]["security"], "tls");
        let g = outbound("vless://id@g.com:443?type=grpc&serviceName=svc&security=tls").unwrap();
        assert_eq!(g["streamSettings"]["grpcSettings"]["serviceName"], "svc");
    }

    #[test]
    fn parses_vmess() {
        let json = r#"{"v":"2","ps":"Германия","add":"de.example.com","port":"8443","id":"uuid-1","aid":"0","scy":"auto","net":"ws","type":"none","host":"de.example.com","path":"/v","tls":"tls","sni":"de.example.com"}"#;
        let link = format!("vmess://{}", crate::vpn::base64_encode(json.as_bytes()));
        let s = parse_link(&link).unwrap();
        assert_eq!((s.kind, s.name.as_str(), s.port), (Kind::Vmess, "Германия", 8443));
        let o = outbound(&link).unwrap();
        assert_eq!(o["settings"]["vnext"][0]["users"][0]["id"], "uuid-1");
        assert_eq!(o["streamSettings"]["wsSettings"]["path"], "/v");
    }

    #[test]
    fn parses_shadowsocks() {
        let user = crate::vpn::base64_encode(b"chacha20-ietf-poly1305:pa:ss");
        let o = outbound(&format!("ss://{user}@1.2.3.4:8388#SS")).unwrap();
        assert_eq!(o["settings"]["servers"][0]["method"], "chacha20-ietf-poly1305");
        assert_eq!(o["settings"]["servers"][0]["password"], "pa:ss");
        let legacy = crate::vpn::base64_encode(b"aes-256-gcm:pw@5.6.7.8:443");
        let o = outbound(&format!("ss://{legacy}#old")).unwrap();
        assert_eq!(o["settings"]["servers"][0]["address"], "5.6.7.8");
        let plain = outbound("ss://2022-blake3-aes-128-gcm:a%2Bb@9.9.9.9:1#p").unwrap();
        assert_eq!(plain["settings"]["servers"][0]["password"], "a+b");
        assert!(outbound("ss://YWVzLTI1Ni1nY206cHc@1.1.1.1:1?plugin=obfs-local").is_err());
    }

    #[test]
    fn subscription_in_base64_and_plain() {
        let list = format!("{VLESS}\ntrojan://p@t.com:443#T\nhysteria2://x@y:1\nsocks5://u:p@s.com:1080\n");
        let encoded = crate::vpn::base64_encode(list.as_bytes());
        for body in [list.clone(), encoded, format!("{}\n", crate::vpn::base64_encode(list.as_bytes()).replace('+', "-").replace('/', "_"))] {
            let servers = parse_subscription(&body);
            assert_eq!(servers.len(), 3, "hysteria2 пропускается");
            assert_eq!(servers[2].kind, Kind::Socks5);
        }
        assert!(parse_subscription("<html>login</html>").is_empty());
    }

    /// Сервер подписки: `answer` получает заголовки запроса (строчными) и даёт статус, заголовки и тело.
    fn panel(answer: fn(&str) -> (u16, String, String)) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            for mut c in listener.incoming().flatten() {
                // Дочитываем заголовки целиком: запрос может прийти несколькими кусками.
                let mut req = Vec::new();
                let mut buf = [0u8; 1024];
                while !req.windows(4).any(|w| w == b"\r\n\r\n") {
                    match c.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => req.extend_from_slice(&buf[..n]),
                    }
                }
                let (status, headers, body) = answer(&String::from_utf8_lossy(&req).to_lowercase());
                let _ = write!(c, "HTTP/1.1 {status} X\r\nContent-Length: {}\r\n{headers}Connection: close\r\n\r\n{body}", body.len());
            }
        });
        format!("http://127.0.0.1:{port}/sub/abc")
    }

    const DEVICE: &str = "0123456789abcdef0123456789abcdef";

    #[test]
    fn downloads_subscription() {
        let _route = crate::vpn::ROUTE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        // Первому клиенту — страница, «знакомому» — список в base64 с названием.
        let url = panel(|req| {
            let title = crate::vpn::base64_encode("Мой VPN".as_bytes());
            let body = if req.contains("v2rayn") {
                crate::vpn::base64_encode(format!("{VLESS}\ntrojan://p@t.com:443#T").as_bytes())
            } else {
                "<html>Откройте в приложении</html>".to_string()
            };
            (200, format!("profile-title: base64:{title}\r\n"), body)
        });
        let fetched = fetch_as(&url, DEVICE).unwrap();
        assert_eq!(fetched.name, "Мой VPN");
        assert_eq!(fetched.servers.len(), 2);
        assert_eq!(fetched.servers[1].kind, Kind::Trojan);
    }

    #[test]
    fn subscription_with_device_limit() {
        let _route = crate::vpn::ROUTE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        // Как Remnawave: без HWID — 404.
        let url = panel(|req| {
            if req.contains(&format!("x-hwid: {DEVICE}\r\n")) && req.contains("x-device-os: ") {
                (200, "x-hwid-active: true\r\n".into(), VLESS.into())
            } else {
                (404, "x-hwid-active: true\r\nx-hwid-not-supported: true\r\n".into(), String::new())
            }
        });
        assert_eq!(fetch_as(&url, DEVICE).unwrap().servers.len(), 1);
        assert!(fetch_as(&url, "other-device").err().unwrap().contains("HWID"));

        // Лимит исчерпан: понятная причина и сообщение провайдера.
        let url = panel(|_| {
            let said = crate::vpn::base64_encode("Откройте бота".as_bytes());
            (404, format!("x-hwid-max-devices-reached: true\r\nannounce: base64:{said}\r\n"), String::new())
        });
        let e = fetch_as(&url, DEVICE).err().unwrap();
        assert!(e.contains("лимит устройств") && e.contains("Откройте бота"), "{e}");

        // Устройство уже в списке, лимит заполнен, но серверы выданы — это не ошибка.
        let url = panel(|_| (200, "x-hwid-limit: true\r\n".into(), VLESS.into()));
        assert_eq!(fetch_as(&url, DEVICE).unwrap().servers.len(), 1);

        // Сообщение вместо сервера не попадает в список.
        let url = panel(|_| {
            (200, String::new(), "vless://00000000-0000-0000-0000-000000000000@0.0.0.0:1?type=tcp#App%20not%20supported".into())
        });
        assert!(fetch_as(&url, DEVICE).err().unwrap().contains("App not supported"));
    }

    #[test]
    fn device_id_format() {
        assert!(valid_device_id(&token()));
        assert!(!valid_device_id("short"));
        assert!(!valid_device_id("bad\r\nheader-value"));
    }

    #[test]
    fn tells_subscription_from_proxy() {
        assert!(is_subscription("https://sub.example.com/abc"));
        assert!(is_subscription("http://sub.example.com/api/sub/xyz"));
        assert!(!is_subscription("http://proxy.example.com:8080"));
        assert!(!is_subscription("socks5://h:1080"));
    }

    /// Настоящий Xray принимает собранные настройки: `DRUID_XRAY=… cargo test -- --ignored xray_accepts`.
    #[test]
    #[ignore]
    fn xray_accepts_generated_configs() {
        let bin = binary().expect("укажите DRUID_XRAY");
        let links = [
            VLESS.to_string(),
            "vless://id-1111-2222-3333-444444444444@h.com:443?type=ws&security=tls&path=%2Fws&host=cdn.h.com".into(),
            "vless://11111111-2222-3333-4444-555555555555@h.com:443?type=xhttp&security=tls&path=%2Fx&mode=auto".into(),
            "vless://11111111-2222-3333-4444-555555555555@g.com:443?type=grpc&serviceName=svc&security=tls".into(),
            "trojan://secret@t.com:443?sni=t.com".into(),
            format!("ss://{}@1.2.3.4:8388", crate::vpn::base64_encode(b"chacha20-ietf-poly1305:pw")),
        ];
        for link in links {
            let config = json!({ "inbounds": [], "outbounds": [outbound(&link).unwrap()] });
            let mut child = Command::new(&bin)
                .args(["run", "-test", "-config", "stdin:"])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            child.stdin.take().unwrap().write_all(config.to_string().as_bytes()).unwrap();
            let out = child.wait_with_output().unwrap();
            assert!(out.status.success(), "{link}\n{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        }
    }
}
