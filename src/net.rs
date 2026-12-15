//! HTTP-клиент ядра. TLS берётся из системы (Security.framework, SChannel, OpenSSL),
//! чтобы не тащить в бинарник свою криптографию.

use std::{sync::OnceLock, time::Duration};

use ureq::{
    Agent,
    tls::{TlsConfig, TlsProvider},
};

pub fn agent() -> &'static Agent {
    static AGENT: OnceLock<Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        // Запросы ядра (ИИ, погода, подсказки, обновления) идут тем же путём, что и страницы:
        // при включённом VPN — через него.
        let proxy = crate::vpn::relay_addr().and_then(|a| ureq::Proxy::new(&format!("socks5h://{a}")).ok());
        Agent::config_builder()
            .proxy(proxy)
            .tls_config(TlsConfig::builder().provider(TlsProvider::NativeTls).build())
            .timeout_global(Some(Duration::from_secs(20)))
            .user_agent(concat!("Druid/", env!("CARGO_PKG_VERSION")))
            .build()
            .new_agent()
    })
}
