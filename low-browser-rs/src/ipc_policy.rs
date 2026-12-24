//! Deny-by-default browser IPC policy. WebView content is not the chrome.
//! Native key accelerators are a separate, OS-authenticated event path.
use serde_json::Value;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Source {
    Untrusted,
    Chrome,
    Shortcut,
    Home,
    Settings,
    Bookmarks,
    History,
    Internal,
}

// Wry maps low://home to http://low.home on Windows. Do not accept prefix
// matches, alternate schemes, ports, auth, queries, or arbitrary low.* hosts.
pub fn page_source(url: &str, windows: bool) -> Source {
    let prefix = if windows { "http://low." } else { "low://" };
    let Some(page) = url
        .strip_prefix(prefix)
        .map(|p| p.strip_suffix('/').unwrap_or(p))
    else {
        return Source::Untrusted;
    };
    match page {
        "home" => Source::Home,
        "settings" => Source::Settings,
        "bookmarks" => Source::Bookmarks,
        "history" => Source::History,
        "about" | "help" | "keys" | "404" | "energy" | "player" => Source::Internal,
        _ => Source::Untrusted,
    }
}

pub fn allow(source: Source, cmd: &str) -> bool {
    match source {
        Source::Untrusted => false,
        Source::Chrome => matches!(
            cmd,
            "window"
                | "rail-preview"
                | "tab-layout"
                | "rail-hover"
                | "open"
                | "energy"
                | "new-tab"
                | "close-tab"
                | "switch-tab"
                | "back"
                | "forward"
                | "reload"
                | "focus-address"
                | "home"
                | "check-update"
                | "install-update"
                | "chrome-ready"
                | "toggle-bookmark"
                | "open-bookmark-bar"
                | "vault"
        ),
        Source::Shortcut => matches!(
            cmd,
            "new-tab"
                | "close-tab"
                | "focus-address"
                | "toggle-bookmark"
                | "back"
                | "forward"
                | "home"
        ),
        Source::Home => matches!(
            cmd,
            "open"
                | "home-note-ready"
                | "home-note-bound"
                | "home-note-load"
                | "home-note-save"
                | "home-note-clear"
        ),
        Source::Internal => cmd == "open",
        Source::Bookmarks => matches!(cmd, "open" | "bookmark-remove"),
        Source::History => matches!(cmd, "open" | "clear-history"),
        Source::Settings => matches!(
            cmd,
            "open"
                | "tab-layout"
                | "set-theme"
                | "set-bookmark-bar"
                | "set-home-clock"
                | "set-home-note-enabled"
                | "set-custom-theme"
                | "reset-custom-theme"
                | "set-ascii-art"
                | "reset-ascii-art"
                | "set-home-background-color"
                | "set-home-background-image"
                | "reset-home-background"
                | "set-home-animation"
                | "reset-home-animation"
                | "open-profile"
                | "create-profile"
                | "open-temporary-profile"
                | "set-search"
                | "set-homepage"
                | "set-block-ads"
                | "clear-history"
                | "clear-bookmarks"
                | "clear-browsing-data"
                | "bookmarks-import-preview"
                | "bookmarks-import-confirm"
                | "bookmarks-import-cancel"
                | "css-extension-preview"
                | "css-extension-confirm"
                | "css-extension-cancel"
                | "css-extension-remove"
                | "zapret-check"
                | "zapret-verify"
        ),
    }
}

pub fn trusted_link(source: Source, value: &str) -> bool {
    if matches!(source, Source::Home | Source::Chrome) {
        return true; // explicit search/command inputs.
    }
    if value.starts_with("low://") {
        return page_source(value, false) != Source::Untrusted;
    }
    url::Url::parse(value).is_ok_and(|u| {
        matches!(u.scheme(), "http" | "https") && u.username().is_empty() && u.password().is_none()
    })
}

