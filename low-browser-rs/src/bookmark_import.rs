//! Offline importer for the Netscape bookmark HTML format exported by Chrome,
//! Firefox and compatible browsers. Never load the selected HTML into a WebView.
use crate::store::Bookmark;
use scraper::{Html, Selector};
use serde::Serialize;
use std::collections::HashSet;

pub const MAX_HTML_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_LINKS: usize = 2000;
pub const MAX_TOTAL: usize = 10_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImportError {
    Format,
    TooLarge,
    TooMany,
    TooManyTotal,
}
impl ImportError {
    pub fn message(self) -> &'static str {
        match self {
            Self::Format => "Это не поддерживаемый HTML-экспорт закладок Chrome/Firefox.",
            Self::TooLarge => "HTML-файл превышает лимит 2 МиБ.",
            Self::TooMany => "Файл содержит более 2000 ссылок; импорт не начат.",
            Self::TooManyTotal => {
                "После импорта в профиле было бы более 10000 закладок; ничего не изменено."
            }
        }
    }
}

pub struct Plan {
    pub additions: Vec<Bookmark>,
    pub duplicates: usize,
    pub skipped: usize,
}
#[derive(Serialize)]
pub struct Preview<'a> {
    pub additions: usize,
    pub duplicates: usize,
    pub skipped: usize,
    pub examples: &'a [Bookmark],
}

impl Plan {
    pub fn preview(&self) -> Preview<'_> {
        Preview {
            additions: self.additions.len(),
            duplicates: self.duplicates,
            skipped: self.skipped,
            examples: &self.additions[..self.additions.len().min(8)],
        }
    }
}

pub fn normalized_url(input: &str) -> Option<String> {
    if input.len() > 4096 || input.chars().any(|c| c.is_control()) {
        return None;
    }
    let url = url::Url::parse(input.trim()).ok()?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.as_str().len() > 2048
    {
        return None;
    }
    Some(url.to_string())
}
pub fn clean_title(title: &str, fallback: &str) -> String {
    let title: String = title
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .filter(|c| !c.is_control())
        .take(256)
        .collect();
    if title.is_empty() {
        fallback.chars().take(256).collect()
    } else {
        title
    }
}

pub fn make_plan(html: &str, existing: &[Bookmark]) -> Result<Plan, ImportError> {
    if html.len() > MAX_HTML_BYTES {
        return Err(ImportError::TooLarge);
    }
    let head = String::from_utf8_lossy(&html.as_bytes()[..html.len().min(1024)]);
    // Do not mistake an arbitrary web document for a browser export.
    if !head
        .to_ascii_lowercase()
        .contains("<!doctype netscape-bookmark-file-1")
    {
        return Err(ImportError::Format);
    }
    let tree = Html::parse_document(html);
    let list = Selector::parse("dl").expect("fixed selector");
    if tree.select(&list).next().is_none() {
        return Err(ImportError::Format);
    }
    let links = Selector::parse("dl a[href]").expect("fixed selector");
    let mut known: HashSet<String> = existing
        .iter()
        .filter_map(|b| normalized_url(&b.url))
        .collect();
    let mut plan = Plan {
        additions: Vec::new(),
        duplicates: 0,
        skipped: 0,
    };
    for (i, node) in tree.select(&links).enumerate() {
        if i >= MAX_LINKS {
            return Err(ImportError::TooMany);
        }
        let Some(url) = node.value().attr("href").and_then(normalized_url) else {
            plan.skipped += 1;
            continue;
        };
        if !known.insert(url.clone()) {
            plan.duplicates += 1;
            continue;
        }
        // HTML is interpreted only by a parser, never rendered. Extract text
        // and URL; ignore folder paths, icon data, dates and all other attrs.
        let title = clean_title(&node.text().collect::<String>(), &url);
        plan.additions.push(Bookmark { title, url });
    }
    if existing.len().saturating_add(plan.additions.len()) > MAX_TOTAL {
        return Err(ImportError::TooManyTotal);
    }
    Ok(plan)
}

#[cfg(test)]
mod tests {
    use super::*;
    const CHROME: &str = r#"<!DOCTYPE NETSCAPE-Bookmark-file-1>
<!-- This is an automatically generated file. -->
<META HTTP-EQUIV="Content-Type" CONTENT="text/html; charset=UTF-8">
<TITLE>Bookmarks</TITLE><H1>Bookmarks</H1>
<DL><p><DT><H3 PERSONAL_TOOLBAR_FOLDER="true">Bookmarks bar</H3><DL><p>
<DT><A HREF="https://EXAMPLE.test:443/a?x=1&amp;y=2" ICON="data:image/png;base64,abc">One &amp; Two</A>
<DT><A HREF="https://example.test/a?x=1&amp;y=2">Duplicate</A>
<DT><A HREF="https://other.test/#a">Other</A>
<DT><A HREF="javascript:alert(1)">No</A>
<DT><A HREF="https://username:secret@bad.test/">Credentials</A>
<DT><A HREF="file:///C:/test">File</A>
<DT><A HREF="https://existing.test/">Existing</A>
</DL><p></DL><p>"#;
    const FIREFOX: &str = r#"<!DOCTYPE NETSCAPE-Bookmark-file-1>
<META HTTP-EQUIV="Content-Type" CONTENT="text/html; charset=UTF-8">
<TITLE>Bookmarks</TITLE><H1>Bookmarks Menu</H1><DL><p>
<DT><H3 ADD_DATE="0">Folder</H3><DL><p>
<DT><A HREF='https://fixturе.invalid/path' ADD_DATE="0">Привет &lt;img src=x&gt;</A>
<DT><A HREF='https://example.test/#section'></A>
</DL><p></DL><p>"#;

    #[test]
    fn chrome_and_firefox_export_with_entities_folders_and_deduplication() {
        let known = vec![Bookmark {
            title: "kept".into(),
            url: "https://existing.test".into(),
        }];
        let plan = make_plan(CHROME, &known).unwrap();
        assert_eq!(plan.additions.len(), 2);
        assert_eq!(plan.duplicates, 2);
        assert_eq!(plan.skipped, 3);
        assert_eq!(plan.additions[0].title, "One & Two");
        assert_eq!(plan.additions[0].url, "https://example.test/a?x=1&y=2");
        assert_eq!(known[0].title, "kept");
        let ff = make_plan(FIREFOX, &[]).unwrap();
        assert_eq!(ff.additions.len(), 2);
        assert_eq!(ff.additions[0].title, "Привет <img src=x>");
        assert_eq!(ff.additions[1].title, "https://example.test/#section");
    }

    #[test]
    fn rejects_bad_format_limits_and_non_web_urls() {
        assert_eq!(
            make_plan("<html><a href='https://example.test'>x</a></html>", &[]).err(),
            Some(ImportError::Format)
        );
        assert_eq!(
            make_plan(&"x".repeat(MAX_HTML_BYTES + 1), &[]).err(),
            Some(ImportError::TooLarge)
        );
        let links = "<DT><A HREF='https://example.test'>x</A>".repeat(MAX_LINKS + 1);
        assert_eq!(
            make_plan(
                &format!("<!DOCTYPE NETSCAPE-Bookmark-file-1><DL>{links}</DL>"),
                &[]
            )
            .err(),
            Some(ImportError::TooMany)
        );
        for url in [
            "javascript:alert(1)",
            "data:text/html,test",
            "file:///tmp/file",
            "low://home",
            "https://u:p@x.test",
            "https://x.test/\n",
            "//example.test",
        ] {
            assert!(normalized_url(url).is_none());
        }
    }
}
