//! Deliberately narrow unpacked WebExtension compatibility: CSS-only
//! manifest v2/v3 with declared exact HTTP(S) origins and literal styles.
//! No extension JS, background workers, browser API, permissions, native
//! loader, arbitrary filesystem paths, network-loading CSS, or subframes.
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

const MAX_MANIFEST: usize = 8 * 1024;
const MAX_CSS: usize = 64 * 1024;
const MAX_RULES: usize = 128;
const MAX_ORIGINS: usize = 8;
const MAX_FILES: usize = 8;

#[derive(Clone, Debug, Deserialize, Serialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SiteStyle {
    pub origin: String,
    pub css: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct CssExtension {
    pub name: String,
    pub version: String,
    pub styles: Vec<SiteStyle>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    manifest_version: u32,
    name: String,
    version: String,
    #[serde(default)]
    description: Option<String>,
    content_scripts: Vec<ContentScript>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ContentScript {
    matches: Vec<String>,
    css: Vec<String>,
    #[serde(default)]
    all_frames: bool,
    #[serde(default)]
    run_at: Option<String>,
}

fn valid_name(s: &str) -> bool {
    !s.trim().is_empty() && s.len() <= 128 && !s.chars().any(|c| c.is_control())
}

fn valid_version(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 32
        && s.split('.')
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
}

fn valid_filename(s: &str) -> bool {
    s.len() <= 64
        && s.ends_with(".css")
        && !s.starts_with('.')
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
        && !s.contains("..")
}

fn match_origin(pattern: &str) -> Option<String> {
    let pathless = pattern.strip_suffix("/*")?;
    if pathless.contains('*') || pathless.contains('\\') {
        return None;
    }
    let url = url::Url::parse(pathless).ok()?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str()?.starts_with("low.")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.path() != "/"
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return None;
    }
    // A single fully specified origin. For compatibility only the /* path is
    // supported. Explicit non-default ports remain exact (useful locally).
    let origin = url.origin().ascii_serialization();
    if origin == "null" || origin.len() > 256 {
        return None;
    }
    Some(origin)
}

fn literal_color(s: &str) -> bool {
    if let Some(hex) = s.strip_prefix('#') {
        return matches!(hex.len(), 3 | 4 | 6 | 8) && hex.bytes().all(|b| b.is_ascii_hexdigit());
    }
    matches!(
        s,
        "transparent"
            | "currentcolor"
            | "black"
            | "white"
            | "red"
            | "green"
            | "blue"
            | "navy"
            | "gray"
            | "grey"
            | "yellow"
            | "orange"
            | "purple"
            | "silver"
            | "teal"
            | "maroon"
            | "lime"
            | "olive"
            | "aqua"
            | "fuchsia"
    )
}

fn safe_length(s: &str) -> bool {
    if s == "0" {
        return true;
    }
    for (unit, max) in [("rem", 10.0), ("em", 10.0), ("px", 200.0), ("%", 200.0)] {
        if let Some(number) = s.strip_suffix(unit) {
            return !number.is_empty()
                && number.bytes().all(|b| b.is_ascii_digit() || b == b'.')
                && number
                    .parse::<f64>()
                    .is_ok_and(|n| n.is_finite() && n >= 0.0 && n <= max);
        }
    }
    false
}

fn valid_property(property: &str, value: &str) -> bool {
    match property {
        "color" | "background-color" | "border-color" => literal_color(value),
        "font-size" | "line-height" | "border-width" | "margin" | "padding" => safe_length(value),
        "font-weight" => matches!(
            value,
            "normal"
                | "bold"
                | "100"
                | "200"
                | "300"
                | "400"
                | "500"
                | "600"
                | "700"
                | "800"
                | "900"
        ),
        "display" => matches!(
            value,
            "none" | "block" | "inline" | "inline-block" | "flex" | "grid"
        ),
        "visibility" => matches!(value, "visible" | "hidden"),
        "text-align" => matches!(value, "left" | "right" | "center" | "start" | "end"),
        "text-decoration" => matches!(value, "none" | "underline" | "line-through"),
        "border-style" => matches!(value, "none" | "solid" | "dashed" | "dotted"),
        _ => false,
    }
}

