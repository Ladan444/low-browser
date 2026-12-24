//! Optional, read-only Flowseal release information. Never downloads release
//! assets, extracts files, executes commands, or modifies system networking.
use base64::{engine::general_purpose::STANDARD, Engine as _};
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::time::{Duration, Instant};

const REPO: &str = "Flowseal/zapret-discord-youtube";
const REPO_ID: u64 = 869741127;
const OWNER_ID: u64 = 50780822;
const API: &str = "https://api.github.com/repos/Flowseal/zapret-discord-youtube";
const WEB: &str = "https://github.com/Flowseal/zapret-discord-youtube";
const LATEST: &str = "https://api.github.com/repos/Flowseal/zapret-discord-youtube/releases/latest";
const MAX_METADATA: u64 = 256 * 1024;
const MAX_ARCHIVE: u64 = 32 * 1024 * 1024;
pub const MAX_LOCAL: u64 = 4 * 1024 * 1024;
const CHECK_COOLDOWN: Duration = Duration::from_secs(3);

#[derive(Deserialize)]
struct Repository {
    id: u64,
    full_name: String,
    html_url: String,
    private: bool,
    archived: bool,
    disabled: bool,
    fork: bool,
    owner: Owner,
}
#[derive(Deserialize)]
struct Owner {
    id: u64,
    login: String,
    #[serde(rename = "type")]
    kind: String,
}
#[derive(Deserialize)]
struct Release {
    id: u64,
    tag_name: String,
    url: String,
    html_url: String,
    assets_url: String,
    draft: bool,
    prerelease: bool,
    immutable: bool,
    assets: Vec<Asset>,
}
#[derive(Deserialize)]
struct Asset {
    id: u64,
    name: String,
    url: String,
    state: String,
    content_type: String,
    size: u64,
    digest: Option<String>,
    browser_download_url: String,
}
#[derive(Clone, Debug, Serialize)]
pub struct ReleaseInfo {
    repo: &'static str,
    version: String,
    release_url: String,
    zip_name: String,
    size: u64,
    sha256: String,
}

fn select(repository: Repository, release: Release) -> Result<ReleaseInfo, &'static str> {
    if repository.id != REPO_ID
        || repository.full_name != REPO
        || repository.html_url != WEB
        || repository.owner.id != OWNER_ID
        || repository.owner.login != "Flowseal"
        || repository.owner.kind != "User"
        || repository.private
        || repository.archived
        || repository.disabled
        || repository.fork
    {
        return Err("Не совпадают данные официального репозитория.");
    }
    let tag = release.tag_name;
    let version = Version::parse(&tag).map_err(|_| "Некорректный тег релиза.")?;
    if tag != version.to_string() || !version.pre.is_empty() || !version.build.is_empty() {
        return Err("Нужен стабильный тег релиза в формате X.Y.Z.");
    }
    let release_url = format!("{WEB}/releases/tag/{tag}");
    if release.id == 0
        || release.draft
        || release.prerelease
        || !release.immutable
        || release.url != format!("{API}/releases/{}", release.id)
        || release.assets_url != format!("{API}/releases/{}/assets", release.id)
        || release.html_url != release_url
    {
        return Err("Нет подтверждённых метаданных стабильного неизменяемого релиза.");
    }
    let zip_name = format!("zapret-discord-youtube-{tag}.zip");
    let mut matching = release.assets.into_iter().filter(|a| a.name == zip_name);
    let asset = matching
        .next()
        .ok_or("В официальном релизе нет ZIP-архива.")?;
    if matching.next().is_some()
        || asset.id == 0
        || asset.state != "uploaded"
        || asset.content_type != "application/zip"
        || asset.url != format!("{API}/releases/assets/{}", asset.id)
        || asset.browser_download_url != format!("{WEB}/releases/download/{tag}/{zip_name}")
        || !(1..=MAX_ARCHIVE).contains(&asset.size)
    {
        return Err("Метаданные ZIP не соответствуют официальному релизу.");
    }
    let sha256 = asset
        .digest
        .as_deref()
        .and_then(|d| d.strip_prefix("sha256:"))
        .filter(|d| d.len() == 64 && d.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or("GitHub не опубликовал корректный SHA-256 ZIP.")?
        .to_ascii_lowercase();
    Ok(ReleaseInfo {
        repo: REPO,
        version: tag,
        release_url,
        zip_name,
        size: asset.size,
        sha256,
    })
}

const PROXY_ENV: &[&str] = &[
    "ALL_PROXY",
    "all_proxy",
    "HTTPS_PROXY",
    "https_proxy",
    "HTTP_PROXY",
    "http_proxy",
];
const INVALID_PROXY: &str = "Некорректная настройка прокси; проверка остановлена.";
const AUTH_PROXY: &str = "Прокси с учётными данными не поддерживается; проверка остановлена.";

