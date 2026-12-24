//! Встроенные ресурсы: HTML-оболочка, внутренние страницы, списки.

const CHROME_HTML: &str = include_str!("../assets/chrome.html");
pub const THEME_CSS: &str = include_str!("../assets/theme.css");
pub const INTERNAL_CSS: &str = include_str!("../assets/internal.css");
pub const BLOCKLIST: &str = include_str!("../assets/blocklist.txt");
pub const COSMETIC_CSS: &str = include_str!("../assets/cosmetic.css");

/// The trusted shared palette is embedded in the native chrome at startup.
pub fn chrome_html() -> String {
    CHROME_HTML.replace("/*LOW_THEME*/", THEME_CSS)
}
