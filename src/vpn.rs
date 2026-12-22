//! Встроенный VPN без отдельных программ.
//!
//! Druid всегда пускает трафик страниц через свой ретранслятор SOCKS5 на 127.0.0.1.
//! Пока VPN выключен, ретранслятор соединяет напрямую; когда включён — через выбранный
//! сервер (SOCKS5 или HTTP-прокси, с логином и паролем или без). Поэтому VPN включается
//! мгновенно, без перезапуска вкладок, и одинаково работает на macOS, Windows и Linux.
//!
//! Защита от утечек: если сервер VPN недоступен, соединение не уходит в обход, а обрывается.
//! Адреса компьютера и локальной сети (localhost, 192.168.*, 10.* …) всегда идут напрямую.
//! Имена сайтов передаются серверу как есть, DNS-запросы тоже не уходят мимо VPN.
//! WebRTC при включённом VPN выключается: его UDP-запросы идут мимо прокси и выдают настоящий IP.
//! Через сервер ретранслятор пускает только программы этого же пользователя компьютера.

use std::{
    collections::HashMap,
    io::{self, Read, Write},
    net::{IpAddr, Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs},
    sync::{
        Arc, Mutex, OnceLock, RwLock,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    },
    thread,
    time::Duration,
};

use serde::{Deserialize, Serialize};

use crate::storage;

const FILE: &str = "vpn.json";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Пока идёт рукопожатие — не ждём вечно.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
/// Больше соединений одновременно не держим: на каждое уходит по два потока.
const MAX_CONNECTIONS: usize = 512;

// ---------------------------------------------------------------------------
// Настройки
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[default]
    Socks5,
    Http,
    /// Эти четыре работают через встроенное ядро Xray (src/xray.rs).
    Vless,
    Vmess,
    Trojan,
    Shadowsocks,
}

impl Kind {
    pub fn needs_xray(self) -> bool {
        matches!(self, Kind::Vless | Kind::Vmess | Kind::Trojan | Kind::Shadowsocks)
    }
}

/// Сервер VPN. Пароль и ссылка хранятся только в `vpn.json` (права 0600) и никогда не уходят в интерфейс.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Server {
    pub id: u64,
    pub name: String,
    pub kind: Kind,
    pub host: String,
    pub port: u16,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub password: String,
    /// Ссылка `vless://…` и т. п. — для серверов через Xray. В ней ключ доступа.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub link: String,
    /// Из какой подписки сервер.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<u64>,
}

/// Подписка провайдера. Адрес содержит ключ доступа, поэтому в интерфейс уходит только хост.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Subscription {
    pub id: u64,
    pub name: String,
    pub url: String,
    #[serde(default)]
    pub updated: i64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct SubscriptionView {
    pub id: u64,
    pub name: String,
    pub host: String,
    pub count: usize,
    pub updated: i64,
}

/// Сервер, как его видит интерфейс: без пароля.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ServerView {
    pub id: u64,
    pub name: String,
    pub kind: Kind,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub has_password: bool,
    pub source: Option<u64>,
}

impl From<&Server> for ServerView {
    fn from(s: &Server) -> Self {
        ServerView {
            id: s.id,
            name: s.name.clone(),
            kind: s.kind,
            host: s.host.clone(),
            port: s.port,
            username: s.username.clone(),
            has_password: !s.password.is_empty(),
            source: s.source,
        }
    }
}

/// Новый сервер из настроек: ссылкой (`socks5://user:pass@host:1080`) или по полям.
#[derive(Debug, Clone, Deserialize, Default)]
pub struct NewServer {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub link: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub host: String,
    #[serde(default)]
    pub port: String,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub password: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Config {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub active: Option<u64>,
    #[serde(default)]
    pub servers: Vec<Server>,
    #[serde(default)]
    pub subscriptions: Vec<Subscription>,
    #[serde(default)]
    next_id: u64,
}

impl Config {
    pub fn load() -> Self {
        let mut c: Config = storage::read_json(FILE).unwrap_or_default();
        if c.active.is_none_or(|id| !c.servers.iter().any(|s| s.id == id)) {
            c.active = c.servers.first().map(|s| s.id);
        }
        if c.active.is_none() {
            c.enabled = false;
        }
        c
    }

    pub fn save(&self) {
        if let Err(e) = storage::write_private_json(FILE, self) {
            eprintln!("druid: не удалось сохранить настройки VPN: {e}");
        }
    }

    pub fn active_server(&self) -> Option<&Server> {
        self.active.and_then(|id| self.servers.iter().find(|s| s.id == id))
    }

    /// Куда сейчас вести трафик: сервер, если VPN включён.
    pub fn route(&self) -> Option<Server> {
        if self.enabled { self.active_server().cloned() } else { None }
    }

    pub fn views(&self) -> Vec<ServerView> {
        self.servers.iter().map(ServerView::from).collect()
    }

    fn new_id(&mut self) -> u64 {
        let used = self.servers.iter().map(|s| s.id).chain(self.subscriptions.iter().map(|s| s.id)).max().unwrap_or(0);
        self.next_id = self.next_id.max(used) + 1;
        self.next_id
    }

    pub fn add(&mut self, new: NewServer) -> Result<u64, String> {
        let server = parse_server(&new)?;
        let id = self.push_server(server);
        self.save();
        Ok(id)
    }

    fn push_server(&mut self, mut server: Server) -> u64 {
        server.id = self.new_id();
        let id = server.id;
        self.servers.push(server);
        if self.active.is_none() {
            self.active = Some(id);
        }
        id
    }

    pub fn remove(&mut self, id: u64) {
        self.servers.retain(|s| s.id != id);
        self.fix_active();
        self.save();
    }

    fn fix_active(&mut self) {
        if self.active.is_none_or(|id| !self.servers.iter().any(|s| s.id == id)) {
            self.active = self.servers.first().map(|s| s.id);
        }
        if self.active.is_none() {
            self.enabled = false;
        }
    }

