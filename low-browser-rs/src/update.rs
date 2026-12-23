//! Windows x64 only. All network and file operations run outside the UI thread.
use crate::model::AppEvent;
use semver::Version;
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Cursor, Read, Write},
    thread,
    time::Duration,
};
use winit::event_loop::EventLoopProxy;

const LATEST: &str = "https://api.github.com/repos/Ladan444/low-browser/releases/latest";
const PREFIX: &str = "https://github.com/Ladan444/low-browser/releases/download";
const ARCHIVE: &str = "low-browser-portable-windows-x86_64.zip";
const MAX_ZIP: u64 = 32 * 1024 * 1024;
const MAX_EXE: u64 = 64 * 1024 * 1024;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}
#[derive(Deserialize)]
struct Asset {
    name: String,
    size: u64,
    digest: Option<String>,
    browser_download_url: String,
}
#[derive(Debug, Clone)]
pub struct Package {
    version: Version,
    url: String,
    size: u64,
    sha256: String,
}

fn select(release: Release, current: &Version) -> Result<Option<Package>> {
    if release.draft || release.prerelease {
        return Ok(None);
    }
    let tag = release.tag_name;
    let version = Version::parse(tag.strip_prefix('v').ok_or("missing tag prefix")?)?;
    if !version.pre.is_empty() || !version.build.is_empty() || version <= *current {
        return Ok(None);
    }
    let asset = release
        .assets
        .into_iter()
        .find(|a| a.name == ARCHIVE)
        .ok_or("missing Windows package")?;
    let url = format!("{PREFIX}/{tag}/{ARCHIVE}");
    if asset.browser_download_url != url || !(1..=MAX_ZIP).contains(&asset.size) {
        return Err("unexpected release asset".into());
    }
    let sha256 = asset
        .digest
        .as_deref()
        .and_then(|d| d.strip_prefix("sha256:"))
        .filter(|d| d.len() == 64 && d.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or("missing SHA-256")?
        .to_ascii_lowercase();
    Ok(Some(Package {
        version,
        url,
        size: asset.size,
        sha256,
    }))
}

fn download(url: &str, limit: u64, seconds: u64) -> Result<Vec<u8>> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true)
        .max_redirects(4)
        .user_agent(concat!("low-browser/", env!("CARGO_PKG_VERSION")))
        .timeout_global(Some(Duration::from_secs(seconds)))
        .build()
        .into();
    let mut response = agent.get(url).call()?;
    if response.status() != 200 {
        return Err("unexpected response".into());
    }
    Ok(response
        .body_mut()
        .with_config()
        .limit(limit)
        .read_to_vec()?)
}
fn check() -> Result<Option<Package>> {
    let info = download(LATEST, 1024 * 1024, 12)?;
    select(
        serde_json::from_slice(&info)?,
        &Version::parse(env!("CARGO_PKG_VERSION"))?,
    )
}

fn executable(package: &Package, bytes: &[u8]) -> Result<Vec<u8>> {
    if bytes.len() as u64 != package.size
        || Sha256::digest(bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
            != package.sha256
    {
        return Err("archive checksum mismatch".into());
    }
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes))?;
    // Never extract arbitrary paths, links, or profile files from a release.
    let entry = zip.by_name("low-browser.exe")?;
    let size = entry.size();
    if !entry.is_file() || entry.is_symlink() || !(256..=MAX_EXE).contains(&size) {
        return Err("invalid executable entry".into());
    }
    let mut data = Vec::new();
    entry.take(MAX_EXE + 1).read_to_end(&mut data)?;
    if data.len() as u64 != size || !data.starts_with(b"MZ") {
        return Err("invalid executable".into());
    }
    let offset = u32::from_le_bytes(data[60..64].try_into()?) as usize;
    if data.get(offset..offset + 6) != Some(&b"PE\0\0\x64\x86"[..]) {
        return Err("expected x86_64 PE".into());
    }
    Ok(data)
}

fn install(package: &Package) -> Result<()> {
    let path = std::env::current_exe()?.canonicalize()?;
    let bytes = download(&package.url, package.size, 60)?;
    let data = executable(package, &bytes)?;
    let dir = tempfile::Builder::new()
        .prefix(".low-update-")
        .tempdir_in(path.parent().ok_or("missing directory")?)?;
    let new = dir.path().join("low-browser.exe");
    {
        let mut file = fs::File::create_new(&new)?;
        file.write_all(&data)?;
        file.sync_all()?;
    }
    let backup = dir.path().join("previous.exe");
    fs::copy(&path, &backup)?;
    if let Err(error) = self_replace::self_replace(&new) {
        // Windows may have renamed the running file before a later step failed.
        if !path.exists() && fs::rename(&backup, &path).is_err() {
            let _ = dir.keep();
        }
        return Err(error.into());
    }
    Ok(())
}

