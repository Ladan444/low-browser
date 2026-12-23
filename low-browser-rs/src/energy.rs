//! Pure eligibility probe. No WebView handles or scheduling.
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
    include_str!("../assets/energy.html").replace("<!--examples-->", &rows)
}

#[cfg(test)]
mod tests {
    use super::*;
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