    /// Новая подписка или её обновление. Выбранный сервер остаётся выбранным,
    /// если он есть в новом списке (сравниваем по ссылке).
    pub fn set_subscription(&mut self, existing: Option<u64>, name: String, url: String, servers: Vec<Server>, now: i64) -> u64 {
        let id = match existing.and_then(|id| self.subscriptions.iter_mut().find(|s| s.id == id)) {
            Some(sub) => {
                sub.name = name;
                sub.updated = now;
                sub.id
            }
            None => {
                let id = self.new_id();
                self.subscriptions.push(Subscription { id, name, url, updated: now });
                id
            }
        };
        let active_key = self.active_server().filter(|s| s.source == Some(id)).map(|s| (s.link.clone(), s.host.clone(), s.port));
        self.servers.retain(|s| s.source != Some(id));
        let mut reselect = None;
        for mut server in servers {
            server.source = Some(id);
            let key = (server.link.clone(), server.host.clone(), server.port);
            let new_id = self.push_server(server);
            if active_key.as_ref() == Some(&key) {
                reselect = Some(new_id);
            }
        }
        if active_key.is_some() {
            self.active = reselect;
        }
        self.fix_active();
        self.save();
        id
    }

    pub fn subscription_url(&self, id: u64) -> Option<String> {
        self.subscriptions.iter().find(|s| s.id == id).map(|s| s.url.clone())
    }

    pub fn remove_subscription(&mut self, id: u64) {
        self.subscriptions.retain(|s| s.id != id);
        self.servers.retain(|s| s.source != Some(id));
        self.fix_active();
        self.save();
    }

    pub fn subscription_views(&self) -> Vec<SubscriptionView> {
        self.subscriptions
            .iter()
            .map(|s| SubscriptionView {
                id: s.id,
                name: s.name.clone(),
                host: s.url.split_once("://").map(|(_, r)| r).unwrap_or("").split(['/', '?', '#']).next().unwrap_or("").to_string(),
                count: self.servers.iter().filter(|x| x.source == Some(s.id)).count(),
                updated: s.updated,
            })
            .collect()
    }

    pub fn select(&mut self, id: u64) -> bool {
        if !self.servers.iter().any(|s| s.id == id) {
            return false;
        }
        self.active = Some(id);
        self.save();
        true
    }

    pub fn set_enabled(&mut self, on: bool) -> bool {
        self.enabled = on && self.active_server().is_some();
        self.save();
        self.enabled
    }
}

/// Разобрать сервер из ссылки или из полей формы.
pub fn parse_server(new: &NewServer) -> Result<Server, String> {
    let (mut kind, mut host, mut port, mut username, mut password) =
        (new.kind.trim().to_lowercase(), new.host.trim().to_string(), new.port.trim().to_string(), new.username.clone(), new.password.clone());
    let link = new.link.trim();
    if crate::xray::is_xray_link(link) {
        let mut server = crate::xray::parse_link(link)?;
        if !new.name.trim().is_empty() {
            server.name = new.name.trim().chars().take(40).collect();
        }
        return Ok(server);
    }
    if !link.is_empty() {
        let (scheme, rest) = link.split_once("://").ok_or("ссылка должна начинаться с socks5:// или http://")?;
        kind = scheme.to_lowercase();
        let rest = rest.trim_end_matches('/');
        let (auth, addr) = match rest.rsplit_once('@') {
            Some((a, h)) => (Some(a), h),
            None => (None, rest),
        };
        if let Some(auth) = auth {
            let (u, p) = auth.split_once(':').unwrap_or((auth, ""));
            username = crate::xray::percent_decode(u);
            password = crate::xray::percent_decode(p);
        }
        let (h, p) = split_host_port(addr).ok_or("в ссылке нет порта, например :1080")?;
        host = h;
        port = p;
    }
    let kind = match kind.as_str() {
        "socks5" | "socks5h" | "socks" => Kind::Socks5,
        "http" => Kind::Http,
        "https" => return Err("прокси по HTTPS не поддерживается — используйте SOCKS5, HTTP или ссылку vless/vmess/trojan/ss".into()),
        "" => return Err("выберите тип сервера".into()),
        other => return Err(format!("тип «{other}» не поддерживается — подходят socks5, http, vless, vmess, trojan и ss")),
    };
    let host = host.trim_matches(['[', ']']).to_string();
    if host.is_empty() || host.contains(char::is_whitespace) || host.len() > 253 {
        return Err("укажите адрес сервера".into());
    }
    let port: u16 = port.parse().ok().filter(|p| *p > 0).ok_or("порт — число от 1 до 65535")?;
    if username.len() > 255 || password.len() > 255 {
        return Err("логин и пароль — не длиннее 255 символов".into());
    }
    let name = new.name.trim();
    let name = if name.is_empty() { format!("{host}:{port}") } else { name.chars().take(40).collect() };
    Ok(Server { id: 0, name, kind, host, port, username, password, ..Default::default() })
}

fn split_host_port(s: &str) -> Option<(String, String)> {
    if let Some(rest) = s.strip_prefix('[') {
        let (h, p) = rest.split_once("]:")?;
        return Some((h.to_string(), p.to_string()));
    }
    let (h, p) = s.rsplit_once(':')?;
    Some((h.to_string(), p.to_string()))
}


// ---------------------------------------------------------------------------
// Состояние для интерфейса
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Status {
    Off,
    Connecting,
    On { ip: String, country: String, flag: String },
    Error { message: String },
}

/// Что видит панель: состояние, имя сервера, есть ли вообще серверы.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct View {
    pub status: Status,
    pub server: String,
    pub servers: Vec<ServerView>,
    pub subscriptions: Vec<SubscriptionView>,
    pub active: Option<u64>,
    pub supported: bool,
    /// Есть ли рядом ядро Xray для VLESS, VMess, Trojan и Shadowsocks.
    pub xray: bool,
    /// Случайный идентификатор этой копии Druid: его видит провайдер подписки (HWID).
    pub device: &'static str,
}

