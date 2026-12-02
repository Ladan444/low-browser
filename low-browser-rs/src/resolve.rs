//! Разбор пользовательского ввода: URL, домен, поисковый запрос или /команда.
//! Ядро сознательно чистое — без файловой системы и webview, покрыто тестами.

use url::Url;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SearchEngine {
    DuckDuckGo,
    Google,
    Brave,
}

impl SearchEngine {
    pub fn from_id(id: &str) -> Self {
        match id {
            "google" => Self::Google,
            "brave" => Self::Brave,
            _ => Self::DuckDuckGo,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::DuckDuckGo => "duckduckgo",
            Self::Google => "google",
            Self::Brave => "brave",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::DuckDuckGo => "DuckDuckGo",
            Self::Google => "Google",
            Self::Brave => "Brave Search",
        }
    }

    pub fn query_url(self, query: &str) -> String {
        let q = percent_encode(query);
        match self {
            Self::DuckDuckGo => format!("https://duckduckgo.com/?q={q}"),
            Self::Google => format!("https://www.google.com/search?q={q}"),
            Self::Brave => format!("https://search.brave.com/search?q={q}"),
        }
    }
}

pub enum Resolved {
    /// Открыть этот адрес в текущей вкладке.
    Url(String),
    /// Пользователь ввёл /команду (без ведущего слэша, с аргументами).
    Command(String),
}

/// Разбор строки адресной строки. `None` — пустой ввод.
pub fn resolve_input(raw: &str, engine: &SearchEngine, _homepage: &str) -> Option<Resolved> {
    let input = raw.trim();
    if input.is_empty() {
        return None;
    }
    if let Some(rest) = input.strip_prefix('/') {
        let cmd = rest.trim();
        if cmd.is_empty() {
            return None;
        }
        return Some(Resolved::Command(cmd.to_string()));
    }
    let lower = input.to_ascii_lowercase();
    if lower.starts_with("low://") {
        return Some(Resolved::Url(normalize_internal(&lower)));
    }
    if input.len() < 2 * 1024 // защита от случайной вставки романа
        && (lower.starts_with("http://") || lower.starts_with("https://"))
    {
        return match Url::parse(input) {
            Ok(valid) => Some(Resolved::Url(valid.to_string())),
            Err(_) => Some(Resolved::Url(engine.query_url(input))),
        };
    }
    if looks_like_host(input) {
        return Some(Resolved::Url(format!("https://{input}")));
    }
    Some(Resolved::Url(engine.query_url(input)))
}

/// Нормализация внутренних адресов low://… с защитой от неизвестных путей.
pub fn normalize_internal(raw: &str) -> String {
    const KNOWN: &[&str] = &[
        "home", "about", "help", "keys", "settings", "bookmarks", "history",
    ];
    let path = raw
        .trim_start_matches("low://")
        .trim_matches('/')
        .to_ascii_lowercase();
    if KNOWN.contains(&path.as_str()) {
        format!("low://{path}")
    } else {
        "low://404".to_string()
    }
}

fn looks_like_host(s: &str) -> bool {
    let candidate = s.split(['/', '?', '#']).next().unwrap_or("");
    let host = candidate.split(':').next().unwrap_or("");
    if host.is_empty() || host.len() > 253 {
        return false;
    }
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    host.contains('.')
        && !host.starts_with('.')
        && !host.ends_with('.')
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
}

/// Процентное кодирование для query-параметра (RFC 3986, unreserved).
pub fn percent_encode(s: &str) -> String {
    const UNRESERVED: &[u8] =
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_.~";
    let mut out = String::with_capacity(s.len() + 8);
    for byte in s.as_bytes() {
        if UNRESERVED.contains(byte) {
            out.push(*byte as char);
        } else {
            out.push('%');
            out.push(char::from_digit((*byte >> 4) as u32, 16).unwrap_or('0').to_ascii_uppercase());
            out.push(char::from_digit((*byte & 0xf) as u32, 16).unwrap_or('0').to_ascii_uppercase());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_internal_and_unknown_pages() {
        let e = SearchEngine::DuckDuckGo;
        match resolve_input("low://ABOUT", &e, "low://home") {
            Some(Resolved::Url(u)) => assert_eq!(u, "low://about"),
            _ => panic!("expected internal url"),
        }
        match resolve_input("low://nosuchpage", &e, "low://home") {
            Some(Resolved::Url(u)) => assert_eq!(u, "low://404"),
            _ => panic!("expected 404 url"),
        }
    }

    #[test]
    fn resolves_domains_and_bare_hosts() {
        let e = SearchEngine::DuckDuckGo;
        for (input, expected) in [
            ("github.com", "https://github.com/"),
            ("example.com/path?q=1", "https://example.com/path?q=1"),
            ("localhost:3000", "https://localhost:3000/"),
            ("127.0.0.1:8080/x", "https://127.0.0.1:8080/x"),
        ] {
            match resolve_input(input, &e, "") {
                Some(Resolved::Url(u)) => {
                    // Url::parse добавляет завершающий слэш к чистому хосту
                    let got = u.trim_end_matches('/').to_string();
                    let want = expected.trim_end_matches('/').to_string();
                    assert!(got == want, "input={input} got={got} want={want}");
                }
                _ => panic!("expected url for {input}"),
            }
        }
    }

    #[test]
    fn resolves_search_and_commands() {
        let e = SearchEngine::Google;
        match resolve_input("rust языки", &e, "") {
            Some(Resolved::Url(u)) => assert!(u.starts_with("https://www.google.com/search?q=")),
            _ => panic!("expected search url"),
        }
        match resolve_input("/help me please", &e, "") {
            Some(Resolved::Command(c)) => assert_eq!(c, "help me please"),
            _ => panic!("expected command"),
        }
        assert!(resolve_input("   ", &e, "").is_none());
        assert!(resolve_input("/", &e, "").is_none());
    }

    #[test]
    fn percent_encoding_is_utf8_safe() {
        assert_eq!(percent_encode("a b"), "a%20b");
        assert_eq!(percent_encode("rust&go=1"), "rust%26go%3D1");
        assert_eq!(percent_encode("привет"), "%D0%BF%D1%80%D0%B8%D0%B2%D0%B5%D1%82");
    }
}