// Validate without logging or echoing any environment values. Even empty
// userinfo (e.g. http://@proxy) must never be treated as anonymous.
fn validate_proxy(raw: &str) -> Result<ureq::Proxy, &'static str> {
    let proxy = ureq::Proxy::new(raw).map_err(|_| INVALID_PROXY)?;
    if proxy.username().is_some()
        || proxy.password().is_some()
        || proxy
            .uri()
            .authority()
            .is_some_and(|a| a.as_str().contains('@'))
    {
        return Err(AUTH_PROXY);
    }
    let uri = proxy.uri();
    let valid_authority = uri.authority().is_some_and(|a| {
        !a.host().is_empty()
            && a.as_str().strip_prefix(a.host()).is_some_and(|suffix| {
                suffix.is_empty()
                    || suffix.strip_prefix(':').is_some_and(|port| {
                        !port.is_empty()
                            && port.bytes().all(|b| b.is_ascii_digit())
                            && port.parse::<u16>().is_ok_and(|n| n != 0)
                    })
            })
    });
    if !valid_authority
        || raw.contains('#')
        || !matches!(uri.path(), "" | "/")
        || uri.query().is_some()
    {
        return Err(INVALID_PROXY);
    }
    Ok(proxy)
}

fn configured_proxy() -> Result<Option<ureq::Proxy>, &'static str> {
    // ureq normally skips invalid env values. Fail closed instead; otherwise
    // a configured route could unexpectedly become a direct connection.
    let mut first = None;
    for key in PROXY_ENV {
        if let Some(raw) = std::env::var_os(key) {
            let raw = raw.to_str().ok_or(INVALID_PROXY)?;
            if raw.is_empty() {
                continue; // conventional explicitly unset value
            }
            let parsed = validate_proxy(raw)?;
            if first.is_none() {
                first = Some(parsed);
            }
        }
    }
    // The library attaches NO_PROXY/no_proxy to this proxy and applies those
    // explicit exclusions when connecting. Do not construct a fresh proxy.
    let selected = ureq::Proxy::try_from_env();
    match (first, selected) {
        (None, None) => Ok(None),
        (Some(expected), Some(actual))
            if expected.uri() == actual.uri()
                && actual.username().is_none()
                && actual.password().is_none() =>
        {
            Ok(Some(actual))
        }
        _ => Err(INVALID_PROXY),
    }
}

pub fn check() -> Result<ReleaseInfo, &'static str> {
    // No API authorization, user profile data, cookies, redirect, or asset URL.
    // The total duration per fixed request and response bytes are bounded.
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true)
        .proxy(configured_proxy()?)
        .max_redirects(0)
        .user_agent(concat!("low-browser/", env!("CARGO_PKG_VERSION")))
        .timeout_global(Some(Duration::from_secs(8)))
        .build()
        .into();
    fn get(agent: &ureq::Agent, url: &str) -> Result<Vec<u8>, &'static str> {
        let mut response = agent
            .get(url)
            .header("Accept", "application/vnd.github+json")
            .call()
            .map_err(|_| "Не удалось получить официальные метаданные GitHub.")?;
        if response.status() != 200 {
            return Err("GitHub вернул неожиданный статус.");
        }
        response
            .body_mut()
            .with_config()
            .limit(MAX_METADATA)
            .read_to_vec()
            .map_err(|_| "Не удалось прочитать метаданные GitHub.")
    }
    let repository = serde_json::from_slice(&get(&agent, API)?)
        .map_err(|_| "Некорректные данные репозитория.")?;
    let release =
        serde_json::from_slice(&get(&agent, LATEST)?).map_err(|_| "Некорректные данные релиза.")?;
    select(repository, release)
}

fn digest_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Local comparison only; the bytes are never saved, extracted or executed.
fn verify(release: &ReleaseInfo, encoded: &str) -> Result<bool, &'static str> {
    if release.size > MAX_LOCAL || encoded.len() > MAX_LOCAL.div_ceil(3) as usize * 4 {
        return Err("Локальная проверка ограничена ZIP размером 4 МиБ.");
    }
    let expected_len = release.size.div_ceil(3) as usize * 4;
    if encoded.len() != expected_len {
        return Ok(false);
    }
    let bytes = zeroize::Zeroizing::new(
        STANDARD
            .decode(encoded)
            .map_err(|_| "Не удалось прочитать локальный файл.")?,
    );
    if bytes.len() as u64 != release.size {
        return Ok(false);
    }
    let actual = digest_hex(&bytes);
    Ok(actual == release.sha256)
}