// ---------------------------------------------------------------------------
// Ретранслятор
// ---------------------------------------------------------------------------

struct Relay {
    addr: SocketAddr,
    /// (поколение соединений, номер маршрута от приложения, сервер).
    route: RwLock<(u64, u64, Option<Arc<Server>>)>,
    conns: Mutex<HashMap<u64, (u64, TcpStream)>>,
    next_conn: AtomicU64,
    sent: AtomicU64,
    received: AtomicU64,
}

static RELAY: OnceLock<Option<Relay>> = OnceLock::new();
/// Сколько соединений открыто сейчас.
static ACTIVE: AtomicUsize = AtomicUsize::new(0);
/// Умеет ли система сказать, чей процесс подключился (проверено при запуске).
static OWNER_CHECK: AtomicBool = AtomicBool::new(false);
/// Идёт ли сейчас трафик через сервер VPN.
static VPN_ON: AtomicBool = AtomicBool::new(false);

fn relay() -> Option<&'static Relay> {
    RELAY.get().and_then(|r| r.as_ref())
}

/// Запустить ретранслятор. Вызывается один раз при старте, до создания вкладок.
pub fn start() {
    RELAY.get_or_init(|| {
        let listener = match TcpListener::bind("127.0.0.1:0") {
            Ok(l) => l,
            Err(e) => {
                eprintln!("druid: VPN недоступен — не удалось открыть порт ({e})");
                return None;
            }
        };
        let addr = listener.local_addr().ok()?;
        OWNER_CHECK.store(owner::self_test(&listener, addr), Ordering::Relaxed);
        thread::Builder::new()
            .name("druid-relay".into())
            .spawn(move || {
                for client in listener.incoming().flatten() {
                    // Лимит: лишние соединения закрываются сразу, браузер повторит их позже.
                    if ACTIVE.load(Ordering::Relaxed) >= MAX_CONNECTIONS {
                        continue;
                    }
                    ACTIVE.fetch_add(1, Ordering::Relaxed);
                    let spawned = thread::Builder::new().name("druid-relay-conn".into()).spawn(move || {
                        if let Some(r) = relay() {
                            let _ = r.serve(client);
                        }
                        ACTIVE.fetch_sub(1, Ordering::Relaxed);
                    });
                    if spawned.is_err() {
                        ACTIVE.fetch_sub(1, Ordering::Relaxed);
                    }
                }
            })
            .ok()?;
        Some(Relay {
            addr,
            route: RwLock::new((0, 0, None)),
            conns: Mutex::new(HashMap::new()),
            next_conn: AtomicU64::new(1),
            sent: AtomicU64::new(0),
            received: AtomicU64::new(0),
        })
    });
}

/// Адрес ретранслятора для страниц и HTTP-клиента ядра.
pub fn relay_addr() -> Option<SocketAddr> {
    relay().map(|r| r.addr)
}

/// Работает ли VPN в этой сборке и системе. Если нет — его нельзя включить:
/// иначе кнопка показывала бы «Включён», а страницы шли бы напрямую.
pub fn supported() -> bool {
    relay().is_some() && platform_supported()
}

/// macOS: прокси для страниц WebKit принимает только с macOS 14,
/// и нужен переключатель WebRTC, чтобы не было утечки IP.
#[cfg(target_os = "macos")]
fn platform_supported() -> bool {
    static OK: OnceLock<bool> = OnceLock::new();
    *OK.get_or_init(|| {
        let major = macos_version().split('.').next().and_then(|m| m.parse::<u32>().ok()).unwrap_or(0);
        let webrtc_switch = objc2::runtime::AnyClass::get(c"WKPreferences")
            .is_some_and(|c| c.responds_to(objc2::sel!(_setPeerConnectionEnabled:)));
        major >= 14 && webrtc_switch
    })
}

#[cfg(target_os = "macos")]
pub fn macos_version() -> String {
    let mut buf = [0u8; 32];
    let mut len = buf.len();
    let ok = unsafe {
        libc::sysctlbyname(c"kern.osproductversion".as_ptr(), buf.as_mut_ptr().cast(), &mut len, std::ptr::null_mut(), 0)
    } == 0;
    if !ok {
        return String::new();
    }
    String::from_utf8_lossy(&buf[..len]).trim_end_matches('\0').to_string()
}

#[cfg(not(target_os = "macos"))]
fn platform_supported() -> bool {
    true
}

/// Включён ли сейчас VPN (трафик идёт через сервер).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn is_on() -> bool {
    VPN_ON.load(Ordering::Relaxed)
}

