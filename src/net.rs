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

/// Веб-окно для сайтов: называет себя обычным браузером на движке системы.
///
/// WKWebView сам не сообщает версию Safari, и Google считает такое окно роботом: вместо YouTube
/// показывает проверку «необычный трафик», а вход в аккаунт не пускает. WebView2 и WebKitGTK
/// уже представляются полностью, их строка не меняется.
pub fn as_browser(builder: wry::WebViewBuilder<'_>) -> wry::WebViewBuilder<'_> {
    #[cfg(target_os = "macos")]
    {
        builder.with_user_agent(safari_user_agent(&crate::vpn::macos_version()))
    }
    #[cfg(not(target_os = "macos"))]
    builder
}

/// Строка Safari, который идёт с этой macOS: у них общий WebKit.
#[cfg(target_os = "macos")]
fn safari_user_agent(macos: &str) -> String {
    let mut parts = macos.split('.').map(|p| p.parse::<u32>().unwrap_or(0));
    let (major, minor) = (parts.next().unwrap_or(0), parts.next().unwrap_or(0));
    // С macOS 26 номера совпадают, раньше Safari был на три впереди (macOS 15 — Safari 18).
    let safari = match major {
        0..=12 => "16.0".to_string(),
        13..=25 => format!("{}.{minor}", major + 3),
        _ => format!("{major}.{minor}"),
    };
    format!(
        "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/{safari} Safari/605.1.15"
    )
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn safari_version_follows_macos() {
        assert!(safari_user_agent("26.6.2").ends_with("(KHTML, like Gecko) Version/26.6 Safari/605.1.15"));
        assert!(safari_user_agent("15.3").contains("Version/18.3 "));
        assert!(safari_user_agent("14.0").contains("Version/17.0 "));
        assert!(safari_user_agent("").contains("Version/16.0 "));
    }
}
