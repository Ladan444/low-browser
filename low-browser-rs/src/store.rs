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

use crate::appearance::{AsciiArt, Palette};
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
    Custom,
}

impl Theme {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Dark => "dark",
            Self::Light => "light",
            Self::Custom => "custom",
        }
    }
}

fn read_theme<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Theme, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value::<Theme>(value).unwrap_or_default())
}

pub const MAX_HOME_NOTE_BYTES: usize = 2048;
const MAX_HOME_NOTE_REVISION: u64 = 9_007_199_254_740_991;

/// Local plain text, not credential storage. No Debug implementation.
#[derive(Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct HomeNote {
    enabled: bool,
    text: String,
    revision: u64,
}

impl HomeNote {
    pub fn enabled(&self) -> bool {
        self.enabled
    }
    pub fn text(&self) -> &str {
        &self.text
    }
    pub fn revision(&self) -> u64 {
        self.revision
    }

    fn valid_text(text: &str) -> bool {
        text.len() <= MAX_HOME_NOTE_BYTES
            && text
                .chars()
                .all(|c| !c.is_control() || matches!(c, '\n' | '\t'))
    }
    fn valid(&self) -> bool {
        Self::valid_text(&self.text) && self.revision <= MAX_HOME_NOTE_REVISION
    }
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
    #[serde(default, deserialize_with = "read_optional_bool")]
    pub bookmark_bar: bool,
    #[serde(default, deserialize_with = "read_optional_bool")]
    pub home_clock: bool,
    #[serde(default, deserialize_with = "read_home_note")]
    pub home_note: HomeNote,
    #[serde(default, deserialize_with = "read_theme")]
    pub theme: Theme,
    #[serde(default, deserialize_with = "read_palette")]
    pub custom_palette: Option<Palette>,
    #[serde(default, deserialize_with = "read_ascii")]
    pub ascii_art: Option<AsciiArt>,
    #[serde(default, deserialize_with = "read_home_backdrop")]
    pub home_backdrop: Option<crate::home_media::HomeBackdrop>,
    #[serde(default, deserialize_with = "read_home_animation")]
    pub home_animation: Option<crate::home_media::HomeAnimation>,
    #[serde(default, deserialize_with = "read_css_extension")]
    pub css_extension: Option<crate::css_extension::CssExtension>,
    #[serde(default, deserialize_with = "read_budget")]
    pub power: crate::energy::Budget,
}

fn read_optional_bool<'de, D: serde::Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    Ok(serde_json::Value::deserialize(d)?
        .as_bool()
        .unwrap_or(false))
}

fn read_home_note<'de, D: serde::Deserializer<'de>>(d: D) -> Result<HomeNote, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value::<HomeNote>(value)
        .ok()
        .filter(HomeNote::valid)
        .unwrap_or_default())
}

fn read_palette<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Palette>, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value::<Palette>(value)
        .ok()
        .filter(Palette::valid))
}

fn read_ascii<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<AsciiArt>, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value::<AsciiArt>(value)
        .ok()
        .filter(AsciiArt::valid))
}

fn read_home_backdrop<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<crate::home_media::HomeBackdrop>, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    // Native re-validation/re-encoding happens during deserialization.
    Ok(serde_json::from_value(value).ok())
}

fn read_home_animation<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<crate::home_media::HomeAnimation>, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value(value).ok())
}

fn read_css_extension<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<crate::css_extension::CssExtension>, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    Ok(
        serde_json::from_value::<crate::css_extension::CssExtension>(value)
            .ok()
            .filter(crate::css_extension::CssExtension::valid),
    )
}

impl Settings {
    /// Protocol pages need the widget switch, never note text or its revision.
    /// Keep the private text out of the protocol renderer's context entirely.
    pub(crate) fn for_internal_render(&self) -> Self {
        Self {
            search: self.search.clone(),
            homepage: self.homepage.clone(),
            block_ads: self.block_ads,
            layout: self.layout.clone(),
            bookmark_bar: self.bookmark_bar,
            home_clock: self.home_clock,
            home_note: HomeNote {
                enabled: self.home_note.enabled,
                ..HomeNote::default()
            },
            theme: self.theme,
            custom_palette: self.custom_palette.clone(),
            ascii_art: self.ascii_art.clone(),
            home_backdrop: self.home_backdrop.clone(),
            home_animation: self.home_animation.clone(),
            css_extension: self.css_extension.clone(),
            power: self.power,
        }
    }