/// Разрешить странице WebRTC только при выключенном VPN.
/// Действует на документы, загруженные после вызова, — поэтому страницы затем перезагружаются.
///
/// macOS: WebRTC выключается настройкой WebKit целиком, во всех фреймах.
/// Windows: WebView2 запускается с запретом UDP мимо прокси (см. `with_relay`).
/// Linux: WebKitGTK по умолчанию собирает страницы без WebRTC.
pub fn guard_webrtc(view: &wry::WebView) {
    #[cfg(target_os = "macos")]
    {
        use objc2::{msg_send, runtime::AnyObject, sel};
        use wry::WebViewExtMacOS;
        let enabled = !is_on();
        let webview = view.webview();
        unsafe {
            let config: *mut AnyObject = msg_send![&*webview, configuration];
            if config.is_null() {
                return;
            }
            let prefs: *mut AnyObject = msg_send![config, preferences];
            if prefs.is_null() {
                return;
            }
            let can: bool = msg_send![prefs, respondsToSelector: sel!(_setPeerConnectionEnabled:)];
            if can {
                let _: () = msg_send![prefs, _setPeerConnectionEnabled: enabled];
            }
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = view;
}

/// Прокси для новых страниц: всегда наш ретранслятор.
pub fn proxy_config() -> Option<wry::ProxyConfig> {
    let addr = relay_addr()?;
    Some(wry::ProxyConfig::Socks5(wry::ProxyEndpoint { host: addr.ip().to_string(), port: addr.port().to_string() }))
}

/// Подключить страницу к ретранслятору. Все веб-окна получают одинаковый прокси:
/// на Windows иначе WebView2 откажется создавать окна с разными настройками.
pub fn with_relay(builder: wry::WebViewBuilder<'_>) -> wry::WebViewBuilder<'_> {
    let Some(p) = proxy_config() else { return builder };
    #[cfg(windows)]
    {
        // Свои аргументы заменяют те, что wry собирает сам, поэтому повторяем его набор
        // и добавляем запрет WebRTC по UDP мимо прокси: так сайты не узнают настоящий IP.
        use wry::WebViewBuilderExtWindows;
        let addr = relay_addr().expect("ретранслятор запущен");
        let _ = p;
        builder.with_additional_browser_args(format!(
            "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection \
             --proxy-server=socks5://{addr} \
             --force-webrtc-ip-handling-policy=disable_non_proxied_udp"
        ))
    }
    #[cfg(not(windows))]
    builder.with_proxy_config(p)
}

/// Маршрут, по которому никуда не попасть (Xray не запустился): соединения сразу
/// отказывают, а не уходят напрямую. Порт 0 соединений не принимает.
pub fn blocked() -> Server {
    Server { name: "blocked".into(), host: "127.0.0.1".into(), port: 0, ..Default::default() }
}

/// Маршрут «подождите»: пока запускается Xray, новые соединения ждут его, а не падают
/// и не уходят напрямую.
pub fn pending() -> Server {
    Server { name: "pending".into(), host: "127.0.0.1".into(), port: 0, ..Default::default() }
}

fn is_pending(server: &Server) -> bool {
    server.port == 0 && server.name == "pending"
}

/// Сколько соединение ждёт запуска Xray.
const PENDING_WAIT: Duration = Duration::from_secs(15);

/// Сменить маршрут. Открытые соединения рвутся, чтобы ни одно не осталось на старом пути.
/// `seq` — номер изменения в приложении: запоздавший маршрут (например, Xray долго запускался,
/// а VPN уже выключили) не применяется. Возвращает, применён ли маршрут.
pub fn set_route(seq: u64, server: Option<Server>) -> bool {
    let Some(r) = relay() else { return false };
    let generation = {
        let mut route = r.route.write().unwrap_or_else(|e| e.into_inner());
        if seq < route.1 {
            return false;
        }
        route.1 = seq;
        VPN_ON.store(server.is_some(), Ordering::Relaxed);
        if route.2.as_deref() == server.as_ref() {
            return true;
        }
        route.0 += 1;
        route.2 = server.map(Arc::new);
        route.0
    };
    let conns = r.conns.lock().unwrap_or_else(|e| e.into_inner());
    for (g, stream) in conns.values() {
        if *g != generation {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }
    true
}

/// Сколько байт прошло через VPN: (отправлено, получено).
pub fn traffic() -> (u64, u64) {
    relay().map(|r| (r.sent.load(Ordering::Relaxed), r.received.load(Ordering::Relaxed))).unwrap_or((0, 0))
}

impl Relay {
    fn serve(&'static self, mut client: TcpStream) -> io::Result<()> {
        client.set_read_timeout(Some(HANDSHAKE_TIMEOUT))?;
        client.set_nodelay(true)?;

        // Приветствие SOCKS5: страницам вход не нужен.
        let mut head = [0u8; 2];
        client.read_exact(&mut head)?;
        if head[0] != 5 {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "не SOCKS5"));
        }
        let mut methods = vec![0u8; head[1] as usize];
        client.read_exact(&mut methods)?;
        client.write_all(&[5, 0])?;

        // Запрос: только CONNECT.
        let mut req = [0u8; 4];
        client.read_exact(&mut req)?;
        let host = read_address(&mut client, req[3])?;
        let mut port = [0u8; 2];
        client.read_exact(&mut port)?;
        let port = u16::from_be_bytes(port);
        if req[1] != 1 {
            reply(&mut client, 7)?;
            return Ok(());
        }

        let (mut generation, _, mut server) = self.route.read().unwrap_or_else(|e| e.into_inner()).clone();
        let started = std::time::Instant::now();
        while server.as_deref().is_some_and(is_pending) && !is_local(&host) {
            if started.elapsed() > PENDING_WAIT {
                reply(&mut client, 1)?;
                return Ok(());
            }
            thread::sleep(Duration::from_millis(40));
            (generation, _, server) = self.route.read().unwrap_or_else(|e| e.into_inner()).clone();
        }
        let via = server.filter(|_| !is_local(&host));
        // Через сервер — только программы этого пользователя: иначе любой на компьютере
        // мог бы ходить в интернет через ваш VPN с вашим логином.
        if via.is_some() && OWNER_CHECK.load(Ordering::Relaxed) {
            let ours = client.peer_addr().ok().and_then(|p| owner::same_user(p.port(), self.addr.port()));
            if ours != Some(true) {
                reply(&mut client, 2)?;
                return Ok(());
            }
        }
        let upstream = match &via {
            None => connect_direct(&host, port),
            Some(s) => connect_via(s, &host, port),
        };
        let upstream = match upstream {
            Ok(s) => s,
            Err(e) => {
                reply(&mut client, error_code(&e))?;
                return Ok(());
            }
        };
        reply(&mut client, 0)?;
        client.set_read_timeout(None)?;
        upstream.set_nodelay(true)?;

        let id = self.next_conn.fetch_add(1, Ordering::Relaxed);
        if let Ok(clone) = client.try_clone() {
            self.conns.lock().unwrap_or_else(|e| e.into_inner()).insert(id, (generation, clone));
        }
        // Маршрут успел смениться, пока мы подключались, — не пропускаем это соединение.
        if self.route.read().unwrap_or_else(|e| e.into_inner()).0 != generation {
            let _ = client.shutdown(Shutdown::Both);
        } else {
            let counted = via.is_some();
            pump(client, upstream, counted.then_some(self));
        }
        self.conns.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
        Ok(())
    }
}

fn read_address(s: &mut TcpStream, atyp: u8) -> io::Result<String> {
    match atyp {
        1 => {
            let mut b = [0u8; 4];
            s.read_exact(&mut b)?;
            Ok(IpAddr::from(b).to_string())
        }
        3 => {
            let mut len = [0u8; 1];
            s.read_exact(&mut len)?;
            let mut name = vec![0u8; len[0] as usize];
            s.read_exact(&mut name)?;
            String::from_utf8(name).map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "плохое имя"))
        }
        4 => {
            let mut b = [0u8; 16];
            s.read_exact(&mut b)?;
            Ok(IpAddr::from(b).to_string())
        }
        _ => Err(io::Error::new(io::ErrorKind::InvalidData, "неизвестный тип адреса")),
    }
}

