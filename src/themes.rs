//! Шесть тем оформления и цвет акцента. Из выбранной темы собирается `theme.css`,
//! который подключают все встроенные страницы: панель, новая вкладка, ИИ-панель, настройки.

use serde::Serialize;

#[derive(Clone, Copy, Serialize)]
pub struct Theme {
    pub id: &'static str,
    pub name: &'static str,
    pub dark: bool,
    pub bg: &'static str,
    pub strip: &'static str,
    pub surface: &'static str,
    pub hover: &'static str,
    pub popup: &'static str,
    pub border: &'static str,
    pub text: &'static str,
    pub muted: &'static str,
    pub accent: &'static str,
}

pub const THEMES: [Theme; 6] = [
    Theme {
        id: "graphite", name: "Графит", dark: true,
        bg: "#121318", strip: "#0b0c10", surface: "#1b1c23", hover: "#24262f", popup: "#17181e",
        border: "#2a2c36", text: "#e8e9ee", muted: "#8a8d99", accent: "#7c8cff",
    },
    Theme {
        id: "midnight", name: "Полночь", dark: true,
        bg: "#0d1220", strip: "#080c17", surface: "#151c2e", hover: "#1d2640", popup: "#121a2b",
        border: "#232c45", text: "#e6ebf5", muted: "#8792ab", accent: "#5aa9ff",
    },
    Theme {
        id: "moss", name: "Мох", dark: true,
        bg: "#0f1512", strip: "#0a0f0c", surface: "#17201b", hover: "#1f2b24", popup: "#141c18",
        border: "#243128", text: "#e3ece6", muted: "#869a8d", accent: "#5fd38d",
    },
    Theme {
        id: "plum", name: "Слива", dark: true,
        bg: "#17111a", strip: "#100b12", surface: "#211826", hover: "#2b2031", popup: "#1c1520",
        border: "#33263a", text: "#eee6f1", muted: "#9c8ca3", accent: "#d98cff",
    },
    Theme {
        id: "sand", name: "Песок", dark: false,
        bg: "#f6f1e8", strip: "#ebe4d6", surface: "#ece5d8", hover: "#e2d9c8", popup: "#fbf8f2",
        border: "#d9cfbc", text: "#2b261f", muted: "#7d7466", accent: "#c26a2e",
    },
    Theme {
        id: "snow", name: "Снег", dark: false,
        bg: "#ffffff", strip: "#f1f2f5", surface: "#f1f2f5", hover: "#e7e9ee", popup: "#ffffff",
        border: "#dfe2e8", text: "#1d1f24", muted: "#6b7080", accent: "#4f5bd5",
    },
];

pub fn find(id: &str) -> &'static Theme {
    THEMES.iter().find(|t| t.id == id).unwrap_or(&THEMES[0])
}

/// `#rrggbb` → (r, g, b).
fn parse_hex(hex: &str) -> Option<(u8, u8, u8)> {
    let hex = hex.strip_prefix('#')?;
    if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let n = u32::from_str_radix(hex, 16).ok()?;
    Some(((n >> 16) as u8, (n >> 8) as u8, n as u8))
}

pub fn is_valid_color(hex: &str) -> bool {
    parse_hex(hex).is_some()
}

/// Цвет текста поверх акцента: тёмный на светлом акценте, белый на тёмном.
fn text_on(hex: &str) -> &'static str {
    let Some((r, g, b)) = parse_hex(hex) else { return "#ffffff" };
    let lum = 0.2126 * r as f64 + 0.7152 * g as f64 + 0.0722 * b as f64;
    if lum > 150.0 { "#0b0c10" } else { "#ffffff" }
}

/// Таблица CSS-переменных для темы и акцента (`accent` пустой — акцент темы).
pub fn css(theme_id: &str, accent: &str) -> String {
    let t = find(theme_id);
    let accent = if is_valid_color(accent) { accent } else { t.accent };
    let (r, g, b) = parse_hex(accent).unwrap_or((124, 140, 255));
    format!(
        ":root {{\n  color-scheme: {scheme};\n  --bg: {bg};\n  --strip: {strip};\n  --surface: {surface};\n  \
--surface-hover: {hover};\n  --popup: {popup};\n  --border: {border};\n  --text: {text};\n  --muted: {muted};\n  \
--accent: {accent};\n  --accent-soft: rgba({r}, {g}, {b}, .14);\n  --accent-text: {accent_text};\n  \
--shadow: {shadow};\n}}\n",
        scheme = if t.dark { "dark" } else { "light" },
        bg = t.bg,
        strip = t.strip,
        surface = t.surface,
        hover = t.hover,
        popup = t.popup,
        border = t.border,
        text = t.text,
        muted = t.muted,
        accent_text = text_on(accent),
        shadow = if t.dark { "rgba(0, 0, 0, .45)" } else { "rgba(40, 30, 20, .16)" },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Печатает CSS темы: `DRUID_THEME=moss cargo test print_theme -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn print_theme() {
        let id = std::env::var("DRUID_THEME").unwrap_or_else(|_| "graphite".into());
        println!("{}", css(&id, ""));
    }

    #[test]
    fn six_unique_themes() {
        let mut ids: Vec<_> = THEMES.iter().map(|t| t.id).collect();
        ids.dedup();
        assert_eq!(ids.len(), 6);
        assert_eq!(find("nope").id, "graphite");
    }

    #[test]
    fn accent_override_and_contrast() {
        let c = css("moss", "#ffd400");
        assert!(c.contains("--accent: #ffd400") && c.contains("--accent-text: #0b0c10"));
        let c = css("moss", "javascript:alert(1)");
        assert!(c.contains("--accent: #5fd38d"));
        assert!(css("snow", "").contains("color-scheme: light"));
    }
}