/// The Linux Wry bridge reports the current top-level URL, not a sender
/// frame URL. Require an engine-local secret from our top-level internal
/// initialization script in addition to the actual and current page URL.
pub fn authenticated_page_message(
    body: &str,
    token: Option<&str>,
    source: Source,
) -> Option<String> {
    let token = token?;
    if source == Source::Untrusted
        || body.len()
            > if source == Source::Settings {
                8 * 1024 * 1024
            } else {
                2 * 1024 * 1024
            }
    {
        return None;
    }
    let envelope: Value = serde_json::from_str(body).ok()?;
    if envelope.get("token")?.as_str()? != token {
        return None;
    }
    let message = envelope.get("message")?;
    let cmd = message.get("cmd")?.as_str()?;
    allow(source, cmd).then(|| message.to_string())
}

/// The secret is not present in the served HTML or exposed on ordinary pages.
/// Exact URL checks include the top-level guard even on platforms which
/// inject user scripts into all frames. Linux bridge alone is not origin proof.
pub fn internal_init_script(token: &str, windows: bool) -> String {
    let prefix = if windows { "http://low." } else { "low://" };
    let urls: Vec<_> = [
        "home",
        "settings",
        "bookmarks",
        "history",
        "about",
        "help",
        "keys",
        "404",
        "energy",
        "player",
    ]
    .iter()
    .flat_map(|p| [format!("{prefix}{p}"), format!("{prefix}{p}/")])
    .collect();
    let allowed = serde_json::to_string(&urls).unwrap_or_else(|_| "[]".into());
    let token = serde_json::to_string(token).unwrap_or_else(|_| "\"\"".into());
    format!(
        r#"(() => {{
      if (window !== window.top || !{allowed}.includes(location.href)) return;
      const send = window.ipc.postMessage.bind(window.ipc);
      const stringify = JSON.stringify.bind(JSON);
      Object.defineProperty(window, 'lowInternalSend', {{
        value: message => send(stringify({{ token: {token}, message }})),
        writable: false, configurable: false
      }});
    }})();"#
    )
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Shortcut {
    NewTab,
    CloseTab,
    FocusAddress,
    Bookmark,
    Back,
    Forward,
    Home,
}

impl Shortcut {
    pub fn from_key(key: u32) -> Option<Self> {
        // normalized native virtual keys (letters use ASCII capitals).
        Some(match key {
            0x54 => Self::NewTab,
            0x57 => Self::CloseTab,
            0x44 => Self::FocusAddress,
            0x42 => Self::Bookmark,
            0x25 => Self::Back,
            0x27 => Self::Forward,
            0x24 => Self::Home,
            _ => return None,
        })
    }