fn reply(s: &mut TcpStream, code: u8) -> io::Result<()> {
    s.write_all(&[5, code, 0, 1, 0, 0, 0, 0, 0, 0])
}

fn error_code(e: &io::Error) -> u8 {
    match e.kind() {
        io::ErrorKind::ConnectionRefused => 5,
        io::ErrorKind::TimedOut => 4,
        io::ErrorKind::PermissionDenied => 2,
        _ => 1,
    }
}

/// Адреса этого компьютера и локальной сети всегда идут напрямую.
pub fn is_local(host: &str) -> bool {
    let h = host.trim_matches(['[', ']']).to_lowercase();
    if h == "localhost" || h.ends_with(".localhost") || h.ends_with(".local") {
        return true;
    }
    match h.parse::<IpAddr>() {
        Ok(IpAddr::V4(ip)) => ip.is_loopback() || ip.is_private() || ip.is_link_local() || ip.is_unspecified(),
        Ok(IpAddr::V6(ip)) => ip.is_loopback() || ip.is_unspecified() || (ip.segments()[0] & 0xfe00) == 0xfc00 || (ip.segments()[0] & 0xffc0) == 0xfe80,
        Err(_) => false,
    }
}

fn connect_direct(host: &str, port: u16) -> io::Result<TcpStream> {
    let mut last = io::Error::new(io::ErrorKind::NotFound, "адрес не найден");
    for addr in (host, port).to_socket_addrs()? {
        match TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT) {
            Ok(s) => return Ok(s),
            Err(e) => last = e,
        }
    }
    Err(last)
}

fn connect_via(server: &Server, host: &str, port: u16) -> io::Result<TcpStream> {
    let mut s = connect_direct(&server.host, server.port)?;
    s.set_read_timeout(Some(HANDSHAKE_TIMEOUT))?;
    s.set_write_timeout(Some(HANDSHAKE_TIMEOUT))?;
    match server.kind {
        Kind::Socks5 => socks5_handshake(&mut s, server, host, port)?,
        Kind::Http => http_connect(&mut s, server, host, port)?,
        // Такие серверы ретранслятор видит только через локальный вход Xray.
        _ => return Err(proto_err("этот сервер работает только через Xray")),
    }
    s.set_read_timeout(None)?;
    s.set_write_timeout(None)?;
    Ok(s)
}

fn proto_err(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::Other, msg.to_string())
}

fn socks5_handshake(s: &mut TcpStream, server: &Server, host: &str, port: u16) -> io::Result<()> {
    let with_auth = !server.username.is_empty();
    s.write_all(if with_auth { &[5, 2, 0, 2] } else { &[5, 1, 0] })?;
    let mut m = [0u8; 2];
    s.read_exact(&mut m)?;
    if m[0] != 5 {
        return Err(proto_err("сервер ответил не по протоколу SOCKS5"));
    }
    match m[1] {
        0 => {}
        2 => {
            let (u, p) = (server.username.as_bytes(), server.password.as_bytes());
            let mut auth = vec![1, u.len() as u8];
            auth.extend_from_slice(u);
            auth.push(p.len() as u8);
            auth.extend_from_slice(p);
            s.write_all(&auth)?;
            let mut r = [0u8; 2];
            s.read_exact(&mut r)?;
            if r[1] != 0 {
                return Err(io::Error::new(io::ErrorKind::PermissionDenied, "сервер не принял логин или пароль"));
            }
        }
        _ => return Err(io::Error::new(io::ErrorKind::PermissionDenied, "серверу нужен логин и пароль")),
    }
    let mut req = vec![5, 1, 0];
    match host.parse::<IpAddr>() {
        Ok(IpAddr::V4(ip)) => {
            req.push(1);
            req.extend_from_slice(&ip.octets());
        }
        Ok(IpAddr::V6(ip)) => {
            req.push(4);
            req.extend_from_slice(&ip.octets());
        }
        Err(_) => {
            let name = host.as_bytes();
            if name.len() > 255 {
                return Err(proto_err("слишком длинное имя сайта"));
            }
            req.push(3);
            req.push(name.len() as u8);
            req.extend_from_slice(name);
        }
    }
    req.extend_from_slice(&port.to_be_bytes());
    s.write_all(&req)?;
    let mut r = [0u8; 4];
    s.read_exact(&mut r)?;
    if r[1] != 0 {
        return Err(match r[1] {
            2 => io::Error::new(io::ErrorKind::PermissionDenied, "сервер запретил это соединение"),
            4 | 3 => io::Error::new(io::ErrorKind::TimedOut, "сайт недоступен через VPN"),
            5 => io::Error::new(io::ErrorKind::ConnectionRefused, "сайт отказал в соединении"),
            _ => proto_err("сервер не смог открыть соединение"),
        });
    }
    // Пропускаем адрес, который вернул сервер.
    let skip = match r[3] {
        1 => 4,
        4 => 16,
        3 => {
            let mut l = [0u8; 1];
            s.read_exact(&mut l)?;
            l[0] as usize
        }
        _ => return Err(proto_err("сервер ответил не по протоколу SOCKS5")),
    };
    let mut rest = vec![0u8; skip + 2];
    s.read_exact(&mut rest)
}