    pub fn effective_theme(&self) -> Theme {
        if self.theme == Theme::Custom && self.custom_palette.as_ref().is_none_or(|p| !p.valid()) {
            Theme::Dark
        } else {
            self.theme
        }
    }

    pub fn active_palette(&self) -> Option<&Palette> {
        if self.effective_theme() == Theme::Custom {
            self.custom_palette.as_ref()
        } else {
            None
        }
    }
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
            bookmark_bar: false,
            home_clock: false,
            home_note: HomeNote::default(),
            theme: Theme::default(),
            custom_palette: None,
            ascii_art: None,
            home_backdrop: None,
            home_animation: None,
            css_extension: None,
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

#[derive(Serialize, Deserialize)]
struct OnDisk {
    #[serde(default = "schema_version")]
    version: u8,
    settings: Settings,
    bookmarks: Vec<Bookmark>,
}

const fn schema_version() -> u8 {
    1
}

impl Default for OnDisk {
    fn default() -> Self {
        Self {
            version: schema_version(),
            settings: Settings::default(),
            bookmarks: Vec::new(),
        }
    }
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

pub fn base_config_dir() -> PathBuf {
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

pub fn config_dir() -> PathBuf {
    crate::profiles::active_dir().unwrap_or_else(base_config_dir)
}

impl Store {
    pub fn load() -> Result<Self, String> {
        if crate::profiles::active_info().temporary {
            return Ok(Self {
                disk: OnDisk::default(),
                path: None,
                history: Vec::new(),
            });
        }
        Self::load_path(config_dir().join(FILE_NAME))
    }

    pub(crate) fn load_path(path: PathBuf) -> Result<Self, String> {
        let disk = match std::fs::read_to_string(&path) {
            Ok(raw) => serde_json::from_str::<OnDisk>(&raw)
                .map_err(|_| "Файл настроек повреждён; исходный файл сохранён. Другой профиль не будет открыт.".to_string())?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => OnDisk::default(),
            Err(_) => return Err("Невозможно прочитать настройки профиля; файл не изменён.".into()),
        };
        if disk.version != schema_version() {
            return Err("Неподдерживаемая версия настроек профиля; файл не изменён.".into());
        }
        Ok(Self {
            disk,
            path: Some(path),
            history: Vec::new(),
        })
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
    #[cfg(any(windows, target_os = "linux"))]
    pub fn set_power(&mut self, power: crate::energy::Budget) -> bool {
        self.disk.settings.power = power;
        self.write_snapshot().is_ok()
    }
    pub fn set_theme(&mut self, theme: Theme) -> bool {
        if theme == Theme::Custom
            && self
                .disk
                .settings
                .custom_palette
                .as_ref()
                .is_none_or(|p| !p.valid())
        {
            return false;
        }
        let old = self.disk.settings.theme;
        self.disk.settings.theme = theme;
        if self.write_snapshot().is_ok() {
            true
        } else {
            self.disk.settings.theme = old;
            false
        }
    }

    pub fn set_custom_palette(&mut self, palette: Option<Palette>) -> bool {
        if palette.as_ref().is_some_and(|p| !p.valid()) {
            return false;
        }
        let old = self.disk.settings.clone();
        self.disk.settings.theme = if palette.is_some() {
            Theme::Custom
        } else {
            Theme::Dark
        };
        self.disk.settings.custom_palette = palette;
        if self.write_snapshot().is_ok() {
            true
        } else {
            self.disk.settings = old;
            false
        }
    }

    pub fn set_ascii_art(&mut self, art: Option<AsciiArt>) -> bool {
        if art.as_ref().is_some_and(|a| !a.valid()) {
            return false;
        }
        let old = std::mem::replace(&mut self.disk.settings.ascii_art, art);
        if self.write_snapshot().is_ok() {
            true
        } else {
            self.disk.settings.ascii_art = old;
            false
        }
    }

    pub fn set_home_note_enabled(&mut self, enabled: bool) -> bool {
        let old = self.disk.settings.home_note.enabled;
        self.disk.settings.home_note.enabled = enabled;
        if self.write_snapshot().is_ok() {
            true
        } else {
            self.disk.settings.home_note.enabled = old;
            false
        }
    }

    /// Optimistic revision prevents stale drafts in other local Home tabs
    /// from silently overwriting the user's latest note. Temporary Store has
    /// no disk path: its existing snapshot operation stays memory-only.
    pub fn save_home_note(&mut self, revision: u64, text: &str) -> Result<u64, &'static str> {
        let note = &mut self.disk.settings.home_note;
        if !note.enabled {
            return Err("Виджет заметки выключен.");
        }
        if !HomeNote::valid_text(text) {
            return Err(
                "Заметка превышает 2048 байт или содержит недопустимые управляющие символы.",
            );
        }
        if revision != note.revision {
            return Err("Заметка изменилась в другой вкладке. Скопируйте черновик и откройте сохранённую заметку заново.");
        }
        let next = note
            .revision
            .checked_add(1)
            .filter(|v| *v <= MAX_HOME_NOTE_REVISION)
            .ok_or("Не удалось обновить версию заметки.")?;
        let old = std::mem::replace(&mut note.text, text.to_owned());
        note.revision = next;
        if self.write_snapshot().is_ok() {
            Ok(next)
        } else {
            self.disk.settings.home_note.text = old;
            self.disk.settings.home_note.revision = revision;
            Err("Не удалось сохранить локальную заметку.")
        }
    }

    pub fn set_home_backdrop(&mut self, backdrop: Option<crate::home_media::HomeBackdrop>) -> bool {
        let old = std::mem::replace(&mut self.disk.settings.home_backdrop, backdrop);
        if self.write_snapshot().is_ok() {
            true
        } else {
            self.disk.settings.home_backdrop = old;
            false
        }
    }

    pub fn set_home_animation(
        &mut self,
        animation: Option<crate::home_media::HomeAnimation>,
    ) -> bool {
        let old = std::mem::replace(&mut self.disk.settings.home_animation, animation);
        if self.write_snapshot().is_ok() {
            true
        } else {
            self.disk.settings.home_animation = old;
            false
        }
    }

    pub fn set_css_extension(
        &mut self,
        package: Option<crate::css_extension::CssExtension>,
    ) -> bool {
        if package.as_ref().is_some_and(|p| !p.valid()) {
            return false;
        }
        let old = std::mem::replace(&mut self.disk.settings.css_extension, package);
        if self.write_snapshot().is_ok() {
            true
        } else {
            self.disk.settings.css_extension = old;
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

    pub fn set_home_clock(&mut self, enabled: bool) -> bool {
        let old = self.disk.settings.home_clock;
        self.disk.settings.home_clock = enabled;
        if self.write_snapshot().is_ok() {
            true
        } else {
            self.disk.settings.home_clock = old;
            false
        }
    }

    pub fn set_bookmark_bar(&mut self, enabled: bool) -> bool {
        let old = self.disk.settings.bookmark_bar;
        self.disk.settings.bookmark_bar = enabled;
        if self.write_snapshot().is_ok() {
            true
        } else {
            self.disk.settings.bookmark_bar = old;
            false
        }
    }

    // Keep sync payload and the number of focusable buttons bounded. The
    // separate Bookmarks page always remains available for the full list.
    pub fn bookmark_bar_links(&self) -> Vec<Bookmark> {
        if !self.disk.settings.bookmark_bar {
            return Vec::new();
        }
        let mut known = std::collections::HashSet::new();
        self.disk
            .bookmarks
            .iter()
            .filter_map(|b| {
                let url = if b.url.starts_with("low://")
                    && crate::ipc_policy::page_source(&b.url, false)
                        != crate::ipc_policy::Source::Untrusted
                {
                    b.url.trim_end_matches('/').to_owned()
                } else if (b.url.starts_with("https://") || b.url.starts_with("http://"))
                    && !b.url.contains('\\')
                    && !b.url.chars().any(char::is_whitespace)
                    && b.url.split_once("://").is_some_and(|(_, rest)| {
                        !rest
                            .split(['/', '?', '#'])
                            .next()
                            .unwrap_or("")
                            .contains('@')
                    })
                {
                    crate::bookmark_import::normalized_url(&b.url)?
                } else {
                    return None;
                };
                if !known.insert(url.clone()) {
                    return None;
                }
                Some(Bookmark {
                    title: crate::bookmark_import::clean_title(&b.title, &url),
                    url,
                })
            })
            .take(24)
            .collect()
    }

    /// Revalidate and merge rather than toggling or replacing existing items.
    /// If the durable snapshot fails, roll back the entire import.
    pub fn import_bookmarks(&mut self, incoming: &[Bookmark]) -> Result<usize, &'static str> {
        use crate::bookmark_import::{clean_title, normalized_url, MAX_TOTAL};
        let mut known: std::collections::HashSet<String> = self
            .disk
            .bookmarks
            .iter()
            .filter_map(|b| normalized_url(&b.url))
            .collect();
        let mut additions = Vec::new();
        for bookmark in incoming {
            let Some(url) = normalized_url(&bookmark.url) else {
                continue;
            };
            if known.insert(url.clone()) {
                additions.push(Bookmark {
                    title: clean_title(&bookmark.title, &url),
                    url,
                });
            }
        }
        if self.disk.bookmarks.len().saturating_add(additions.len()) > MAX_TOTAL {
            return Err("Лимит закладок превышен; ничего не изменено.");
        }
        let original_len = self.disk.bookmarks.len();
        let count = additions.len();
        if count == 0 {
            return Ok(0);
        }
        self.disk.bookmarks.extend(additions);
        if self.write_snapshot().is_err() {
            self.disk.bookmarks.truncate(original_len);
            return Err("Не удалось сохранить импорт; существующие закладки не изменены.");
        }
        Ok(count)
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
        let parent = path
            .parent()
            .ok_or_else(|| std::io::Error::other("missing state directory"))?;
        std::fs::create_dir_all(parent)?;
        // Write the complete new snapshot before atomically replacing the old one.
        let mut file = tempfile::NamedTempFile::new_in(parent)?;
        serde_json::to_writer_pretty(&mut file, &self.disk)?;
        file.as_file().sync_all()?;
        file.persist(path).map_err(|error| error.error)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bookmark_import_merges_idempotently_and_rolls_back() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("state.json");
        let mut store = Store::load_path(path.clone()).unwrap();
        store.toggle_bookmark("Original", "https://existing.test/");
        let links = vec![
            Bookmark {
                title: "New".into(),
                url: "https://new.test".into(),
            },
            Bookmark {
                title: "Overwrite?".into(),
                url: "https://existing.test".into(),
            },
        ];
        assert_eq!(store.import_bookmarks(&links).unwrap(), 1);
        assert_eq!(store.import_bookmarks(&links).unwrap(), 0);
        let reopened = Store::load_path(path.clone()).unwrap();
        assert_eq!(reopened.bookmarks().len(), 2);
        assert_eq!(reopened.bookmarks()[0].title, "Original");
        // Force a failed atomic snapshot without deleting the prior data.
        let before = std::fs::read(&path).unwrap();
        let invalid_path = root.path().join("blocked");
        std::fs::create_dir(&invalid_path).unwrap();
        store.path = Some(invalid_path);
        let new = vec![Bookmark {
            title: "Another".into(),
            url: "https://another.test".into(),
        }];
        assert!(store.import_bookmarks(&new).is_err());
        assert_eq!(store.bookmarks().len(), 2);
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }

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
    fn corrupted_and_future_profile_state_is_not_overwritten() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join(FILE_NAME);
        for raw in [
            "{bad json",
            r#"{"version":99,"settings":{"search":"brave","homepage":"low://home","block_ads":true},"bookmarks":[]}"#,
        ] {
            std::fs::write(&path, raw).unwrap();
            assert!(Store::load_path(path.clone()).is_err());
            assert_eq!(std::fs::read_to_string(&path).unwrap(), raw);
        }
        std::fs::write(&path, r#"{"settings":{"search":"brave","homepage":"low://home","block_ads":true},"bookmarks":[]}"#).unwrap();
        let store = Store::load_path(path).unwrap();
        assert_eq!(store.settings().search, "brave");
    }

    #[test]
    fn independent_profile_stores_do_not_share_bookmarks() {
        use crate::profiles::{ProfileSession, Selection};
        let root = tempfile::tempdir().unwrap();
        let a = ProfileSession::open(root.path(), Selection::Named("work".into())).unwrap();
        let b = ProfileSession::open(root.path(), Selection::Named("personal".into())).unwrap();
        let mut sa = Store::load_path(a.path().join(FILE_NAME)).unwrap();
        let sb = Store::load_path(b.path().join(FILE_NAME)).unwrap();
        sa.toggle_bookmark("synthetic", "https://example.org/");
        assert!(sb.bookmarks().is_empty());
        drop(sa);
        drop(sb);
        assert!(Store::load_path(a.path().join(FILE_NAME))
            .unwrap()
            .is_bookmarked("https://example.org/"));
        assert!(!Store::load_path(b.path().join(FILE_NAME))
            .unwrap()
            .is_bookmarked("https://example.org/"));
        a.close().unwrap();
        b.close().unwrap();
    }

    #[test]
    fn home_clock_defaults_off_and_persists_only_in_its_profile() {
        use crate::profiles::{ProfileSession, Selection};
        let root = tempfile::tempdir().unwrap();
        let a = ProfileSession::open(root.path(), Selection::Named("clock-a".into())).unwrap();
        let b = ProfileSession::open(root.path(), Selection::Named("clock-b".into())).unwrap();
        let ap = a.path().join(FILE_NAME);
        let bp = b.path().join(FILE_NAME);
        let mut sa = Store::load_path(ap.clone()).unwrap();
        let sb = Store::load_path(bp.clone()).unwrap();
        assert!(!sa.settings().home_clock && !sb.settings().home_clock);
        sa.toggle_bookmark("Original", "https://example.test/");
        assert!(sa.set_home_clock(true));
        drop(sa);
        drop(sb);
        let mut sa = Store::load_path(ap.clone()).unwrap();
        assert!(sa.settings().home_clock);
        assert!(sa.is_bookmarked("https://example.test/"));
        assert!(!Store::load_path(bp).unwrap().settings().home_clock);
        assert!(sa.set_home_clock(false));
        drop(sa);
        assert!(!Store::load_path(ap).unwrap().settings().home_clock);
        let legacy = serde_json::from_str::<Settings>(
            r#"{"search":"brave","homepage":"low://home","block_ads":true}"#,
        )
        .unwrap();
        assert!(!legacy.home_clock);
        let malformed = serde_json::from_str::<Settings>(
            r#"{"search":"brave","homepage":"low://home","block_ads":true,"home_clock":"true"}"#,
        )
        .unwrap();
        assert!(!malformed.home_clock);
        a.close().unwrap();
        b.close().unwrap();
    }

    #[test]
    fn bookmark_bar_is_opt_in_profile_local_and_validates_legacy_links() {
        let root = tempfile::tempdir().unwrap();
        let a = root.path().join("a.json");
        let b = root.path().join("b.json");
        let mut first = Store::load_path(a.clone()).unwrap();
        let second = Store::load_path(b.clone()).unwrap();
        for url in [
            "javascript:alert(1)",
            "data:text/html,test",
            "file:///tmp/test",
            "https://user:pass@example.org/",
            "https://@example.org/",
            "https:example.org",
            "low://evil",
            "low://help?unsafe=1",
            "https://example.org/",
            "low://help",
        ] {
            first.toggle_bookmark("<unsafe>", url);
        }
        assert!(!first.settings().bookmark_bar);
        assert!(first.bookmark_bar_links().is_empty());
        assert!(first.set_bookmark_bar(true));
        let links = first.bookmark_bar_links();
        assert_eq!(
            links.iter().map(|b| b.url.as_str()).collect::<Vec<_>>(),
            ["low://help", "https://example.org/"]
        );
        assert_eq!(links[0].title, "<unsafe>");
        assert!(second.bookmark_bar_links().is_empty());
        assert!(!Store::load_path(b).unwrap().settings().bookmark_bar);
        let mut first = Store::load_path(a).unwrap();
        assert!(first.settings().bookmark_bar);
        assert!(first.bookmark_bar_links() == links);
        assert!(first.set_bookmark_bar(false));
        assert!(first.bookmark_bar_links().is_empty());
        assert_eq!(first.bookmarks().len(), 10);
        let legacy = serde_json::from_str::<Settings>(
            r#"{"search":"brave","homepage":"low://home","block_ads":true}"#,
        )
        .unwrap();
        assert!(!legacy.bookmark_bar);
        let invalid = serde_json::from_str::<Settings>(
            r#"{"search":"brave","homepage":"low://home","block_ads":true,"bookmark_bar":"true"}"#,
        )
        .unwrap();
        assert!(!invalid.bookmark_bar);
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
    fn appearance_persists_atomically_without_losing_bookmarks() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        let mut store = Store::in_memory();
        store.path = Some(path.clone());
        store.toggle_bookmark("fixture", "https://example.org/");
        let mut palette = Palette::preset(false);
        palette.accent = "#aaffcc".into();
        assert!(store.set_custom_palette(Some(palette.clone())));
        let art = AsciiArt {
            rows: vec![" .,:;irsXA25hM#@".into()],
        };
        assert!(store.set_ascii_art(Some(art.clone())));
        let disk_before_invalid = std::fs::read(&path).unwrap();
        let disk: OnDisk = serde_json::from_slice(&disk_before_invalid).unwrap();
        assert_eq!(disk.settings.effective_theme(), Theme::Custom);
        assert_eq!(disk.settings.custom_palette, Some(palette));
        assert_eq!(disk.settings.ascii_art, Some(art));
        assert_eq!(disk.bookmarks.len(), 1);
        assert!(!store.set_ascii_art(Some(AsciiArt {
            rows: vec!["<script>1234".into()]
        })));
        assert_eq!(std::fs::read(&path).unwrap(), disk_before_invalid);
        assert!(store.set_theme(Theme::Light));
        assert!(store.settings().custom_palette.is_some());
        assert!(store.set_theme(Theme::Custom));
        assert!(store.set_custom_palette(None));
        assert!(store.set_ascii_art(None));
        let disk: OnDisk = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(disk.settings.effective_theme(), Theme::Dark);
        assert!(disk.settings.custom_palette.is_none());
        assert!(disk.settings.ascii_art.is_none());
        assert_eq!(disk.bookmarks.len(), 1);
    }

    #[test]
    fn home_note_bound_plain_text_persists_per_profile_and_revision() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let path = a.path().join(FILE_NAME);
        let mut first = Store::load_path(path.clone()).unwrap();
        assert!(!first.settings().home_note.enabled());
        assert!(first.settings().home_note.text().is_empty());
        assert!(first.save_home_note(0, "synthetic note").is_err());
        assert!(first.set_home_note_enabled(true));
        let text = "\nSynthetic <script>alert('fixture')</script>\nПример";
        assert_eq!(first.save_home_note(0, text).unwrap(), 1);
        assert!(first.save_home_note(0, "stale fixture").is_err());
        assert!(first
            .save_home_note(1, &"a".repeat(MAX_HOME_NOTE_BYTES + 1))
            .is_err());
        assert!(first.save_home_note(1, "bad\0control").is_err());
        assert!(first.save_home_note(1, &"я".repeat(1025)).is_err());
        let public = first.settings().for_internal_render();
        assert!(public.home_note.enabled());
        assert!(public.home_note.text().is_empty());
        assert_eq!(public.home_note.revision(), 0);
        let mut reopened = Store::load_path(path.clone()).unwrap();
        assert!(reopened.settings().home_note.text() == text);
        assert_eq!(reopened.settings().home_note.revision(), 1);
        let other = Store::load_path(b.path().join(FILE_NAME)).unwrap();
        assert!(!other.settings().home_note.enabled());
        assert!(other.settings().home_note.text().is_empty());
        assert!(reopened.set_home_note_enabled(false));
        assert!(reopened.save_home_note(1, "").is_err());
        assert!(reopened.settings().home_note.text() == text);
        assert!(reopened.set_home_note_enabled(true));
        assert_eq!(reopened.save_home_note(1, "").unwrap(), 2);
        let cleared = Store::load_path(path).unwrap();
        assert!(cleared.settings().home_note.text().is_empty());
        assert_eq!(cleared.settings().home_note.revision(), 2);

        // Temporary Store uses path=None; nothing is written even when enabled.
        let mut temporary = Store::in_memory();
        assert!(temporary.set_home_note_enabled(true));
        assert!(temporary.save_home_note(0, "temporary synthetic").is_ok());
        assert!(temporary.path.is_none());
        assert!(Store::in_memory().settings().home_note.text().is_empty());
    }

    #[test]
    fn malformed_home_note_is_ignored_without_losing_other_preferences() {
        let mut value = serde_json::to_value(Settings::default()).unwrap();
        value["search"] = "brave".into();
        value["home_note"] = serde_json::json!({"enabled":true,"text":"a".repeat(MAX_HOME_NOTE_BYTES+1),"revision":0});
        let settings: Settings = serde_json::from_value(value).unwrap();
        assert_eq!(settings.search, "brave");
        assert!(!settings.home_note.enabled());
        assert!(settings.home_note.text().is_empty());
    }

    #[test]
    fn home_media_persists_per_profile_and_reset_preserves_ascii() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let mut first = Store::load_path(a.path().join(FILE_NAME)).unwrap();
        let other_path = b.path().join(FILE_NAME);
        let art = AsciiArt {
            rows: vec![" .,:;irsXA25hM#@".into()],
        };
        assert!(first.set_ascii_art(Some(art.clone())));
        first.toggle_bookmark("fixture", "https://example.test/");
        assert!(first.set_home_backdrop(
            Some(
                crate::home_media::HomeBackdrop::from_image(
                    &crate::home_media::synthetic_png_fixture()
                )
                .unwrap()
            )
        ));
        assert!(first.set_home_animation(Some(
            crate::home_media::HomeAnimation::from_gif(&crate::home_media::synthetic_gif_fixture())
                .unwrap()
        )));
        let mut reopened = Store::load_path(a.path().join(FILE_NAME)).unwrap();
        assert_eq!(reopened.settings().ascii_art, Some(art.clone()));
        assert!(reopened
            .settings()
            .home_backdrop
            .as_ref()
            .unwrap()
            .image_data()
            .is_some());
        assert_eq!(
            reopened
                .settings()
                .home_animation
                .as_ref()
                .unwrap()
                .frame_count(),
            4
        );
        assert!(Store::load_path(other_path.clone())
            .unwrap()
            .settings()
            .home_animation
            .is_none());
        assert!(Store::load_path(other_path)
            .unwrap()
            .settings()
            .home_backdrop
            .is_none());
        let serialized = std::fs::read_to_string(a.path().join(FILE_NAME)).unwrap();
        assert!(!serialized.contains(&crate::home_media::synthetic_gif_fixture()));
        assert!(reopened.set_home_animation(None));
        assert!(reopened.set_home_backdrop(None));
        let saved = Store::load_path(a.path().join(FILE_NAME)).unwrap();
        assert_eq!(saved.settings().ascii_art, Some(art));
        assert!(saved.settings().home_animation.is_none());
        assert!(saved.settings().home_backdrop.is_none());
        assert_eq!(saved.bookmarks().len(), 1);
    }

    #[test]
    fn malformed_home_media_is_ignored_without_losing_other_preferences() {
        let mut value = serde_json::to_value(Settings::default()).unwrap();
        value["search"] = "brave".into();
        value["home_backdrop"] =
            serde_json::json!({"kind":"color","color":"red;url(https://fixture.invalid)"});
        value["home_animation"] = serde_json::json!([{"image":{"width":320,"height":240,"png":"not-png"},"delay_ms":100}]);
        let settings: Settings = serde_json::from_value(value).unwrap();
        assert_eq!(settings.search, "brave");
        assert!(settings.home_backdrop.is_none());
        assert!(settings.home_animation.is_none());
    }

    #[test]
    fn malformed_appearance_falls_back_without_erasing_other_state() {
        let mut value = serde_json::to_value(Settings::default()).unwrap();
        value["search"] = "brave".into();
        value["theme"] = "custom".into();
        value["custom_palette"] = serde_json::json!({"version":1,"css":"<script>"});
        value["ascii_art"] = serde_json::json!({"rows":["<script>1234"]});
        let settings: Settings = serde_json::from_value(value).unwrap();
        assert_eq!(settings.effective_theme(), Theme::Dark);
        assert_eq!(settings.search, "brave");
        assert!(settings.custom_palette.is_none());
        assert!(settings.ascii_art.is_none());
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