#[derive(Default)]
pub struct Panel {
    generation: u64,
    busy: Option<u64>,
    last_check: Option<Instant>,
    pending: Option<Pending>,
}
struct Pending {
    document: (u64, u64),
    request: u64,
    generation: u64,
    release: Option<ReleaseInfo>,
}

impl Panel {
    #[cfg(test)]
    pub(crate) fn fixture_reset_cooldown(&mut self) {
        self.last_check = None;
    }

    pub fn invalidate(&mut self, instance: u64) {
        if self
            .pending
            .as_ref()
            .is_some_and(|p| p.document.0 == instance)
        {
            self.pending = None;
        }
    }

    pub fn begin(&mut self, document: (u64, u64), request: u64) -> Result<u64, &'static str> {
        if self.busy.is_some() {
            return Err("Предыдущая проверка ещё выполняется.");
        }
        if self
            .last_check
            .is_some_and(|last| last.elapsed() < CHECK_COOLDOWN)
        {
            return Err("Повторите проверку чуть позже.");
        }
        self.generation = self.generation.checked_add(1).ok_or("Лимит проверок.")?;
        let generation = self.generation;
        self.last_check = Some(Instant::now());
        self.busy = Some(generation);
        self.pending = Some(Pending {
            document,
            request,
            generation,
            release: None,
        });
        Ok(generation)
    }

    pub fn finish(
        &mut self,
        generation: u64,
        current: Option<(u64, u64)>,
        result: Result<ReleaseInfo, &'static str>,
    ) -> Option<(u64, Result<ReleaseInfo, &'static str>)> {
        if self.busy != Some(generation) {
            return None;
        }
        self.busy = None;
        let pending = self.pending.as_mut()?;
        if pending.generation != generation || Some(pending.document) != current {
            self.pending = None;
            return None;
        }
        let request = pending.request;
        pending.release = result.as_ref().ok().cloned();
        Some((request, result))
    }

    pub fn verify(
        &self,
        document: (u64, u64),
        request: u64,
        encoded: &str,
    ) -> Result<bool, &'static str> {
        let release = self
            .pending
            .as_ref()
            .filter(|p| p.document == document && p.request == request && self.busy.is_none())
            .and_then(|p| p.release.as_ref())
            .ok_or("Сначала проверьте официальные метаданные в этой вкладке.")?;
        verify(release, encoded)
    }
}