fn http_connect(s: &mut TcpStream, server: &Server, host: &str, port: u16) -> io::Result<()> {
    let target = if host.contains(':') { format!("[{host}]:{port}") } else { format!("{host}:{port}") };
    let mut req = format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n");
    if !server.username.is_empty() {
        let creds = base64_encode(format!("{}:{}", server.username, server.password).as_bytes());
        req.push_str(&format!("Proxy-Authorization: Basic {creds}\r\n"));
    }
    req.push_str("\r\n");
    s.write_all(req.as_bytes())?;
    // Читаем заголовки ответа по байту, чтобы не съесть начало данных сайта.
    let mut head = Vec::new();
    let mut b = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if head.len() > 8192 || s.read(&mut b)? == 0 {
            return Err(proto_err("сервер ответил не по протоколу HTTP"));
        }
        head.push(b[0]);
    }
    let line = String::from_utf8_lossy(&head);
    let code = line.split_whitespace().nth(1).unwrap_or("");
    match code {
        "200" => Ok(()),
        "407" => Err(io::Error::new(io::ErrorKind::PermissionDenied, "сервер не принял логин или пароль")),
        "403" => Err(io::Error::new(io::ErrorKind::PermissionDenied, "сервер запретил это соединение")),
        _ => Err(proto_err(&format!("сервер ответил «{}»", line.lines().next().unwrap_or("").trim()))),
    }
}

pub fn base64_encode(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let n = (chunk[0] as u32) << 16 | (*chunk.get(1).unwrap_or(&0) as u32) << 8 | *chunk.get(2).unwrap_or(&0) as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

/// Перекачка данных в обе стороны, пока одна из сторон не закроется.
fn pump(client: TcpStream, upstream: TcpStream, count: Option<&'static Relay>) {
    let (Ok(c2), Ok(u2)) = (client.try_clone(), upstream.try_clone()) else { return };
    let up = thread::spawn(move || copy(client, u2, count.map(|r| &r.sent)));
    copy(upstream, c2, count.map(|r| &r.received));
    let _ = up.join();
}

fn copy(mut from: TcpStream, mut to: TcpStream, counter: Option<&'static AtomicU64>) {
    let mut buf = [0u8; 16 * 1024];
    loop {
        match from.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if to.write_all(&buf[..n]).is_err() {
                    break;
                }
                if let Some(c) = counter {
                    c.fetch_add(n as u64, Ordering::Relaxed);
                }
            }
        }
    }
    let _ = to.shutdown(Shutdown::Write);
    let _ = from.shutdown(Shutdown::Read);
}

// ---------------------------------------------------------------------------
// Проверка: какой IP видят сайты
// ---------------------------------------------------------------------------

/// Проверить сервер и узнать внешний IP. Сначала прямое рукопожатие с сервером —
/// чтобы назвать понятную причину, если что-то не так; потом запрос через VPN.
pub fn check(server: &Server) -> Status {
    if !supported() {
        return Status::Error { message: "VPN не работает в этой системе".into() };
    }
    if let Err(e) = connect_via(server, "ipwho.is", 443) {
        return Status::Error { message: describe_error(&e) };
    }
    let body = crate::net::agent()
        .get("https://ipwho.is/?fields=ip,country,flag,success")
        .call()
        .and_then(|mut r| r.body_mut().read_to_string());
    match body.ok().and_then(|b| serde_json::from_str::<serde_json::Value>(&b).ok()) {
        Some(v) if v["success"].as_bool() != Some(false) => Status::On {
            ip: v["ip"].as_str().unwrap_or("").to_string(),
            country: v["country"].as_str().unwrap_or("").to_string(),
            flag: v["flag"]["emoji"].as_str().unwrap_or("").to_string(),
        },
        // Сервис IP не ответил, но сам VPN работает.
        _ => Status::On { ip: String::new(), country: String::new(), flag: String::new() },
    }
}

fn describe_error(e: &io::Error) -> String {
    match e.kind() {
        io::ErrorKind::ConnectionRefused => "сервер VPN отказал в соединении — проверьте адрес и порт".into(),
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => "сервер VPN не отвечает".into(),
        io::ErrorKind::NotFound => "адрес сервера VPN не найден".into(),
        _ => e.to_string(),
    }
}

// ---------------------------------------------------------------------------
// Чьё соединение: только программы этого пользователя компьютера
// ---------------------------------------------------------------------------

mod owner {
    use std::net::{SocketAddr, TcpListener, TcpStream};

    /// Проверить на себе: найдём ли своё же соединение и признаем ли его своим.
    /// Если система ответила не так, как ждём, проверку не включаем, чтобы не сломать VPN.
    pub fn self_test(listener: &TcpListener, addr: SocketAddr) -> bool {
        let Ok(client) = TcpStream::connect(addr) else { return false };
        let ok = client.local_addr().is_ok_and(|local| same_user(local.port(), addr.port()) == Some(true));
        let _ = listener.accept();
        ok
    }

