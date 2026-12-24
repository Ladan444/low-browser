//! Unloading requires consent. Unknown activity never authorizes automation.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Normal,
    Adaptive,
    Potato,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Budget {
    pub mode: Mode,
    pub cpu: u16,
    pub ram: u32,
    pub discard: bool,
}
impl Default for Budget {
    fn default() -> Self {
        Self {
            mode: Mode::Normal,
            cpu: 25,
            ram: 1024,
            discard: false,
        }
    }
}
impl Budget {
    pub fn valid(self) -> bool {
        (1..=100).contains(&self.cpu) && (256..=65536).contains(&self.ram)
    }
}
pub fn restorable(raw: &str) -> bool {
    url::Url::parse(raw).is_ok_and(|u| {
        matches!(u.scheme(), "http" | "https")
            && u.has_host()
            && !(cfg!(windows)
                && u.scheme() == "http"
                && u.host_str().is_some_and(|host| host.starts_with("low.")))
            && u.username().is_empty()
            && u.password().is_none()
    })
}

#[cfg(windows)]
pub fn playing(view: &wry::WebView) -> Option<bool> {
    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_8;
    use windows::core::{Interface, BOOL};
    use wry::WebViewExtWindows;
    let api = view.webview().cast::<ICoreWebView2_8>().ok()?;
    let mut result = BOOL::default();
    // SAFETY: the live WebView belongs to this UI thread and the output is writable.
    unsafe { api.IsDocumentPlayingAudio(&mut result).ok()? }
    Some(result.as_bool())
}

// Only report a category. Values and DOM contents never leave the page.
pub const PROBE: &str = r#"(() => {
  if(document.readyState!=='complete') return 1;
  for(const el of document.querySelectorAll('audio,video')){
    if((!el.paused&&!el.ended)||el.srcObject?.active) return 2;
  }
  for(const el of document.querySelectorAll('input,textarea,select,[contenteditable]')){
    if(el.isContentEditable || el.matches('textarea') && el.value ||
       el.matches('select') && [...el.options].some(o=>o.selected!==o.defaultSelected) ||
       el.matches('input:not([type=hidden],[type=button],[type=submit],[type=reset])') &&
       (el.matches('[type=checkbox],[type=radio]') ? el.checked||el.defaultChecked : el.value)) return 3;
  }
  return 0;
})()"#;
#[derive(Default, Clone, Copy)]
struct Signals {
    active: Option<bool>,
    pinned: Option<bool>,
    audio: Option<bool>,
    video: Option<bool>,
    call: Option<bool>,
    download: Option<bool>,
    form: Option<bool>,
}

impl Signals {
    fn eligible(self) -> bool {
        [
            self.active,
            self.pinned,
            self.audio,
            self.video,
            self.call,
            self.download,
            self.form,
        ]
        .into_iter()
        .all(|signal| signal == Some(false))
    }
}

pub fn preview() -> String {
    preview_for(crate::store::Theme::Dark, None)
}

pub fn preview_for(
    theme: crate::store::Theme,
    palette: Option<&crate::appearance::Palette>,
) -> String {
    let idle = Signals {
        active: Some(false),
        pinned: Some(false),
        audio: Some(false),
        video: Some(false),
        call: Some(false),
        download: Some(false),
        form: Some(false),
    };
    let examples = [
        ("Фоновая статья", idle),
        (
            "Воспроизведение видео",
            Signals {
                video: Some(true),
                ..idle
            },
        ),
        (
            "Заполненная форма",
            Signals {
                form: Some(true),
                ..idle
            },
        ),
        ("Состояние неизвестно", Signals::default()),
    ];
    let rows = examples
        .into_iter()
        .map(|(name, s)| {
            let result = if s.eligible() {
                "Кандидат"
            } else {
                "Оставить"
            };
            format!("<tr><td>{name}</td><td>{result}</td></tr>")
        })
        .collect::<String>();
    include_str!("../assets/energy.html")
        .replace(
            "/*LOW_THEME*/",
            &format!(
                "{}\n{}",
                crate::assets::THEME_CSS,
                palette.map(|p| p.css()).unwrap_or_default()
            ),
        )
        .replace(
            "data-theme=\"dark\"",
            &format!("data-theme=\"{}\"", theme.as_str()),
        )
        .replace("<!--examples-->", &rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_restore_web_addresses_without_credentials() {
        for raw in [
            "low://home",
            "about:blank",
            "data:text/plain,x",
            "blob:https://example.org/a",
            "file:///tmp/x",
            "https://user:pass@example.org",
            "javascript:void(0)",
        ] {
            assert!(!restorable(raw));
        }
        assert!(restorable("https://example.org/page?x=3#part"));
        assert!(restorable("http://127.0.0.1:8080/"));
        #[cfg(windows)]
        assert!(!restorable("http://low.settings/"));
    }
    #[test]
    fn only_known_idle_background_tabs_qualify() {
        for mask in 0..3u32.pow(7) {
            let mut n = mask;
            let mut next = || {
                let signal = [Some(false), Some(true), None][(n % 3) as usize];
                n /= 3;
                signal
            };
            let s = Signals {
                active: next(),
                pinned: next(),
                audio: next(),
                video: next(),
                call: next(),
                download: next(),
                form: next(),
            };
            assert_eq!(s.eligible(), mask == 0, "mask {mask}");
        }
    }
    #[test]
    fn preview_is_local_and_non_privileged() {
        let html = preview();
        assert_eq!(html.matches("<tr>").count(), 4);
        for forbidden in ["window.ipc", "https://", "http://", "<script"] {
            assert!(!html.contains(forbidden));
        }
    }
}