#[cfg(test)]
pub(crate) fn fixture_release() -> ReleaseInfo {
    ReleaseInfo {
        repo: REPO,
        version: "2.0.0".into(),
        release_url: format!("{WEB}/releases/tag/2.0.0"),
        zip_name: "zapret-discord-youtube-2.0.0.zip".into(),
        size: 3,
        sha256: digest_hex(b"abc"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn fixtures() -> (Value, Value) {
        let repo = json!({
            "id": REPO_ID, "full_name": REPO, "html_url": WEB,
            "private":false,"archived":false,"disabled":false,"fork":false,
            "owner":{"id":OWNER_ID,"login":"Flowseal","type":"User"}
        });
        let release = json!({
            "id":42,"tag_name":"2.0.0","draft":false,"prerelease":false,"immutable":true,
            "url":format!("{API}/releases/42"),"assets_url":format!("{API}/releases/42/assets"),
            "html_url":format!("{WEB}/releases/tag/2.0.0"),
            "assets":[{"id":7,"name":"zapret-discord-youtube-2.0.0.zip",
            "url":format!("{API}/releases/assets/7"),"state":"uploaded","content_type":"application/zip",
            "size":3,"digest":format!("sha256:{}", digest_hex(b"abc")),
            "browser_download_url":format!("{WEB}/releases/download/2.0.0/zapret-discord-youtube-2.0.0.zip")}],
            "body":"untrusted release notes deliberately ignored"
        });
        (repo, release)
    }
    fn parse(repo: Value, release: Value) -> Result<ReleaseInfo, &'static str> {
        select(
            serde_json::from_value(repo).map_err(|_| "repo")?,
            serde_json::from_value(release).map_err(|_| "release")?,
        )
    }
    #[test]
    fn proxy_accepts_only_anonymous_valid_routes() {
        for raw in [
            "http://proxy.test:8080",
            "https://proxy.test:443",
            "socks5h://proxy.test:1080",
        ] {
            assert!(validate_proxy(raw).is_ok(), "valid proxy rejected");
        }
        for raw in [
            "http://user:example@proxy.test",
            "http://user@proxy.test",
            "http://:@proxy.test",
            "http://@proxy.test",
            "socks5h://:example@proxy.test",
        ] {
            assert!(validate_proxy(raw).is_err(), "userinfo must be rejected");
        }
        for raw in [
            "not a URI",
            "ftp://proxy.test",
            "http://proxy.test:0",
            "http://proxy.test:99999",
            "http://proxy.test/path",
            "http://proxy.test/?a=b",
        ] {
            assert!(
                validate_proxy(raw).is_err(),
                "invalid configured route must fail"
            );
        }
    }
    #[test]
    fn checks_identity_and_immutable_stable_release() {
        let (repo, release) = fixtures();
        assert_eq!(
            parse(repo.clone(), release.clone()).unwrap().version,
            "2.0.0"
        );
        for (key, bad) in [
            ("id", json!(1)),
            ("full_name", json!("Other/zapret")),
            ("html_url", json!("https://example.test/")),
            ("fork", json!(true)),
            ("private", json!(true)),
            ("archived", json!(true)),
            ("disabled", json!(true)),
            ("owner", json!({"id":1,"login":"Flowseal","type":"User"})),
        ] {
            let mut r = repo.clone();
            r[key] = bad;
            assert!(parse(r, release.clone()).is_err(), "{key}");
        }
        for (key, bad) in [
            ("id", json!(0)),
            ("tag_name", json!("2.0.0-rc.1")),
            ("tag_name", json!("2.0.0+build")),
            ("tag_name", json!("v2.0.0")),
            ("tag_name", json!("../evil")),
            ("draft", json!(true)),
            ("prerelease", json!(true)),
            ("immutable", json!(false)),
            ("html_url", json!("https://example.test/")),
            ("url", json!("https://example.test/")),
            ("assets_url", json!("https://example.test/")),
        ] {
            let mut r = release.clone();
            r[key] = bad;
            assert!(parse(repo.clone(), r).is_err(), "{key}");
        }
        for (key, bad) in [
            ("name", json!("setup.exe")),
            ("url", json!("https://example.test/")),
            (
                "browser_download_url",
                json!("https://example.test/file.zip"),
            ),
            ("digest", json!("sha256:bad")),
            ("digest", Value::Null),
            ("size", json!(0)),
            ("size", json!(MAX_ARCHIVE + 1)),
            ("state", json!("open")),
            ("content_type", json!("text/html")),
        ] {
            let mut r = release.clone();
            r["assets"][0][key] = bad;
            assert!(parse(repo.clone(), r).is_err(), "{key}");
        }
        let mut r = release.clone();
        let duplicate = r["assets"][0].clone();
        r["assets"].as_array_mut().unwrap().push(duplicate);
        assert!(parse(repo.clone(), r).is_err());
        let mut r = release;
        r.as_object_mut().unwrap().remove("immutable");
        assert!(parse(repo, r).is_err());
    }
    #[test]
    fn selected_synthetic_file_matches_digest_without_extracting() {
        let (repo, release) = fixtures();
        let release = parse(repo, release).unwrap();
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("synthetic-local.zip");
        std::fs::write(&path, b"abc").unwrap();
        let bytes = std::fs::read(path).unwrap();
        assert_eq!(verify(&release, &STANDARD.encode(bytes)), Ok(true));
        assert_eq!(verify(&release, &STANDARD.encode(b"abd")), Ok(false));
        assert_eq!(verify(&release, &STANDARD.encode(b"abcd")), Ok(false));
        assert!(verify(&release, "!!!!").is_err());
        assert!(verify(
            &release,
            &"A".repeat(MAX_LOCAL.div_ceil(3) as usize * 4 + 4)
        )
        .is_err());
    }
    #[test]
    fn stale_document_and_duplicate_requests_fail_closed() {
        let (repo, release) = fixtures();
        let release = parse(repo, release).unwrap();
        let mut panel = Panel::default();
        assert!(panel.verify((1, 1), 1, "YWJj").is_err());
        let token = panel.begin((1, 1), 1).unwrap();
        assert!(panel.begin((2, 2), 2).is_err());
        assert!(panel
            .finish(token + 1, Some((1, 1)), Ok(release.clone()))
            .is_none());
        assert!(panel.verify((1, 1), 1, "YWJj").is_err());
        assert!(panel
            .finish(token, Some((1, 1)), Ok(release.clone()))
            .is_some());
        assert_eq!(panel.verify((1, 1), 1, "YWJj"), Ok(true));
        assert!(panel.verify((2, 2), 1, "YWJj").is_err());
        assert!(panel.verify((1, 1), 2, "YWJj").is_err());
        panel.invalidate(1);
        assert!(panel.verify((1, 1), 1, "YWJj").is_err());
        panel.last_check = None;
        let token = panel.begin((1, 2), 2).unwrap();
        panel.invalidate(1);
        assert!(panel.finish(token, Some((1, 3)), Ok(release)).is_none());
    }
}