    /// Принадлежит ли соединение `127.0.0.1:peer_port → 127.0.0.1:relay_port` этому пользователю.
    /// `None` — система не ответила.
    #[cfg(target_os = "linux")]
    pub fn same_user(peer_port: u16, relay_port: u16) -> Option<bool> {
        use std::os::unix::fs::MetadataExt;
        let me = std::fs::metadata("/proc/self").ok()?.uid();
        let port = |s: &str| s.rsplit(':').next().and_then(|p| u16::from_str_radix(p, 16).ok());
        for file in ["/proc/net/tcp", "/proc/net/tcp6"] {
            let Ok(text) = std::fs::read_to_string(file) else { continue };
            for line in text.lines().skip(1) {
                let f: Vec<&str> = line.split_whitespace().collect();
                if f.len() > 7 && port(f[1]) == Some(peer_port) && port(f[2]) == Some(relay_port) {
                    return Some(f[7].parse::<u32>().ok()? == me);
                }
            }
        }
        None
    }

    /// macOS: таблица TCP-соединений из ядра (то же, что читает netstat).
    #[cfg(target_os = "macos")]
    pub fn same_user(peer_port: u16, relay_port: u16) -> Option<bool> {
        const XSO_SOCKET: u32 = 0x001;
        const XSO_INPCB: u32 = 0x010;
        const XINPGEN_LEN: usize = 24;
        // Смещения в struct xinpcb_n и struct xsocket_n (<netinet/in_pcb.h>, <sys/socketvar.h>).
        const INP_FPORT: usize = 16;
        const INP_LPORT: usize = 18;
        const SO_UID: usize = 64;

        let name = c"net.inet.tcp.pcblist_n";
        let mut len: libc::size_t = 0;
        if unsafe { libc::sysctlbyname(name.as_ptr(), std::ptr::null_mut(), &mut len, std::ptr::null_mut(), 0) } != 0 {
            return None;
        }
        len += len / 4 + 4096;
        let mut buf = vec![0u8; len];
        if unsafe { libc::sysctlbyname(name.as_ptr(), buf.as_mut_ptr().cast(), &mut len, std::ptr::null_mut(), 0) } != 0 {
            return None;
        }
        buf.truncate(len);
        let u32_at = |o: usize| buf.get(o..o + 4).map(|b| u32::from_ne_bytes([b[0], b[1], b[2], b[3]]));
        let port_at = |o: usize| buf.get(o..o + 2).map(|b| u16::from_be_bytes([b[0], b[1]]));
        let round = |n: usize| (n + 7) & !7;

        let me = unsafe { libc::getuid() };
        let mut pos = round(u32_at(0)? as usize);
        let mut ports = None;
        while pos + 8 <= buf.len() {
            let record = u32_at(pos)? as usize;
            if record <= XINPGEN_LEN {
                break;
            }
            match u32_at(pos + 4)? {
                XSO_INPCB => ports = Some((port_at(pos + INP_FPORT)?, port_at(pos + INP_LPORT)?)),
                XSO_SOCKET if ports == Some((relay_port, peer_port)) => return Some(u32_at(pos + SO_UID)? == me),
                _ => {}
            }
            pos += round(record);
        }
        None
    }

    /// Windows: владелец соединения из таблицы TCP; свой — если процесс в нашем сеансе входа.
    #[cfg(windows)]
    pub fn same_user(peer_port: u16, relay_port: u16) -> Option<bool> {
        use std::ffi::c_void;
        #[link(name = "iphlpapi")]
        unsafe extern "system" {
            fn GetExtendedTcpTable(table: *mut c_void, size: *mut u32, order: i32, af: u32, class: i32, reserved: u32) -> u32;
        }
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn ProcessIdToSessionId(pid: u32, session: *mut u32) -> i32;
            fn GetCurrentProcessId() -> u32;
        }
        const AF_INET: u32 = 2;
        const TCP_TABLE_OWNER_PID_CONNECTIONS: i32 = 4;
        const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
        // MIB_TCPROW_OWNER_PID: state, local addr, local port, remote addr, remote port, pid.
        const ROW: usize = 6;

        let mut size = 0u32;
        unsafe { GetExtendedTcpTable(std::ptr::null_mut(), &mut size, 0, AF_INET, TCP_TABLE_OWNER_PID_CONNECTIONS, 0) };
        for _ in 0..4 {
            let mut buf = vec![0u32; (size as usize).div_ceil(4) + 256];
            let mut got = (buf.len() * 4) as u32;
            let r = unsafe { GetExtendedTcpTable(buf.as_mut_ptr().cast(), &mut got, 0, AF_INET, TCP_TABLE_OWNER_PID_CONNECTIONS, 0) };
            if r == ERROR_INSUFFICIENT_BUFFER {
                size = got;
                continue;
            }
            if r != 0 {
                return None;
            }
            let count = buf[0] as usize;
            let rows = buf.get(1..1 + count * ROW)?;
            let port = |v: u32| u16::from_be(v as u16);
            let pid = rows.chunks_exact(ROW).find(|r| port(r[2]) == peer_port && port(r[4]) == relay_port)?[5];
            let (mut theirs, mut ours) = (0u32, 0u32);
            let ok = unsafe { ProcessIdToSessionId(pid, &mut theirs) != 0 && ProcessIdToSessionId(GetCurrentProcessId(), &mut ours) != 0 };
            return Some(ok && theirs == ours);
        }
        None
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    pub fn same_user(_peer_port: u16, _relay_port: u16) -> Option<bool> {
        None
    }
}

