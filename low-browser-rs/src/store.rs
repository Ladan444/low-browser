//! Локальное хранилище: настройки и закладки на диске, история — только в памяти.
//!
//! Как и в low-cli-agent:
//!   - история живёт только в рамках текущего запуска;
//!   - ничего никуда не отправляется;
//!   - данные видны пользователю в одном JSON-файле.
//!
//! Каталог данных: переменная окружения LOW_BROWSER_DATA, иначе — отвечающий
//! системе каталог данных (%APPDATA%\low-browser на Windows,
//! ~/Library/Application Support/low-browser на macOS, ~/.local/share/low-browser
//! на Linux). Если рядом с исполняемым файлом лежит `portable.txt`, данные
//! хранятся в подпапке `data` рядом с ним (портативный режим).

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

const FILE_NAME: &str = "state.json";
const MAX_HISTORY: usize = 300;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Edge {
    Top,
    Bottom,
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct TabLayout {
    pub sidebar_width: u16,
    pub tab_width: u16,
    pub edge: Edge,
    pub compact: bool,
}
impl TabLayout {
    pub fn normalized(mut self) -> Self {
        self.sidebar_width = self.sidebar_width.clamp(160, 420);
        self.tab_width = self.tab_width.clamp(112, 340);
        self
    }
}
impl Default for TabLayout {
    fn default() -> Self {
        Self {
            edge: Edge::Top,
            sidebar_width: 236,
            tab_width: 214,
            compact: true,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    Dark,
    Light,
}

impl Theme {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Dark => "dark",
            Self::Light => "light",
        }
    }
}

fn read_theme<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Theme, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value::<Theme>(value).unwrap_or_default())
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Settings {
    /// duckduckgo | google | brave
    pub search: String,
    /// low://home или http(s)-адрес
    pub homepage: String,
    /// Блокировка рекламы и трекеров
    pub block_ads: bool,
    #[serde(default)]
    pub layout: TabLayout,
    #[serde(default, deserialize_with = "read_theme")]
    pub theme: Theme,
    #[serde(default, deserialize_with = "read_budget")]
    pub power: crate::energy::Budget,
}

// An incompatible power setting must not make the entire profile unreadable.
fn read_budget<'de, D: serde::Deserializer<'de>>(d: D) -> Result<crate::energy::Budget, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value::<crate::energy::Budget>(value)
        .ok()
        .filter(|b| b.valid())
        .unwrap_or_default())
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            search: "duckduckgo".into(),
            homepage: "low://home".into(),
            block_ads: true,
            layout: TabLayout::default(),
            theme: Theme::default(),
            power: Default::default(),
        }
    }
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Bookmark {
    pub title: String,
    pub url: String,
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HistoryEntry {
    pub title: String,
    pub url: String,
    /// Unix-секунды
    pub time: u64,
}

#[derive(Default, Serialize, Deserialize)]
struct OnDisk {
    settings: Settings,
    bookmarks: Vec<Bookmark>,
}

pub struct Store {
    disk: OnDisk,
    path: Option<PathBuf>,
    history: Vec<HistoryEntry>,
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn config_dir() -> PathBuf {
    if let Ok(custom) = std::env::var("LOW_BROWSER_DATA") {
        if !custom.is_empty() {
            return PathBuf::from(custom);
        }
    }
    let portable_requested = std::env::var("LOW_BROWSER_PORTABLE").is_ok();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            if portable_requested || dir.join("portable.txt").is_file() {
                return dir.join("data");
            }
        }
    }
    dirs::data_dir()
        .map(|d| d.join("low-browser"))
        .unwrap_or_else(|| PathBuf::from("low-browser-data"))
}

