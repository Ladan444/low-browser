//! Local profile boundaries. Each application process owns exactly one profile.
//! Never fall back to another profile directory on a failure.
use std::{
    fs::{self, File, OpenOptions},
    path::{Path, PathBuf},
    process::Command,
    sync::{Mutex, OnceLock},
};

const DEFAULT: &str = "default";
const LOCK: &str = ".profile.lock";
const TEMP_MARKER: &str = ".low-temporary-v1";
const TEMP_MAGIC: &[u8] = b"LOW temporary profile v1\n";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Selection {
    Default,
    Named(String),
    Temporary,
}

impl Selection {
    pub fn from_id(id: &str) -> Result<Self, String> {
        if id == DEFAULT {
            Ok(Self::Default)
        } else if valid_id(id) {
            Ok(Self::Named(id.to_string()))
        } else {
            Err("Идентификатор профиля: 1–32 строчных латинских букв, цифр, дефисов или подчёркиваний; первый знак — буква или цифра.".into())
        }
    }
}

fn valid_id(id: &str) -> bool {
    let b = id.as_bytes();
    !b.is_empty()
        && b.len() <= 32
        && b[0].is_ascii_alphanumeric()
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'-' | b'_'))
        && id != DEFAULT
}

fn io_text(error: std::io::Error) -> String {
    format!("Ошибка каталога профиля: {}", error.kind())
}

fn directory(path: &Path) -> Result<PathBuf, String> {
    let md = fs::symlink_metadata(path).map_err(io_text)?;
    if !md.is_dir() || md.file_type().is_symlink() {
        return Err("Каталог профиля не является обычным каталогом.".into());
    }
    fs::canonicalize(path).map_err(io_text)
}

// The parent is already canonical. Reject aliases/junctions escaping it.
fn child_directory(parent: &Path, name: &str, create: bool) -> Result<PathBuf, String> {
    let path = parent.join(name);
    if create {
        match fs::create_dir(&path) {
            Ok(()) => (),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => (),
            Err(e) => return Err(io_text(e)),
        }
    }
    let canonical = directory(&path)?;
    if canonical.parent() != Some(parent) || canonical.file_name() != path.file_name() {
        return Err("Небезопасный путь профиля: каталог ссылается на другое место.".into());
    }
    Ok(canonical)
}