#[derive(Clone, Debug)]
pub enum State {
    Checking,
    Current,
    Available(Package),
    Installing,
    Installed(Version),
    CheckFailed,
    InstallFailed,
}
impl State {
    pub fn display(&self) -> Value {
        let (label,hint)=match self {
            Self::Checking=>("…".into(),"Проверка GitHub Releases…"),
            Self::Current=>("✓".into(),concat!("Версия ",env!("CARGO_PKG_VERSION")," актуальна. Проверить ещё раз")),
            Self::Available(package)=>(format!("Обновить до {}",package.version),"Установить обновление из GitHub Releases. Вкладки останутся открыты"),
            Self::Installing=>("Загрузка…".into(),"Загрузка и проверка обновления"),
            Self::Installed(version)=>(format!("Готово · {version}"),"Обновление установлено. Закройте браузер и откройте снова"),
            Self::CheckFailed=>("↻".into(),"Не удалось проверить GitHub Releases. Повторить проверку"),
            Self::InstallFailed=>("Ошибка ↻".into(),"Не удалось установить обновление. Проверьте подключение и доступ к папке. Повторить проверку"),
        };
        json!({"label":label,"hint":hint,"install":matches!(self,Self::Available(_)),"busy":matches!(self,Self::Checking|Self::Installing|Self::Installed(_))})
    }
}
pub struct Updater {
    pub state: State,
    proxy: EventLoopProxy<AppEvent>,
    installer: Option<thread::JoinHandle<()>>,
}
impl Updater {
    pub fn new(proxy: EventLoopProxy<AppEvent>) -> Self {
        Self {
            state: State::Current,
            proxy,
            installer: None,
        }
    }
    pub fn start_check(&mut self) {
        if !matches!(
            self.state,
            State::Current | State::CheckFailed | State::InstallFailed
        ) {
            return;
        }
        self.state = State::Checking;
        let proxy = self.proxy.clone();
        thread::spawn(move || {
            let state = match check() {
                Ok(Some(p)) => State::Available(p),
                Ok(None) => State::Current,
                Err(_) => State::CheckFailed,
            };
            let _ = proxy.send_event(AppEvent::Update(state));
        });
    }
    pub fn start_install(&mut self) {
        let State::Available(package) = self.state.clone() else {
            return;
        };
        self.state = State::Installing;
        let proxy = self.proxy.clone();
        self.installer = Some(thread::spawn(move || {
            let state = match install(&package) {
                Ok(()) => State::Installed(package.version),
                Err(_) => State::InstallFailed,
            };
            let _ = proxy.send_event(AppEvent::Update(state));
        }));
    }
    pub fn finish(&mut self) {
        if let Some(thread) = self.installer.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn release(tag: &str) -> Release {
        Release {
            tag_name: tag.into(),
            draft: false,
            prerelease: false,
            assets: vec![Asset {
                name: ARCHIVE.into(),
                size: 320,
                digest: Some(format!("sha256:{}", "a".repeat(64))),
                browser_download_url: format!("{PREFIX}/{tag}/{ARCHIVE}"),
            }],
        }
    }
    #[test]
    fn stable_upgrade_only() {
        let current = Version::new(0, 0, 9);
        for tag in ["v0.0.8", "v0.0.9", "v0.0.10-rc.1"] {
            assert!(select(release(tag), &current).unwrap().is_none())
        }
        let mut pre = release("v0.0.10");
        pre.prerelease = true;
        assert!(select(pre, &current).unwrap().is_none());
        let next = select(release("v0.0.10"), &current).unwrap().unwrap();
        assert_eq!(next.version, Version::new(0, 0, 10));
        assert!(executable(&next, &[0; 320]).is_err());
    }
    #[test]
    fn reject_invalid_assets() {
        let current = Version::new(0, 0, 1);
        let mut r = release("v0.0.2");
        r.assets[0].digest = None;
        assert!(select(r, &current).is_err());
        let mut r = release("v0.0.2");
        r.assets[0].browser_download_url = "https://example.org/a.zip".into();
        assert!(select(r, &current).is_err());
    }
    #[test]
    #[ignore = "requires the local release ZIP produced by tools/package-windows.ps1"]
    fn verify_local_release() {
        let version = env!("CARGO_PKG_VERSION");
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join(format!("v{version}"));
        let bytes = fs::read(folder.join(ARCHIVE)).unwrap();
        let mut r = release(&format!("v{version}"));
        let checksum = fs::read_to_string(folder.join("SHA256SUMS.txt")).unwrap();
        let (sha, name) = checksum.trim().split_once("  ").unwrap();
        assert_eq!(name, ARCHIVE);
        r.assets[0].digest = Some(format!("sha256:{sha}"));
        r.assets[0].size = bytes.len() as u64;
        let p = select(r, &Version::new(0, 0, 2)).unwrap().unwrap();
        let data = executable(&p, &bytes).unwrap();
        assert_eq!(
            Sha256::digest(&data),
            Sha256::digest(fs::read(folder.join("portable/low-browser.exe")).unwrap())
        );
        let mut broken = bytes;
        broken[0] ^= 1;
        assert!(executable(&p, &broken).is_err());
    }

    #[test]
    #[ignore = "requires live GitHub access, never installs"]
    fn verify_published_archive() {
        let info = download(LATEST, 1024 * 1024, 15).unwrap();
        let package = select(
            serde_json::from_slice(&info).unwrap(),
            &Version::new(0, 0, 0),
        )
        .unwrap()
        .unwrap();
        let bytes = download(&package.url, package.size, 60).unwrap();
        assert!(executable(&package, &bytes).is_ok());
        println!("Verified Windows release {}", package.version);
    }
}