impl Store {
    pub fn load() -> Self {
        let path = config_dir().join(FILE_NAME);
        let disk = std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str::<OnDisk>(&s).ok())
            .unwrap_or_default();
        Store {
            disk,
            path: Some(path),
            history: Vec::new(),
        }
    }

    #[cfg(test)]
    pub fn in_memory() -> Self {
        Store {
            disk: OnDisk::default(),
            path: None,
            history: Vec::new(),
        }
    }

    pub fn settings(&self) -> &Settings {
        &self.disk.settings
    }

    pub fn preview_width(&mut self, width: u16) {
        self.disk.settings.layout.sidebar_width = width.clamp(160, 420);
    }
    pub fn set_layout(&mut self, layout: TabLayout) {
        self.disk.settings.layout = layout.normalized();
        self.save();
    }
    #[cfg(windows)]
    pub fn set_power(&mut self, power: crate::energy::Budget) -> bool {
        self.disk.settings.power = power;
        self.write_snapshot().is_ok()
    }
    pub fn set_theme(&mut self, theme: Theme) -> bool {
        let old = self.disk.settings.theme;
        self.disk.settings.theme = theme;
        if self.write_snapshot().is_ok() {
            true
        } else {
            self.disk.settings.theme = old;
            false
        }
    }

    pub fn set_search(&mut self, id: &str) {
        if matches!(id, "duckduckgo" | "google" | "brave") {
            self.disk.settings.search = id.into();
            self.save();
        }
    }

    pub fn set_homepage(&mut self, value: &str) {
        let value = value.trim();
        let normalized = if value.starts_with("low://") {
            crate::resolve::normalize_internal(value)
        } else if let Ok(parsed) = url::Url::parse(value) {
            // Домашняя страница может быть только http(s) или low:// — без javascript: и прочего.
            if !matches!(parsed.scheme(), "http" | "https") {
                return;
            }
            parsed.to_string()
        } else {
            // Не похоже ни на URL, ни на low:// — домашнюю страницу не трогаем.
            return;
        };
        self.disk.settings.homepage = normalized;
        self.save();
    }

    pub fn set_block_ads(&mut self, value: bool) {
        self.disk.settings.block_ads = value;
        self.save();
    }

    pub fn bookmarks(&self) -> &[Bookmark] {
        &self.disk.bookmarks
    }

    pub fn is_bookmarked(&self, url: &str) -> bool {
        self.disk.bookmarks.iter().any(|b| b.url == url)
    }

    /// Возвращает true, если страница добавлена; false, если убрана.
    pub fn toggle_bookmark(&mut self, title: &str, url: &str) -> bool {
        if let Some(index) = self.disk.bookmarks.iter().position(|b| b.url == url) {
            self.disk.bookmarks.remove(index);
            self.save();
            return false;
        }
        self.disk.bookmarks.insert(
            0,
            Bookmark {
                title: if title.trim().is_empty() {
                    url.to_string()
                } else {
                    title.trim().to_string()
                },
                url: url.to_string(),
            },
        );
        self.save();
        true
    }

    pub fn remove_bookmark(&mut self, url: &str) {
        if let Some(index) = self.disk.bookmarks.iter().position(|b| b.url == url) {
            self.disk.bookmarks.remove(index);
            self.save();
        }
    }

    pub fn clear_bookmarks(&mut self) {
        self.disk.bookmarks.clear();
        self.save();
    }

    pub fn history(&self) -> &[HistoryEntry] {
        &self.history
    }

    pub fn clear_history(&mut self) {
        self.history.clear();
    }

    pub fn push_history(&mut self, title: &str, url: &str) {
        if url.starts_with("low://") {
            return; // внутренние страницы не засоряют историю
        }
        let now = now_secs();
        if let Some(first) = self.history.first() {
            if first.url == url && now.saturating_sub(first.time) < 2 {
                return; // повторный пуш при обновлении той же страницы
            }
        }
        let title = if title.trim().is_empty() {
            url.to_string()
        } else {
            title.trim().to_string()
        };
        self.history.insert(
            0,
            HistoryEntry {
                title,
                url: url.to_string(),
                time: now,
            },
        );
        self.history.truncate(MAX_HISTORY);
    }

    /// Обновляет заголовок свежей записи истории (после document_title_changed).
    pub fn retitle_history(&mut self, url: &str, title: &str) {
        if let Some(entry) = self.history.iter_mut().find(|e| e.url == url) {
            if !title.trim().is_empty() {
                entry.title = title.trim().to_string();
            }
        }
    }

    fn save(&self) {
        let _ = self.write_snapshot();
    }

    fn write_snapshot(&self) -> std::io::Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, serde_json::to_vec_pretty(&self.disk)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn old_layout_gets_widths_and_invalid_sizes_are_clamped() {
        let old: TabLayout = serde_json::from_str(r#"{"edge":"left","compact":false}"#).unwrap();
        assert_eq!((old.sidebar_width, old.tab_width), (236, 214));
        let bounded = TabLayout {
            sidebar_width: 0,
            tab_width: u16::MAX,
            ..old
        }
        .normalized();
        assert_eq!((bounded.sidebar_width, bounded.tab_width), (160, 340));
    }
    #[test]
    fn legacy_layout() {
        let mut disk:OnDisk=serde_json::from_str(r#"{"settings":{"search":"brave","homepage":"low://home","block_ads":false},"bookmarks":[{"title":"Test","url":"https://example.org"}]}"#).unwrap();
        assert_eq!(disk.settings.layout, TabLayout::default());
        assert_eq!(disk.settings.power, crate::energy::Budget::default());
        disk.settings.layout = TabLayout {
            edge: Edge::Right,
            compact: false,
            sidebar_width: 320,
            tab_width: 140,
        };
        let saved: OnDisk = serde_json::from_str(&serde_json::to_string(&disk).unwrap()).unwrap();
        assert_eq!(saved.settings.layout, disk.settings.layout);
        assert_eq!(saved.bookmarks.len(), 1);
    }

    #[test]
    fn theme_migrates_and_keeps_other_preferences() {
        let mut disk: OnDisk = serde_json::from_str(
            r#"{"settings":{"search":"brave","homepage":"low://home","block_ads":false},"bookmarks":[{"title":"Test","url":"https://example.org"}]}"#,
        )
        .unwrap();
        assert_eq!(disk.settings.theme, Theme::Dark);
        disk.settings.theme = Theme::Light;
        let saved: OnDisk = serde_json::from_str(&serde_json::to_string(&disk).unwrap()).unwrap();
        assert_eq!(saved.settings.theme, Theme::Light);
        assert_eq!(saved.bookmarks.len(), 1);
        let mut settings = serde_json::to_value(saved.settings).unwrap();
        settings["theme"] = serde_json::json!("unsupported");
        let migrated: Settings = serde_json::from_value(settings).unwrap();
        assert_eq!(migrated.theme, Theme::Dark);
        assert_eq!(migrated.search, "brave");
        assert!(!migrated.block_ads);
        let mut store = Store::in_memory();
        assert!(store.set_theme(Theme::Light));
        assert_eq!(store.settings().theme, Theme::Light);
    }

    #[test]
    fn bad_power_setting_keeps_other_preferences() {
        let mut settings = serde_json::to_value(Settings::default()).unwrap();
        settings["search"] = "brave".into();
        for value in [
            serde_json::json!({"cpu":0}),
            serde_json::json!({"mode":"absent"}),
            serde_json::json!({"ram":-9}),
        ] {
            settings["power"] = value;
            let parsed: Settings = serde_json::from_value(settings.clone()).unwrap();
            assert_eq!(parsed.search, "brave");
            assert_eq!(parsed.power, crate::energy::Budget::default());
        }
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    #[test]
    fn persist_power_with_bookmarks() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::in_memory();
        let path = dir.path().join(FILE_NAME);
        store.path = Some(path.clone());
        store.toggle_bookmark("fixture", "https://example.org/");
        let b = crate::energy::Budget {
            mode: crate::energy::Mode::Adaptive,
            cpu: 8,
            ram: 768,
            discard: true,
        };
        assert!(store.set_power(b));
        let disk: OnDisk = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        assert_eq!(disk.settings.power, b);
        assert_eq!(disk.bookmarks.len(), 1);
    }

    #[test]
    fn bookmark_toggle_roundtrip() {
        let mut store = Store::in_memory();
        assert!(store.toggle_bookmark("example", "https://example.com"));
        assert!(store.is_bookmarked("https://example.com"));
        assert!(!store.toggle_bookmark("example", "https://example.com"));
        assert!(store.bookmarks().is_empty());
    }

    #[test]
    fn history_is_session_only_and_capped() {
        let mut store = Store::in_memory();
        for i in 0..350 {
            store.push_history(&format!("t{i}"), &format!("https://example.com/{i}"));
        }
        assert_eq!(store.history().len(), MAX_HISTORY);
        store.push_history("low", "low://home"); // внутренние страницы не пишутся
        assert_eq!(store.history().len(), MAX_HISTORY);
    }

    #[test]
    fn retitle_updates_first_matching_url() {
        let mut store = Store::in_memory();
        store.push_history("", "https://example.com/");
        store.retitle_history("https://example.com/", "Пример");
        assert_eq!(store.history()[0].title, "Пример");
    }
}