/// WebView2 handles a Win32 DOS/UNC path differently from the verbatim
/// Win32 path returned by Rust canonicalize. In the native control, the
/// latter did not create an encrypted Cookie DB, while the default UDF did.
/// Retain the canonical path for validation/locks/cleanup, and convert only
/// at the WebView2 boundary. Never guess or open another folder.
#[cfg(windows)]
pub fn native_webview_path(canonical: &Path) -> Result<PathBuf, String> {
    use std::{
        ffi::OsString,
        path::{Component, Prefix},
    };
    let mut parts = canonical.components();
    let Some(Component::Prefix(prefix)) = parts.next() else {
        return Err("WebView2 требует абсолютный проверенный путь профиля.".into());
    };
    let mut normal = match prefix.kind() {
        Prefix::VerbatimDisk(drive) | Prefix::Disk(drive) => {
            PathBuf::from(format!("{}:\\", drive as char))
        }
        Prefix::VerbatimUNC(server, share) | Prefix::UNC(server, share) => {
            let mut unc = OsString::from(r"\\");
            unc.push(server);
            unc.push(r"\");
            unc.push(share);
            unc.push(r"\");
            PathBuf::from(unc)
        }
        _ => return Err("Этот формат пути профиля не поддерживается WebView2.".into()),
    };
    for part in parts {
        match part {
            Component::RootDir => (),
            Component::Normal(name) => normal.push(name),
            _ => return Err("Небезопасный путь профиля WebView2.".into()),
        }
    }
    // Ordinary Win32 path normalization may change trailing dots/spaces or
    // other components. Require the exact same already validated directory.
    if fs::canonicalize(&normal).map_err(io_text)? != canonical {
        return Err("Путь WebView2 указывает не на проверенный каталог профиля.".into());
    }
    Ok(normal)
}

#[cfg(not(windows))]
pub fn native_webview_path(canonical: &Path) -> Result<PathBuf, String> {
    Ok(canonical.to_path_buf())
}

fn ordinary_file(parent: &Path, name: &str) -> Result<(), String> {
    let path = parent.join(name);
    let meta = match fs::symlink_metadata(&path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(io_text(e)),
    };
    if !meta.is_file() || meta.file_type().is_symlink() {
        return Err("Небезопасный файл профиля: ссылка или специальный файл.".into());
    }
    if fs::canonicalize(path).map_err(io_text)?.parent() != Some(parent) {
        return Err("Небезопасный путь файла профиля.".into());
    }
    Ok(())
}

fn acquire_lock(path: &Path) -> Result<File, String> {
    ordinary_file(path, LOCK)?;
    let handle = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path.join(LOCK))
        .map_err(io_text)?;
    handle.try_lock().map_err(|_| {
        "Профиль уже открыт или его невозможно заблокировать. Данные не будут открыты в другом профиле.".to_string()
    })?;
    Ok(handle)
}

#[derive(Clone, Debug)]
pub struct ProfileInfo {
    pub id: String,
    pub label: String,
    pub temporary: bool,
}

pub struct ProfileSession {
    base: PathBuf,
    path: PathBuf,
    webview: PathBuf,
    chrome: PathBuf,
    info: ProfileInfo,
    lock: File,
    temp: Option<tempfile::TempDir>,
}

impl ProfileSession {
    pub fn open(base: &Path, selection: Selection) -> Result<Self, String> {
        fs::create_dir_all(base).map_err(io_text)?;
        let base = fs::canonicalize(base).map_err(io_text)?;
        if !base.is_dir() {
            return Err("Некорректный основной каталог LOW.".into());
        }
        let (path, info, temp) = match selection {
            Selection::Default => (
                base.clone(),
                ProfileInfo {
                    id: DEFAULT.into(),
                    label: "Основной".into(),
                    temporary: false,
                },
                None,
            ),
            Selection::Named(id) => {
                if !valid_id(&id) {
                    return Err("Недопустимый идентификатор профиля.".into());
                }
                let parent = child_directory(&base, "profiles", true)?;
                let path = child_directory(&parent, &format!("p-{id}"), true)?;
                (
                    path,
                    ProfileInfo {
                        label: id.clone(),
                        id,
                        temporary: false,
                    },
                    None,
                )
            }
            Selection::Temporary => {
                let parent = child_directory(&base, "temporary", true)?;
                let temp = tempfile::Builder::new()
                    .prefix("session-")
                    .tempdir_in(&parent)
                    .map_err(io_text)?;
                let path = directory(temp.path())?;
                if path.parent() != Some(parent.as_path()) {
                    return Err("Не удалось создать изолированный временный каталог.".into());
                }
                (
                    path,
                    ProfileInfo {
                        id: "temporary".into(),
                        label: "Временный".into(),
                        temporary: true,
                    },
                    Some(temp),
                )
            }
        };
        let lock = acquire_lock(&path)?;
        if temp.is_some() {
            fs::write(path.join(TEMP_MARKER), TEMP_MAGIC).map_err(io_text)?;
        }
        ordinary_file(&path, "state.json")?;
        ordinary_file(&path, "blocklist.txt")?;
        let webview = child_directory(&path, "webview", true)?;
        let chrome = child_directory(&path, "chrome-webview", true)?;
        Ok(Self {
            base,
            path,
            webview,
            chrome,
            info,
            lock,
            temp,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn webview_dir(&self) -> &Path {
        &self.webview
    }

    pub fn info(&self) -> &ProfileInfo {
        &self.info
    }

    #[cfg(windows)]
    fn defer(self) {
        let Self { lock, temp, .. } = self;
        if let Some(temp) = temp {
            let _ = temp.keep();
        }
        drop(lock);
    }

    pub fn close(self) -> Result<(), String> {
        let Self {
            base,
            path,
            lock,
            temp,
            ..
        } = self;
        drop(lock);
        if let Some(temp) = temp {
            // Keep the marker until the engine's data subtree is removed. If
            // Windows still holds a file, a later launch can identify the
            // abandoned, never-reused directory without guessing.
            let kept = temp.keep();
            if kept != path {
                return Err("Неожиданный временный каталог.".into());
            }
            let parent = child_directory(&base, "temporary", false)?;
            for _ in 0..15 {
                if remove_temporary(&parent, &path).is_ok() {
                    return Ok(());
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            return Err("Временная папка остаётся занятой движком; LOW повторит очистку при следующем запуске.".into());
        }
        Ok(())
    }
}

fn remove_temporary(parent: &Path, path: &Path) -> Result<(), String> {
    if path.parent() != Some(parent)
        || !path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with("session-"))
    {
        return Err("Неизвестный временный каталог.".into());
    }
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(io_text(e)),
        Ok(meta) if !meta.is_dir() || meta.file_type().is_symlink() => {
            return Err("Небезопасный временный каталог.".into())
        }
        _ => (),
    }
    if fs::canonicalize(path).map_err(io_text)? != path {
        return Err("Временная папка указывает на другой каталог.".into());
    }
    ordinary_file(path, TEMP_MARKER)?;
    if fs::read(path.join(TEMP_MARKER)).ok().as_deref() != Some(TEMP_MAGIC) {
        return Err("Неизвестная временная папка; удаление запрещено.".into());
    }
    for name in ["webview", "chrome-webview"] {
        let data = path.join(name);
        if data.exists() {
            let data = child_directory(path, name, false)?;
            fs::remove_dir_all(&data).map_err(io_text)?;
        }
    }
    fs::remove_dir_all(path).map_err(io_text)
}

// Best effort after abnormal exit. Never delete an unmarked or currently locked session.
fn clean_abandoned(base: &Path, active_path: &Path) {
    let Ok(parent) = child_directory(base, "temporary", false) else {
        return;
    };
    let Ok(entries) = fs::read_dir(&parent) else {
        return;
    };
    for entry in entries.flatten() {
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if !name.starts_with("session-") {
            continue;
        }
        let Ok(path) = child_directory(&parent, &name, false) else {
            continue;
        };
        if path == active_path {
            continue;
        }
        if ordinary_file(&path, TEMP_MARKER).is_err()
            || fs::read(path.join(TEMP_MARKER)).ok().as_deref() != Some(TEMP_MAGIC)
        {
            continue;
        }
        // Marker creation happens after lock acquisition for active temporary sessions.
        let Ok(lock) = acquire_lock(&path) else {
            continue;
        };
        drop(lock);
        let _ = remove_temporary(&parent, &path);
    }
}

static ACTIVE: OnceLock<Mutex<Option<ProfileSession>>> = OnceLock::new();

pub fn initialize(base: &Path, selection: Selection) -> Result<(), String> {
    let session = ProfileSession::open(base, selection)?;
    clean_abandoned(&session.base, session.path()); // The active temporary session holds its lock.
    ACTIVE
        .set(Mutex::new(Some(session)))
        .map_err(|_| "Профиль уже инициализирован.".into())
}

pub fn active_info() -> ProfileInfo {
    ACTIVE
        .get()
        .and_then(|a| {
            a.lock()
                .ok()
                .and_then(|s| s.as_ref().map(|p| p.info().clone()))
        })
        .unwrap_or(ProfileInfo {
            id: DEFAULT.into(),
            label: "Основной".into(),
            temporary: false,
        })
}

/// Capture the locked profile identity and directory in one snapshot.
/// Avoid the default-info fallback and separate lock acquisitions for vault access.
pub(crate) fn active_vault_identity() -> Option<(ProfileInfo, PathBuf)> {
    ACTIVE.get().and_then(|a| {
        a.lock().ok().and_then(|s| {
            s.as_ref()
                .map(|p| (p.info().clone(), p.path().to_path_buf()))
        })
    })
}

pub fn active_dir() -> Option<PathBuf> {
    ACTIVE.get().and_then(|a| {
        a.lock()
            .ok()
            .and_then(|s| s.as_ref().map(|p| p.path().to_path_buf()))
    })
}

pub fn active_webview_dir() -> Option<PathBuf> {
    ACTIVE.get().and_then(|a| {
        a.lock()
            .ok()
            .and_then(|s| s.as_ref().map(|p| p.webview_dir().to_path_buf()))
    })
}

pub fn active_chrome_dir() -> Option<PathBuf> {
    ACTIVE.get().and_then(|a| {
        a.lock()
            .ok()
            .and_then(|s| s.as_ref().map(|p| p.chrome.clone()))
    })
}

fn active_base() -> Result<PathBuf, String> {
    ACTIVE
        .get()
        .and_then(|a| {
            a.lock()
                .ok()
                .and_then(|s| s.as_ref().map(|p| p.base.clone()))
        })
        .ok_or_else(|| "Активный профиль недоступен.".to_string())
}

pub fn shutdown() {
    if let Some(active) = ACTIVE.get() {
        if let Ok(mut session) = active.lock() {
            if let Some(session) = session.take() {
                if let Err(error) = session.close() {
                    eprintln!("{error}");
                }
            }
        }
    }
}

#[cfg(windows)]
pub fn shutdown_deferred() {
    if let Some(active) = ACTIVE.get() {
        if let Ok(mut session) = active.lock() {
            if let Some(session) = session.take() {
                session.defer();
            }
        }
    }
}

pub fn available_profiles() -> Vec<(String, String)> {
    let mut list = vec![(DEFAULT.into(), "Основной".into())];
    let Ok(base) = active_base() else { return list };
    let Ok(parent) = child_directory(&base, "profiles", false) else {
        return list;
    };
    let Ok(entries) = fs::read_dir(&parent) else {
        return list;
    };
    for entry in entries.flatten() {
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let Some(id) = name.strip_prefix("p-").filter(|id| valid_id(id)) else {
            continue;
        };
        if child_directory(&parent, &name, false).is_ok() {
            list.push((id.into(), id.into()));
        }
    }
    list[1..].sort();
    list
}

pub fn launch_named(id: &str, create: bool) -> Result<(), String> {
    let selection = Selection::from_id(id)?;
    let base = active_base()?;
    match selection {
        Selection::Default if create => return Err("Основной профиль уже существует.".into()),
        Selection::Default => {
            drop(acquire_lock(&base)?);
        }
        Selection::Named(ref id) => {
            let parent = child_directory(&base, "profiles", create)?;
            let name = format!("p-{id}");
            if create {
                // Explicit creation must not silently overwrite an existing profile.
                fs::create_dir(parent.join(&name)).map_err(|e| {
                    if e.kind() == std::io::ErrorKind::AlreadyExists {
                        "Профиль уже существует; выберите его в списке.".into()
                    } else {
                        io_text(e)
                    }
                })?;
            }
            let path = child_directory(&parent, &name, false)?;
            drop(acquire_lock(&path)?);
        }
        Selection::Temporary => unreachable!(),
    }
    Command::new(std::env::current_exe().map_err(io_text)?)
        .env("LOW_BROWSER_DATA", base)
        .args(["--profile", id])
        .spawn()
        .map_err(io_text)?;
    Ok(())
}

pub fn launch_temporary() -> Result<(), String> {
    Command::new(std::env::current_exe().map_err(io_text)?)
        .env("LOW_BROWSER_DATA", active_base()?)
        .arg("--temporary-profile")
        .spawn()
        .map_err(io_text)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn native_udf_uses_same_directory_without_verbatim_prefix() {
        use std::path::{Component, Prefix};
        let root = tempfile::tempdir().unwrap();
        let profile = ProfileSession::open(root.path(), Selection::Named("test".into())).unwrap();
        let normal = native_webview_path(profile.webview_dir()).unwrap();
        assert_eq!(fs::canonicalize(&normal).unwrap(), profile.webview_dir());
        assert!(normal.is_absolute());
        assert!(
            matches!(normal.components().next(),Some(Component::Prefix(p)) if matches!(p.kind(),Prefix::Disk(_) | Prefix::UNC(_, _)))
        );
        profile.close().unwrap();
    }

    #[test]
    fn separate_paths_lock_and_legacy_default() {
        let root = tempfile::tempdir().unwrap();
        let base = fs::canonicalize(root.path()).unwrap();
        fs::write(base.join("state.json"), "legacy").unwrap();
        let default = ProfileSession::open(&base, Selection::Default).unwrap();
        let a = ProfileSession::open(&base, Selection::from_id("work").unwrap()).unwrap();
        let b = ProfileSession::open(&base, Selection::from_id("personal").unwrap()).unwrap();
        assert_eq!(default.path(), base);
        assert_ne!(a.webview_dir(), b.webview_dir());
        assert_ne!(a.webview_dir(), default.webview_dir());
        assert!(!b.path().join("state.json").exists());
        assert_eq!(
            fs::read_to_string(default.path().join("state.json")).unwrap(),
            "legacy"
        );
        assert!(ProfileSession::open(&base, Selection::from_id("work").unwrap()).is_err());
        a.close().unwrap();
        ProfileSession::open(&base, Selection::from_id("work").unwrap())
            .unwrap()
            .close()
            .unwrap();
        b.close().unwrap();
        default.close().unwrap();
        for bad in ["../work", "a/b", "A", "a:", "-a", "", "a\\b", "tmp\u{0000}"] {
            assert!(Selection::from_id(bad).is_err());
        }
    }

    #[test]
    fn two_temporary_sessions_are_distinct_and_removed() {
        let root = tempfile::tempdir().unwrap();
        let a = ProfileSession::open(root.path(), Selection::Temporary).unwrap();
        let b = ProfileSession::open(root.path(), Selection::Temporary).unwrap();
        let (ap, bp) = (a.path().to_path_buf(), b.path().to_path_buf());
        assert_ne!(ap, bp);
        assert_ne!(a.webview_dir(), b.webview_dir());
        fs::write(ap.join("fixture"), "a").unwrap();
        assert!(!bp.join("fixture").exists());
        a.close().unwrap();
        assert!(!ap.exists());
        assert!(bp.exists());
        b.close().unwrap();
        assert!(!bp.exists());
    }

    #[test]
    fn abandoned_cleanup_skips_live_and_unmarked_directories() {
        let root = tempfile::tempdir().unwrap();
        let base = fs::canonicalize(root.path()).unwrap();
        let live = ProfileSession::open(&base, Selection::Temporary).unwrap();
        let parent = child_directory(&base, "temporary", false).unwrap();
        let abandoned = child_directory(&parent, "session-abandoned", true).unwrap();
        fs::write(abandoned.join(TEMP_MARKER), TEMP_MAGIC).unwrap();
        let data = child_directory(&abandoned, "webview", true).unwrap();
        fs::write(data.join("sentinel"), "test").unwrap();
        let unrelated = child_directory(&parent, "session-unrelated", true).unwrap();
        fs::write(unrelated.join("sentinel"), "keep").unwrap();
        clean_abandoned(&base, &base);
        assert!(live.path().exists());
        assert!(!abandoned.exists());
        assert!(unrelated.join("sentinel").exists());
        live.close().unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn reject_profile_and_state_aliases() {
        use std::os::unix::fs::symlink;
        let root = tempfile::tempdir().unwrap();
        let base = fs::canonicalize(root.path()).unwrap();
        let default = ProfileSession::open(&base, Selection::Default).unwrap();
        let parent = child_directory(&base, "profiles", true).unwrap();
        symlink(&base, parent.join("p-alias")).unwrap();
        assert!(ProfileSession::open(&base, Selection::Named("alias".into())).is_err());
        let target = child_directory(&parent, "p-work", true).unwrap();
        fs::write(base.join("state.json"), "legacy").unwrap();
        symlink(base.join("state.json"), target.join("state.json")).unwrap();
        assert!(ProfileSession::open(&base, Selection::Named("work".into())).is_err());
        default.close().unwrap();
    }
}
