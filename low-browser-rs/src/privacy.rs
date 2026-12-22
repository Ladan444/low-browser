//! Защита от рекламы и трекеров без «тяжёлого» движка.
//!
//! Три честных слоя:
//!   1. `Blocklist` — список доменов в формате hosts, отклоняет навигацию
//!      и (на поддерживаемых платформах) встроенные фреймы на эти домены.
//!   2. Косметический CSS из `assets/cosmetic.css` — скрывает рекламные
//!      блоки. CSS применяется и к динамически добавленным узлам.
//!   3. Пользовательский файл `blocklist.txt` в каталоге данных —
//!      домены добавляются к встроенному списку, ничего не ломая.
//!
//! Блокировка подзапросов (загрузка рекламного баннера до появления в DOM)
//! зависит от возможностей системного движка: WebView2 на Windows и
//! WebKitGTK на Linux умеют отменять подзапросы, WKWebView на macOS — нет.
//! См. README: список блокируется на уровне навигации и скрывается в DOM,
//! подзапросы — по мере поддержки платформы.

use std::collections::HashSet;
use url::Url;

#[derive(Default)]
pub struct Blocklist {
    domains: HashSet<String>,
}

impl Blocklist {
    /// Разбор правил в формате hosts:
    ///   `0.0.0.0 ads.example.com`
    ///   `ads.example.com`
    ///   `*.ads.example.com` (звёзды просто отбрасываются)
    ///   `# комментарий` и пустые строки пропускаются.
    pub fn from_hosts_str(src: &str) -> Self {
        let mut domains = HashSet::new();
        for raw in src.lines() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let mut parts = line.split_whitespace();
            let first = parts.next().unwrap_or("");
            // Строка вида "127.0.0.1 example.com": адрес IPv4 — маркер-префикс.
            let candidate = if is_ipv4ish(first) {
                parts.next().unwrap_or("")
            } else {
                first
            };
            let host = candidate
                .trim_start_matches("*.")
                .trim_start_matches("www.")
                .trim_end_matches('.')
                .to_ascii_lowercase();
            if is_valid_domain(&host) {
                domains.insert(host);
            }
        }
        Blocklist { domains }
    }

    /// Встроенный список + необязательный пользовательский `blocklist.txt`.
    pub fn with_user_file(base: &str, user_file: &std::path::Path) -> Self {
        let mut list = Self::from_hosts_str(base);
        if let Ok(extra) = std::fs::read_to_string(user_file) {
            for domain in Self::from_hosts_str(&extra).domains {
                list.domains.insert(domain);
            }
        }
        list
    }

    pub fn host_of(raw: &str) -> Option<String> {
        let url = Url::parse(raw).ok()?;
        let host = url.host_str()?.to_ascii_lowercase();
        Some(
            host.strip_prefix("www.")
                .map(str::to_string)
                .unwrap_or(host),
        )
    }

    pub fn is_blocked_url(&self, raw: &str) -> bool {
        if raw.starts_with("low://") {
            return false;
        }
        let Some(host) = Self::host_of(raw) else {
            return false;
        };
        let mut candidate = host.as_str();
        loop {
            if self.domains.contains(candidate) {
                return true;
            }
            match candidate.find('.') {
                Some(i) => candidate = &candidate[i + 1..],
                None => return false,
            }
        }
    }

    pub fn len(&self) -> usize {
        self.domains.len()
    }
}

fn is_ipv4ish(s: &str) -> bool {
    !s.is_empty()
        && s.split('.')
            .all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit()))
}

fn is_valid_domain(s: &str) -> bool {
    s.len() >= 4
        && s.contains('.')
        && !s.starts_with('.')
        && !s.ends_with('.')
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
}

/// Скрипт, который внедряется в каждую вкладку до загрузки страницы:
/// 1) скрывает косметическим CSS типичные рекламные контейнеры;
/// 2) перенаправляет Alt-сочетания браузера (Alt+T/W/D/B, Alt+←/→, Alt+Home)
///    в оболочку, чтобы горячие клавиши работали и внутри страниц.
pub fn page_init_script() -> String {
    let css = crate::assets::COSMETIC_CSS
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\r', "")
        .replace('\n', "\\n");
    format!(
        "(function() {{\n\
         try {{\n\
           var s = document.createElement('style');\n\
           s.setAttribute('data-low-browser', 'cosmetic');\n\
           s.textContent = \"{css}\";\n\
           (document.head || document.documentElement).appendChild(s);\n\
         }} catch (_) {{ }}\n\
         window.addEventListener('keydown', function (e) {{\n\
           if (!e.altKey || e.ctrlKey || e.metaKey) return;\n\
           var k = (e.key || '').toLowerCase();\n\
           var map = {{ t: 'new-tab', w: 'close-tab', d: 'focus-address', b: 'toggle-bookmark' }};\n\
           var msg = null;\n\
           if (map[k]) msg = {{ cmd: map[k] }};\n\
           else if (e.key === 'ArrowLeft') msg = {{ cmd: 'back' }};\n\
           else if (e.key === 'ArrowRight') msg = {{ cmd: 'forward' }};\n\
           else if (e.key === 'Home') msg = {{ cmd: 'home' }};\n\
           if (msg && window.ipc) {{\n\
             e.preventDefault();\n\
             window.ipc.postMessage(JSON.stringify(msg));\n\
           }}\n\
         }}, true);\n\
         }})();"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hosts_and_plain_lines() {
        let list = Blocklist::from_hosts_str(
            "# comment\n0.0.0.0 ads.example.com\ntracker.example.net\n\n*.stats.example.org\n",
        );
        assert!(list.is_blocked_url("https://ads.example.com/page"));
        assert!(list.is_blocked_url("https://tracker.example.net/"));
        assert!(list.is_blocked_url("https://stats.example.org/collect"));
        assert!(list.is_blocked_url("https://sub.ads.example.com/x"));
        assert!(!list.is_blocked_url("https://example.com/"));
        assert!(!list.is_blocked_url("low://home"));
    }

    #[test]
    fn suffix_matching_does_not_overreach() {
        let list = Blocklist::from_hosts_str("ads.example.com\n");
        assert!(list.is_blocked_url("https://a.ads.example.com/"));
        assert!(!list.is_blocked_url("https://ads.example.com.evil.com/"));
        assert!(!list.is_blocked_url("https://example.com/"));
    }

    #[test]
    fn skips_garbage_lines() {
        let list = Blocklist::from_hosts_str("###\nnodots\n0.0.0.0\n123 foo\n");
        assert_eq!(list.len(), 0);
    }
}