/// A tiny restricted grammar, not a sanitizer for arbitrary CSS. Rebuild only
/// supported selectors, names and literal values. Reject comments/escapes,
/// at-rules, URL/functions, custom props, attribute and pseudo selectors.
pub fn literal_css(input: &str) -> Option<String> {
    if input.len() > MAX_CSS || !input.is_ascii() {
        return None;
    }
    let mut css = input.trim();
    let mut output = String::new();
    let mut count = 0;
    while !css.is_empty() {
        count += 1;
        if count > MAX_RULES {
            return None;
        }
        let (selectors, after_open) = css.split_once('{')?;
        let selectors = selectors.trim();
        if selectors.is_empty()
            || selectors.len() > 256
            || !selectors.bytes().all(|c| {
                c.is_ascii_alphanumeric()
                    || c.is_ascii_whitespace()
                    || matches!(
                        c,
                        b'-' | b'_' | b'.' | b'#' | b'>' | b'+' | b'~' | b'*' | b','
                    )
            })
        {
            return None;
        }
        let (decls, tail) = after_open.split_once('}')?;
        let mut valid = 0;
        output.push_str(selectors);
        output.push('{');
        for entry in decls.split(';') {
            let entry = entry.trim();
            if entry.is_empty() {
                continue;
            }
            let (property, value) = entry.split_once(':')?;
            let property = property.trim().to_ascii_lowercase();
            let value = value.trim().to_ascii_lowercase();
            let (value, important) = value
                .strip_suffix("!important")
                .map_or((value.as_str(), false), |v| (v.trim_end(), true));
            if !valid_property(&property, value) {
                return None;
            }
            valid += 1;
            output.push_str(&property);
            output.push(':');
            output.push_str(value);
            if important {
                output.push_str("!important");
            }
            output.push(';');
        }
        if valid == 0 {
            return None;
        }
        output.push('}');
        css = tail.trim();
    }
    if count == 0 || output.len() > MAX_CSS {
        return None;
    }
    Some(output)
}

impl CssExtension {
    pub fn from_local(
        manifest_json: &str,
        files: &BTreeMap<String, String>,
    ) -> Result<Self, &'static str> {
        if manifest_json.len() > MAX_MANIFEST
            || files.is_empty()
            || files.len() > MAX_FILES
            || files.values().map(String::len).sum::<usize>() > MAX_CSS
        {
            return Err("Слишком большой пакет CSS");
        }
        let manifest: Manifest = serde_json::from_str(manifest_json)
            .map_err(|_| "Поддерживается только CSS-манифест без JS и разрешений")?;
        if !matches!(manifest.manifest_version, 2 | 3)
            || !valid_name(&manifest.name)
            || !valid_version(&manifest.version)
            || manifest
                .description
                .as_ref()
                .is_some_and(|s| s.len() > 512 || s.chars().any(|c| c.is_control()))
            || manifest.content_scripts.is_empty()
            || manifest.content_scripts.len() > MAX_FILES
        {
            return Err("Неподдерживаемый манифест");
        }
        let mut used = BTreeSet::new();
        let mut styles = BTreeMap::<String, String>::new();
        for cs in manifest.content_scripts {
            if cs.all_frames
                || cs
                    .run_at
                    .as_deref()
                    .is_some_and(|v| v != "document_idle" && v != "document_end")
                || cs.matches.is_empty()
                || cs.css.is_empty()
                || cs.matches.len() > MAX_ORIGINS
                || cs.css.len() > MAX_FILES
            {
                return Err("Поддерживаются только CSS главной страницы точного сайта");
            }
            let mut merged = String::new();
            for name in cs.css {
                if !valid_filename(&name) {
                    return Err("Недопустимое имя файла CSS");
                }
                let code = files.get(&name).ok_or("Не выбран файл CSS из манифеста")?;
                let clean = literal_css(code)
                    .ok_or("CSS содержит неподдерживаемые селекторы или значения")?;
                used.insert(name);
                merged.push_str(&clean);
            }
            for pattern in cs.matches {
                let origin =
                    match_origin(&pattern).ok_or("Нужен точный HTTP(S)-сайт с путём /*")?;
                styles.entry(origin).or_default().push_str(&merged);
            }
        }
        if used.len() != files.len() {
            return Err("В пакете есть лишние файлы");
        }
        let result = Self {
            name: manifest.name,
            version: manifest.version,
            styles: styles
                .into_iter()
                .map(|(origin, css)| SiteStyle { origin, css })
                .collect(),
        };
        if !result.valid() {
            return Err("Пакет превышает ограничения");
        }
        Ok(result)
    }

    pub fn valid(&self) -> bool {
        valid_name(&self.name)
            && valid_version(&self.version)
            && !self.styles.is_empty()
            && self.styles.len() <= MAX_ORIGINS
            && self.styles.iter().map(|s| s.css.len()).sum::<usize>() <= MAX_CSS
            && self
                .styles
                .iter()
                .map(|s| &s.origin)
                .collect::<BTreeSet<_>>()
                .len()
                == self.styles.len()
            && self.styles.iter().all(|s| {
                match_origin(&format!("{}/*", s.origin)).as_deref() == Some(s.origin.as_str())
                    && literal_css(&s.css).as_deref() == Some(s.css.as_str())
            })
    }

    pub fn origins(&self) -> Vec<&str> {
        self.styles.iter().map(|s| s.origin.as_str()).collect()
    }
}

