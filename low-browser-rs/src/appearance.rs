//! Strict local appearance data. Never accept CSS, HTML, paths or executable input.
use serde::{Deserialize, Serialize};

pub const ASCII_RAMP: &str = " .,:;irsXA25hM#@";
pub const MAX_ASCII_COLS: usize = 96;
pub const MAX_ASCII_ROWS: usize = 64;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Palette {
    pub version: u8,
    pub background: String,
    pub surface: String,
    pub text: String,
    pub muted: String,
    pub accent: String,
    pub border: String,
}

fn luminance(color: &str) -> Option<f64> {
    let bytes = color.as_bytes();
    if bytes.len() != 7 || bytes[0] != b'#' || !bytes[1..].iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    let channel = |i| {
        let c = u8::from_str_radix(&color[i..i + 2], 16).ok()? as f64 / 255.0;
        Some(if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        })
    };
    Some(0.2126 * channel(1)? + 0.7152 * channel(3)? + 0.0722 * channel(5)?)
}

fn contrast(a: f64, b: f64) -> f64 {
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

impl Palette {
    pub fn preset(light: bool) -> Self {
        let [background, surface, text, muted, accent, border] = if light {
            [
                "#ffffff", "#eeeeee", "#000000", "#555555", "#333333", "#777777",
            ]
        } else {
            [
                "#000000", "#222222", "#ffffff", "#aaaaaa", "#dddddd", "#777777",
            ]
        };
        Self {
            version: 1,
            background: background.into(),
            surface: surface.into(),
            text: text.into(),
            muted: muted.into(),
            accent: accent.into(),
            border: border.into(),
        }
    }

    pub fn valid(&self) -> bool {
        let [Some(bg), Some(surface), Some(text), Some(muted), Some(accent), Some(border)] = [
            luminance(&self.background),
            luminance(&self.surface),
            luminance(&self.text),
            luminance(&self.muted),
            luminance(&self.accent),
            luminance(&self.border),
        ] else {
            return false;
        };
        self.version == 1
            && [bg, surface].iter().all(|bg| {
                [text, muted, accent]
                    .iter()
                    .all(|fg| contrast(*fg, *bg) >= 4.5)
                    && contrast(border, *bg) >= 3.0
            })
    }

    pub fn light(&self) -> bool {
        luminance(&self.background).is_some_and(|l| l > 0.18)
    }

    // Only validated #RRGGBB tokens are ever included in CSS.
    pub fn css(&self) -> String {
        if !self.valid() {
            return String::new();
        }
        let mut css = format!(
            ":root[data-theme=custom]{{--bg:{};--panel:{};--raised:{};--line:{};--line-soft:{};--fg:{};--muted:{};--accent:{};--focus:{};--selected:{};--selected-fg:{};--inverse:{};--inverse-bg:{};--danger:{};color-scheme:{};}}",
            self.background,
            self.surface,
            self.surface,
            self.border,
            self.border,
            self.text,
            self.muted,
            self.accent,
            self.text,
            self.surface,
            self.text,
            self.background,
            self.text,
            self.text,
            if self.light() { "light" } else { "dark" }
        );
        if self.light() {
            for i in 0..16 {
                css.push_str(&format!(
                    ":root[data-theme=custom] .ascii-tone-{i}{{color:var(--g{});}}",
                    15 - i
                ));
            }
        }
        css
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct AsciiArt {
    pub rows: Vec<String>,
}

impl AsciiArt {
    pub fn valid(&self) -> bool {
        let Some(first) = self.rows.first() else {
            return false;
        };
        let width = first.len();
        (12..=MAX_ASCII_COLS).contains(&width)
            && self.rows.len() <= MAX_ASCII_ROWS
            && self.rows.iter().all(|row| {
                row.len() == width && row.bytes().all(|ch| ASCII_RAMP.as_bytes().contains(&ch))
            })
    }

    pub fn size(&self) -> (usize, usize) {
        (self.rows.first().map_or(0, String::len), self.rows.len())
    }

    pub fn html(&self) -> Option<String> {
        if !self.valid() {
            return None;
        }
        let mut html = String::new();
        for row in &self.rows {
            html.push_str("<span class=\"ascii-row\">");
            // The input alphabet is ASCII and excludes markup characters.
            let mut glyphs = row.bytes().peekable();
            while let Some(ch) = glyphs.next() {
                let tone = ASCII_RAMP.as_bytes().iter().position(|v| *v == ch)?;
                let mut count = 1;
                while glyphs.peek() == Some(&ch) {
                    glyphs.next();
                    count += 1;
                }
                html.push_str(&format!(
                    r#"<span class="ascii-tone-{tone}">{}</span>"#,
                    char::from(ch).to_string().repeat(count)
                ));
            }
            html.push_str("</span>\n");
        }
        Some(html)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_presets_pass_and_css_is_canonical() {
        for light in [false, true] {
            let p = Palette::preset(light);
            assert!(p.valid());
            assert_eq!(p.light(), light);
            assert!(p.css().contains(":root[data-theme=custom]"));
        }
    }

    #[test]
    fn invalid_theme_data_cannot_inject_or_hide_controls() {
        let mut p = Palette::preset(false);
        for value in ["#fff", "#000000;url(x)", "#gggggg", "#0é0000", "<script>"] {
            p.text = value.into();
            assert!(!p.valid());
            assert!(p.css().is_empty());
        }
        let mut p = Palette::preset(false);
        p.border = p.background.clone();
        assert!(!p.valid());
        p = Palette::preset(true);
        p.accent = "#cccccc".into();
        assert!(!p.valid());
        let mut data = serde_json::to_value(Palette::preset(false)).unwrap();
        data["css"] = "url(x)".into();
        assert!(serde_json::from_value::<Palette>(data).is_err());
    }

    #[test]
    fn ascii_is_bounded_and_only_contains_known_glyphs() {
        assert_eq!(ASCII_RAMP.len(), 16);
        let art = AsciiArt {
            rows: vec![ASCII_RAMP.to_string(), " ".repeat(16)],
        };
        assert!(art.valid());
        assert_eq!(art.size(), (16, 2));
        let html = art.html().unwrap();
        assert!(html.contains("ascii-tone-15\">@"));
        assert!(!AsciiArt {
            rows: vec!["<script>1234".into()]
        }
        .valid());
        assert!(!AsciiArt {
            rows: vec!["@".repeat(97)]
        }
        .valid());
        assert!(!AsciiArt {
            rows: vec!["@".repeat(16); 65]
        }
        .valid());
        assert!(!AsciiArt {
            rows: vec!["@".repeat(16), "@".repeat(15)]
        }
        .valid());
    }
}