/// Тесты, которые меняют маршрут, и тесты, которые ходят в сеть через ретранслятор,
/// идут по очереди: смена маршрута обрывает открытые соединения.
#[cfg(test)]
pub static ROUTE_TEST: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;

    fn new(link: &str) -> NewServer {
        NewServer { link: link.into(), ..Default::default() }
    }

    #[test]
    fn parses_links() {
        let s = parse_server(&new("socks5://user:p%40ss@vpn.example.com:1080")).unwrap();
        assert_eq!((s.kind, s.host.as_str(), s.port, s.username.as_str(), s.password.as_str()), (Kind::Socks5, "vpn.example.com", 1080, "user", "p@ss"));
        let s = parse_server(&new("http://[2001:db8::1]:3128/")).unwrap();
        assert_eq!((s.kind, s.host.as_str(), s.port), (Kind::Http, "2001:db8::1", 3128));
        assert!(parse_server(&new("https://x:1")).is_err());
        assert!(parse_server(&new("socks5://host")).is_err());
        assert!(parse_server(&new("vless://abc")).is_err());
        let s = parse_server(&NewServer { kind: "socks5".into(), host: "1.2.3.4".into(), port: "1080".into(), ..Default::default() }).unwrap();
        assert_eq!(s.name, "1.2.3.4:1080");
    }

    #[test]
    fn local_addresses_bypass() {
        for h in ["localhost", "127.0.0.1", "192.168.1.5", "10.0.0.1", "::1", "printer.local", "app.localhost"] {
            assert!(is_local(h), "{h}");
        }
        for h in ["example.com", "8.8.8.8", "2001:db8::1"] {
            assert!(!is_local(h), "{h}");
        }
    }

    #[test]
    fn base64_matches_rfc() {
        assert_eq!(base64_encode(b"user:pass"), "dXNlcjpwYXNz");
        assert_eq!(base64_encode(b"a"), "YQ==");
        assert_eq!(base64_encode(b"ab"), "YWI=");
    }

    /// Ретранслятор → сервер SOCKS5 с паролем → «сайт». Всё на 127.0.0.1, но адрес сайта
    /// подаём как не локальный, чтобы проверить путь через сервер и блокировку при ошибке.
    #[test]
    fn recognises_own_connections() {
        // Должно работать на всех трёх системах, иначе проверка владельца молча выключится.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        if cfg!(any(target_os = "linux", target_os = "macos", windows)) {
            assert!(owner::self_test(&listener, addr));
        }
        assert_eq!(owner::same_user(1, addr.port()), None);
    }

    #[test]
    fn relays_through_socks_with_auth() {
        let _route = ROUTE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        // «Сайт»: отвечает эхом.
        let site = TcpListener::bind("127.0.0.1:0").unwrap();
        let site_port = site.local_addr().unwrap().port();
        thread::spawn(move || {
            for mut c in site.incoming().flatten() {
                thread::spawn(move || {
                    let mut buf = [0u8; 64];
                    while let Ok(n) = c.read(&mut buf) {
                        if n == 0 || c.write_all(&buf[..n]).is_err() {
                            break;
                        }
                    }
                });
            }
        });
        // Сервер VPN: SOCKS5 с логином user/secret; имя «site.test» ведёт на наш «сайт».
        let vpn = TcpListener::bind("127.0.0.1:0").unwrap();
        let vpn_port = vpn.local_addr().unwrap().port();
        thread::spawn(move || {
            for mut c in vpn.incoming().flatten() {
                thread::spawn(move || {
                    let mut b = [0u8; 2];
                    c.read_exact(&mut b).unwrap();
                    let mut m = vec![0u8; b[1] as usize];
                    c.read_exact(&mut m).unwrap();
                    c.write_all(&[5, 2]).unwrap();
                    let mut v = [0u8; 2];
                    c.read_exact(&mut v).unwrap();
                    let mut u = vec![0u8; v[1] as usize];
                    c.read_exact(&mut u).unwrap();
                    let mut pl = [0u8; 1];
                    c.read_exact(&mut pl).unwrap();
                    let mut p = vec![0u8; pl[0] as usize];
                    c.read_exact(&mut p).unwrap();
                    let ok = u == b"user" && p == b"secret";
                    c.write_all(&[1, if ok { 0 } else { 1 }]).unwrap();
                    if !ok {
                        return;
                    }
                    let mut r = [0u8; 5];
                    c.read_exact(&mut r).unwrap();
                    let mut name = vec![0u8; r[4] as usize + 2];
                    c.read_exact(&mut name).unwrap();
                    assert_eq!(&name[..r[4] as usize], b"site.test");
                    let up = TcpStream::connect(("127.0.0.1", site_port)).unwrap();
                    c.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0]).unwrap();
                    let (c2, u2) = (c.try_clone().unwrap(), up.try_clone().unwrap());
                    thread::spawn(move || copy(c2, u2, None));
                    copy(up, c, None);
                });
            }
        });

        start();
        let relay_addr = relay_addr().unwrap();
        let ask = |text: &[u8]| -> io::Result<Vec<u8>> {
            let mut s = TcpStream::connect(relay_addr)?;
            s.set_read_timeout(Some(Duration::from_secs(5)))?;
            s.write_all(&[5, 1, 0])?;
            let mut b = [0u8; 2];
            s.read_exact(&mut b)?;
            let mut req = vec![5, 1, 0, 3, 9];
            req.extend_from_slice(b"site.test");
            req.extend_from_slice(&443u16.to_be_bytes());
            s.write_all(&req)?;
            let mut r = [0u8; 10];
            s.read_exact(&mut r)?;
            if r[1] != 0 {
                return Err(io::Error::other(format!("код {}", r[1])));
            }
            s.write_all(text)?;
            let mut out = vec![0u8; text.len()];
            s.read_exact(&mut out)?;
            Ok(out)
        };

        let server = |password: &str| Server {
            id: 1,
            name: "test".into(),
            kind: Kind::Socks5,
            host: "127.0.0.1".into(),
            port: vpn_port,
            username: "user".into(),
            password: password.into(),
            ..Default::default()
        };
        set_route(1, Some(server("secret")));
        assert_eq!(ask(b"hello").unwrap(), b"hello");
        assert!(traffic().0 >= 5);

        // Неверный пароль: соединение обрывается, а не идёт в обход.
        set_route(2, Some(server("wrong")));
        assert!(ask(b"leak?").is_err());

        // Выключили VPN: «site.test» не существует в DNS — напрямую не открыть.
        set_route(3, None);
        assert!(ask(b"x").is_err());

        // Запоздавший маршрут не применяется: VPN остаётся выключенным.
        assert!(!set_route(2, Some(server("secret"))));
        assert!(ask(b"x").is_err());
    }
}