    pub fn command(self) -> &'static str {
        match self {
            Self::NewTab => "new-tab",
            Self::CloseTab => "close-tab",
            Self::FocusAddress => "focus-address",
            Self::Bookmark => "toggle-bookmark",
            Self::Back => "back",
            Self::Forward => "forward",
            Self::Home => "home",
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn home_note_commands_are_exact_home_or_settings_only() {
        for cmd in [
            "home-note-ready",
            "home-note-bound",
            "home-note-load",
            "home-note-save",
            "home-note-clear",
        ] {
            assert!(super::allow(super::Source::Home, cmd));
            for source in [
                super::Source::Untrusted,
                super::Source::Chrome,
                super::Source::Settings,
                super::Source::Shortcut,
                super::Source::Bookmarks,
                super::Source::History,
                super::Source::Internal,
            ] {
                assert!(!super::allow(source, cmd));
            }
        }
        assert!(super::allow(
            super::Source::Settings,
            "set-home-note-enabled"
        ));
        assert!(!super::allow(super::Source::Home, "set-home-note-enabled"));
        assert!(!super::allow(
            super::Source::Untrusted,
            "set-home-note-enabled"
        ));
    }

    #[test]
    fn home_media_changes_are_settings_only() {
        for cmd in [
            "set-home-background-color",
            "set-home-background-image",
            "reset-home-background",
            "set-home-animation",
            "reset-home-animation",
        ] {
            assert!(super::allow(super::Source::Settings, cmd));
            for source in [
                super::Source::Untrusted,
                super::Source::Chrome,
                super::Source::Shortcut,
                super::Source::Home,
                super::Source::Bookmarks,
                super::Source::History,
                super::Source::Internal,
            ] {
                assert!(!super::allow(source, cmd));
            }
        }
    }

    use super::*;
    #[test]
    fn exact_sources_only() {
        for url in [
            "https://low.settings",
            "http://low.settings.evil/",
            "http://low.settings:80/",
            "http://low.settings@evil/",
            "http://low.settings/?x",
            "http://low.settings.evil",
            "low://settings#x",
            "low://settings/foo",
        ] {
            assert_eq!(
                page_source(url, url.starts_with("http")),
                Source::Untrusted,
                "{url}"
            );
        }
        assert_eq!(page_source("http://low.settings/", true), Source::Settings);
        assert_eq!(page_source("low://bookmarks", false), Source::Bookmarks);
        assert_eq!(page_source("http://low.history/", true), Source::History);
        assert_eq!(page_source("low://404", false), Source::Internal);
    }
    #[test]
    fn unknown_and_external_are_denied_even_for_shortcuts() {
        for cmd in [
            "open",
            "exit",
            "new-tab",
            "clear-history",
            "clear-bookmarks",
            "clear-browsing-data",
            "toggle-bookmark",
            "set-homepage",
            "set-block-ads",
            "set-custom-theme",
            "create-profile",
            "open-temporary-profile",
            "bookmarks-import-preview",
            "vault",
            "energy",
            "install-update",
            "window",
        ] {
            assert!(!allow(Source::Untrusted, cmd));
        }
        assert!(allow(Source::Settings, "clear-bookmarks"));
        assert!(!allow(Source::Home, "clear-bookmarks"));
        assert!(allow(Source::Bookmarks, "bookmark-remove"));
        assert!(!allow(Source::Settings, "bookmark-remove"));
        assert!(allow(Source::History, "clear-history"));
        assert!(!allow(Source::History, "create-profile"));
        assert!(allow(Source::Chrome, "toggle-bookmark"));
        assert!(allow(Source::Shortcut, Shortcut::Bookmark.command()));
        assert!(!allow(Source::Shortcut, "exit"));
        assert!(!allow(Source::Shortcut, "open"));
    }
    #[test]
    fn flowseal_commands_require_authenticated_settings() {
        for cmd in ["zapret-check", "zapret-verify"] {
            let raw = serde_json::json!({"cmd":cmd,"confirmed":true});
            let envelope = serde_json::json!({"token":"local-secret","message":raw});
            assert!(authenticated_page_message(
                &envelope.to_string(),
                Some("local-secret"),
                Source::Settings
            )
            .is_some());
            assert!(authenticated_page_message(
                &raw.to_string(),
                Some("local-secret"),
                Source::Settings
            )
            .is_none());
            assert!(authenticated_page_message(
                &envelope.to_string(),
                Some("wrong"),
                Source::Settings
            )
            .is_none());
            for source in [
                Source::Untrusted,
                Source::Home,
                Source::Chrome,
                Source::Shortcut,
                Source::Bookmarks,
                Source::History,
                Source::Internal,
            ] {
                assert!(!allow(source, cmd));
                assert!(authenticated_page_message(
                    &envelope.to_string(),
                    Some("local-secret"),
                    source
                )
                .is_none());
            }
        }
        assert!(!allow(Source::Settings, "zapret-install"));
        assert!(!allow(Source::Settings, "zapret-update"));
    }
    #[test]
    fn token_and_page_scope_are_both_required() {
        let body = r#"{"token":"abc","message":{"cmd":"clear-history"}}"#;
        assert!(authenticated_page_message(body, Some("abc"), Source::Settings).is_some());
        assert!(authenticated_page_message(body, Some("abc"), Source::History).is_some());
        assert!(authenticated_page_message(body, Some("abc"), Source::Home).is_none());
        assert!(authenticated_page_message(body, Some("abc"), Source::Untrusted).is_none());
        assert!(authenticated_page_message(body, Some("wrong"), Source::Settings).is_none());
        assert!(authenticated_page_message(body, None, Source::Settings).is_none());
        assert!(authenticated_page_message(
            r#"{"cmd":"clear-history"}"#,
            Some("abc"),
            Source::Settings
        )
        .is_none());
        assert!(!trusted_link(Source::Bookmarks, "/exit"));
        assert!(trusted_link(Source::Home, "/exit"));
        assert!(!trusted_link(Source::Bookmarks, "javascript:alert(1)"));
        assert!(trusted_link(Source::Bookmarks, "https://example.test/"));
    }
}