/// Host-generated script with literal JSON, never user JavaScript. Recheck
/// the actual execution origin so an asynchronous navigation cannot apply
/// a style to another origin or LOW's own documents. No IPC in the script.
pub fn site_script(package: Option<&CssExtension>, current_url: &str) -> Option<String> {
    let url = url::Url::parse(current_url).ok()?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str()?.starts_with("low.") {
        return None;
    }
    let origin = url.origin().ascii_serialization();
    let expected = serde_json::to_string(&origin).ok()?;
    // Select the stylesheet in Rust using the native current URL so an
    // unrelated page does not receive another origin's rules or origin list.
    let matched = package
        .filter(|p| p.valid())
        .and_then(|p| p.styles.iter().find(|s| s.origin == origin))
        .map(|s| s.css.as_str());
    let css = serde_json::to_string(&matched).ok()?;
    Some(format!(
        r#"(() => {{
      if (window !== window.top || location.origin !== {expected}) return;
      for(const old of document.querySelectorAll('style[data-low-css-extension="v1"]')) old.remove();
      const css = {css};
      if (!css || !document.documentElement) return;
      const style = document.createElement('style');
      style.setAttribute('data-low-css-extension','v1');
      style.textContent=css;
      (document.head || document.documentElement).appendChild(style);
    }})();"#
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn bundle(pattern: &str, css: &str) -> Result<CssExtension, &'static str> {
        let manifest=serde_json::json!({"manifest_version":3,"name":"Fixture CSS","version":"1.0","content_scripts":[{"matches":[pattern],"css":["local.css"]}]}).to_string();
        CssExtension::from_local(
            &manifest,
            &BTreeMap::from([("local.css".into(), css.into())]),
        )
    }
    #[test]
    fn exact_origin_and_literal_reconstruction() {
        let package = bundle(
            "https://example.test/*",
            "#fixture { color: #aabbcc !important; background-color: black }",
        )
        .unwrap();
        assert_eq!(package.origins(), vec!["https://example.test"]);
        assert_eq!(
            package.styles[0].css,
            "#fixture{color:#aabbcc!important;background-color:black;}"
        );
        assert!(package.valid());
        for target in [
            "<all_urls>",
            "*://example.test/*",
            "https://*.example.test/*",
            "https://example.test/foo/*",
            "file://example.test/*",
            "http://low.settings/*",
            "https://a@b.test/*",
            "https://example.test/?x/*",
        ] {
            assert!(bundle(target, "p{color:red}").is_err(), "{target}");
        }
        assert!(bundle("http://127.0.0.1:8080/*", "p{color:red}").is_ok());
    }
    #[test]
    fn rejects_network_css_and_unsupported_manifest_fields() {
        for css in [
            "@import 'https://evil.test';",
            "p{background:url(https://evil.test)}",
            "p{background-color:var(--x)}",
            "p[data-secret]{color:red}",
            "p:visited{color:red}",
            "p{color:r\\65 d}",
            "p{color:red;--x:red}",
            "p{font-size:99999px}",
            "p{color:red} @media screen{p{color:red}}",
            "p{}",
            "</style><script>1</script>",
        ] {
            assert!(bundle("https://example.test/*", css).is_err(), "{css}");
        }
        let m = serde_json::json!({"manifest_version":3,"name":"X","version":"1","permissions":["tabs"],"content_scripts":[{"matches":["https://example.test/*"],"css":["local.css"]}]});
        assert!(CssExtension::from_local(
            &m.to_string(),
            &BTreeMap::from([("local.css".into(), "p{color:red}".into())])
        )
        .is_err());
    }
    #[test]
    fn deserialized_data_revalidated_and_no_raw_js() {
        let mut package = bundle("https://example.test/*", "p{color:red}").unwrap();
        assert!(site_script(Some(&package), "https://example.test/")
            .unwrap()
            .contains("p{color:red;}"));
        let unrelated = site_script(Some(&package), "https://unrelated.test/").unwrap();
        assert!(!unrelated.contains("example.test"));
        assert!(!unrelated.contains("p{color:red;}"));
        assert!(site_script(Some(&package), "http://low.settings/").is_none());
        assert!(site_script(Some(&package), "low://settings").is_none());
        package.styles[0].css = "p{background:url(https://evil.test)}".into();
        assert!(!package.valid());
        assert!(!site_script(Some(&package), "https://example.test/")
            .unwrap()
            .contains("evil.test"));
        assert!(!site_script(None, "https://example.test/")
            .unwrap()
            .contains("window.ipc"));
    }
}
