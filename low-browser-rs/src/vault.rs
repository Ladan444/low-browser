//! Password records live only in an explicitly selected OS credential store.
//! The on-disk index consists solely of randomly generated non-secret IDs.
//! Never use a mock, plaintext file or another profile as a runtime fallback.
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
};
use zeroize::{Zeroize, Zeroizing};

const INDEX: &str = "vault-index-v1.json";
const MAX_RECORDS: usize = 128;
const MAX_INDEX: u64 = 16 * 1024;
const MAX_SECRET: usize = 2400; // fits the Windows generic credential blob.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum VaultError {
    Unsupported,
    Unavailable,
    Busy,
    Missing,
    Invalid,
    Foreign,
    Corrupt,
    Index,
    Limit,
    Incomplete,
}

impl VaultError {
    pub fn message(self) -> &'static str {
        match self {
            Self::Unsupported => "Хранилище недоступно для этого профиля или ОС.",
            Self::Unavailable => "Системное хранилище недоступно или заблокировано. Открытый файл не используется.",
            Self::Busy => "Хранилище занято другой операцией. Попробуйте ещё раз.",
            Self::Missing => "Запись не найдена.",
            Self::Invalid => "Некорректный адрес либо слишком длинные данные.",
            Self::Foreign => "Запись не принадлежит этому профилю или адресу.",
            Self::Corrupt => "Структура хранилища повреждена; данные сохранены без изменений.",
            Self::Index => "Не удалось записать список идентификаторов.",
            Self::Limit => "Достигнут лимит записей.",
            Self::Incomplete => "Операция не подтверждена. Проверьте состояние записи; пароль не записан в открытый файл.",
        }
    }
}

type VResult<T> = Result<T, VaultError>;

pub trait SecretBackend {
    fn get(&self, namespace: &str, id: &str) -> VResult<Option<Zeroizing<Vec<u8>>>>;
    fn put(&self, namespace: &str, id: &str, value: &[u8]) -> VResult<()>;
    fn delete(&self, namespace: &str, id: &str) -> VResult<()>;
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Index {
    version: u8,
    namespace: String,
    ids: Vec<String>,
}

impl Index {
    fn new() -> VResult<Self> {
        Ok(Self {
            version: 1,
            namespace: random_id()?,
            ids: Vec::new(),
        })
    }

    fn validate(&self) -> VResult<()> {
        let unique: HashSet<_> = self.ids.iter().collect();
        if self.version != 1
            || !is_id(&self.namespace)
            || self.ids.len() > MAX_RECORDS
            || self.ids.iter().any(|id| !is_id(id))
            || unique.len() != self.ids.len()
        {
            return Err(VaultError::Corrupt);
        }
        Ok(())
    }
}

fn random_id() -> VResult<String> {
    let mut random = [0u8; 16];
    getrandom::fill(&mut random).map_err(|_| VaultError::Unavailable)?;
    let mut id = String::with_capacity(32);
    for byte in random {
        use std::fmt::Write as _;
        let _ = write!(id, "{byte:02x}");
    }
    Ok(id)
}

fn is_id(id: &str) -> bool {
    id.len() == 32
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn safe_index(dir: &Path) -> VResult<PathBuf> {
    let path = dir.join(INDEX);
    match fs::symlink_metadata(&path) {
        Ok(meta) if meta.is_file() && !meta.file_type().is_symlink() => {
            if fs::canonicalize(&path)
                .map_err(|_| VaultError::Index)?
                .parent()
                != Some(dir)
            {
                return Err(VaultError::Corrupt);
            }
        }
        Ok(_) => return Err(VaultError::Corrupt),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
        Err(_) => return Err(VaultError::Index),
    }
    Ok(path)
}

fn read_index(dir: &Path) -> VResult<Index> {
    let path = safe_index(dir)?;
    let file = match File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Index::new(),
        Err(_) => return Err(VaultError::Index),
    };
    let mut bytes = Vec::new();
    file.take(MAX_INDEX + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| VaultError::Index)?;
    if bytes.len() as u64 > MAX_INDEX {
        return Err(VaultError::Corrupt);
    }
    let index: Index = serde_json::from_slice(&bytes).map_err(|_| VaultError::Corrupt)?;
    index.validate()?;
    Ok(index)
}

fn write_index(dir: &Path, index: &Index) -> VResult<()> {
    index.validate()?;
    let path = safe_index(dir)?;
    let mut temp = tempfile::NamedTempFile::new_in(dir).map_err(|_| VaultError::Index)?;
    serde_json::to_writer(&mut temp, index).map_err(|_| VaultError::Index)?;
    temp.flush().map_err(|_| VaultError::Index)?;
    temp.as_file().sync_all().map_err(|_| VaultError::Index)?;
    temp.persist(path).map_err(|_| VaultError::Index)?;
    Ok(())
}

pub fn normalize_origin(value: &str) -> VResult<String> {
    if value.len() > 1024 || value.chars().any(|c| c.is_control()) {
        return Err(VaultError::Invalid);
    }
    let url = url::Url::parse(value).map_err(|_| VaultError::Invalid)?;
    if !matches!(url.scheme(), "https" | "http")
        || url.host().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(VaultError::Invalid);
    }
    let origin = url.origin().ascii_serialization();
    if origin == "null" || origin.len() > 512 {
        return Err(VaultError::Invalid);
    }
    Ok(origin)
}

/// More restrictive than the manual vault: only absolute HTTPS web origins
/// may ever be autofilled. Preserve the URL library's effective-port and
/// canonical-host semantics; never match a host suffix or ignore a port.
fn normalize_autofill_origin(value: &str) -> VResult<String> {
    if value.len() > 1024
        || value.trim() != value
        || value.chars().any(|c| c.is_control())
        || value.contains('\\')
        || !value
            .get(..8)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("https://"))
    {
        return Err(VaultError::Invalid);
    }
    // Reject even empty explicit userinfo ("https://@host"), which URL
    // canonicalization can discard. An @ in the path is harmless.
    let authority = value[8..].split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return Err(VaultError::Invalid);
    }
    let url = url::Url::parse(value).map_err(|_| VaultError::Invalid)?;
    let host = url.host_str().ok_or(VaultError::Invalid)?;
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || host == "low"
        || host.starts_with("low.")
    {
        return Err(VaultError::Invalid);
    }
    let origin = url.origin().ascii_serialization();
    if origin == "null" || origin.len() > 512 {
        return Err(VaultError::Invalid);
    }
    Ok(origin)
}

// No Debug implementation for secret-bearing objects.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    version: u8,
    profile: String,
    namespace: String,
    id: String,
    origin: String,
    username: String,
    password: String,
}

impl Drop for Record {
    fn drop(&mut self) {
        self.username.zeroize();
        self.password.zeroize();
        self.origin.zeroize();
    }
}

#[derive(Serialize)]
pub struct Item {
    id: String,
    pub origin: String,
    pub username: String,
    pub available: bool,
}

impl Drop for Item {
    fn drop(&mut self) {
        self.origin.zeroize();
        self.username.zeroize();
    }
}

/// Account selection metadata for one exact HTTPS origin. Usernames are
/// sensitive; no generic serialization, Debug, cloning or password field.
pub(crate) struct AutofillSuggestion {
    pub(crate) id: String,
    pub(crate) username: Zeroizing<String>,
}

/// Single-use, in-process credential obtained only for a bound HTTPS origin.
/// Keep out of logs, state files, generic IPC, and ordinary page scripts.
/// Consumers must separately verify native origin, document and explicit consent.
pub(crate) struct AutofillCredential {
    pub(crate) username: Zeroizing<String>,
    pub(crate) password: Zeroizing<String>,
}

fn validate_autofill_record(record: &Record) -> VResult<()> {
    // The existing writer enforces these limits. Refuse inconsistent or
    // malformed legacy/tampered data even if its binding fields are intact.
    if record.username.len() > 512 || record.password.is_empty() || record.password.len() > 1024 {
        return Err(VaultError::Corrupt);
    }
    Ok(())
}

pub struct Vault {
    directory: PathBuf,
    profile: String,
    index: Index,
    backend: Box<dyn SecretBackend>,
}

impl Vault {
    pub fn open(
        directory: &Path,
        profile: &str,
        temporary: bool,
        backend: Box<dyn SecretBackend>,
    ) -> VResult<Self> {
        if temporary {
            return Err(VaultError::Unsupported);
        }
        let directory = fs::canonicalize(directory).map_err(|_| VaultError::Index)?;
        let index = read_index(&directory)?;
        // A non-existent random entry must be reported as missing by the actual
        // operating-system store, not by a mock or a file fallback.
        let probe = random_id()?;
        if backend.get(&index.namespace, &probe)?.is_some() {
            return Err(VaultError::Unavailable);
        }
        Ok(Self {
            directory,
            profile: profile.to_owned(),
            index,
            backend,
        })
    }

    fn record(&self, id: &str) -> VResult<Record> {
        if !is_id(id) || !self.index.ids.iter().any(|known| known == id) {
            return Err(VaultError::Missing);
        }
        let bytes = self
            .backend
            .get(&self.index.namespace, id)?
            .ok_or(VaultError::Missing)?;
        if bytes.len() > MAX_SECRET {
            return Err(VaultError::Corrupt);
        }
        let record: Record = serde_json::from_slice(&bytes).map_err(|_| VaultError::Corrupt)?;
        if record.version != 1
            || record.id != id
            || record.profile != self.profile
            || record.namespace != self.index.namespace
            || normalize_origin(&record.origin).ok().as_deref() != Some(record.origin.as_str())
        {
            return Err(VaultError::Foreign);
        }
        Ok(record)
    }

    pub fn list(&self) -> VResult<Vec<Item>> {
        let mut rows = Vec::new();
        for id in &self.index.ids {
            match self.record(id) {
                Ok(record) => rows.push(Item {
                    id: id.clone(),
                    origin: record.origin.clone(),
                    username: record.username.clone(),
                    available: true,
                }),
                Err(VaultError::Missing) => rows.push(Item {
                    id: id.clone(),
                    origin: String::new(),
                    username: String::new(),
                    available: false,
                }),
                Err(error) => return Err(error),
            }
        }
        Ok(rows)
    }

    /// Read only available accounts belonging to this profile's exact HTTPS
    /// origin. Missing OS records are omitted; other failures invalidate the
    /// entire lookup. No index write, no credentials returned or cached.
    /// This is not permission to insert data into a page.
    pub(crate) fn suggestions_for_origin(
        &self,
        expected_origin: &str,
    ) -> VResult<Vec<AutofillSuggestion>> {
        let origin = normalize_autofill_origin(expected_origin)?;
        let mut suggestions = Vec::new();
        if self.index.ids.is_empty() {
            // An empty index does not prove that the OS store is still
            // available; check it without creating or changing any record.
            let probe = random_id()?;
            if self.backend.get(&self.index.namespace, &probe)?.is_some() {
                return Err(VaultError::Unavailable);
            }
        }
        for id in &self.index.ids {
            match self.record(id) {
                Ok(mut record) if record.origin == origin => {
                    validate_autofill_record(&record)?;
                    suggestions.push(AutofillSuggestion {
                        id: id.clone(),
                        username: Zeroizing::new(std::mem::take(&mut record.username)),
                    });
                }
                Ok(_) | Err(VaultError::Missing) => (),
                Err(error) => return Err(error),
            }
        }
        Ok(suggestions)
    }

    /// Re-read a specific account after explicit selection; do not rely on
    /// suggestion freshness. record() binds the opaque ID to the profile,
    /// namespace and canonical stored origin. An independent native document
    /// binding is still mandatory at the point of use.
    pub(crate) fn credential_for_autofill(
        &self,
        id: &str,
        expected_origin: &str,
    ) -> VResult<AutofillCredential> {
        let origin = normalize_autofill_origin(expected_origin)?;
        let mut record = self.record(id)?;
        if record.origin != origin {
            return Err(VaultError::Foreign);
        }
        validate_autofill_record(&record)?;
        Ok(AutofillCredential {
            username: Zeroizing::new(std::mem::take(&mut record.username)),
            password: Zeroizing::new(std::mem::take(&mut record.password)),
        })
    }

    pub fn remaining(&self) -> usize {
        MAX_RECORDS.saturating_sub(self.index.ids.len())
    }

    pub fn validate_candidate(&self, url: &str, username: &str, password: &str) -> VResult<String> {
        if username.len() > 512 || password.is_empty() || password.len() > 1024 {
            return Err(VaultError::Invalid);
        }
        let origin = normalize_origin(url)?;
        // Use the exact record encoding with a placeholder of the same ID
        // length, including UTF-8/escaping overhead and profile binding.
        let record = Record {
            version: 1,
            profile: self.profile.clone(),
            namespace: self.index.namespace.clone(),
            id: "00000000000000000000000000000000".into(),
            origin: origin.clone(),
            username: username.into(),
            password: password.into(),
        };
        let bytes = Zeroizing::new(serde_json::to_vec(&record).map_err(|_| VaultError::Invalid)?);
        if bytes.len() > MAX_SECRET {
            return Err(VaultError::Invalid);
        }
        Ok(origin)
    }

    pub fn add(&mut self, url: &str, username: &str, password: &str) -> VResult<String> {
        if self.index.ids.len() >= MAX_RECORDS {
            return Err(VaultError::Limit);
        }
        let origin = self.validate_candidate(url, username, password)?;
        let id = random_id()?;
        if self.index.ids.contains(&id) || self.backend.get(&self.index.namespace, &id)?.is_some() {
            return Err(VaultError::Unavailable);
        }
        let record = Record {
            version: 1,
            profile: self.profile.clone(),
            namespace: self.index.namespace.clone(),
            id: id.clone(),
            origin,
            username: username.into(),
            password: password.into(),
        };
        let bytes = Zeroizing::new(serde_json::to_vec(&record).map_err(|_| VaultError::Invalid)?);
        if bytes.len() > MAX_SECRET {
            return Err(VaultError::Invalid);
        }
        // Persist the opaque ID first. If the OS store reports a partial failure,
        // keep the ID so the user can see and resolve it; never create plaintext.
        self.index.ids.push(id.clone());
        if let Err(error) = write_index(&self.directory, &self.index) {
            self.index.ids.pop();
            return Err(error);
        }
        if self
            .backend
            .put(&self.index.namespace, &id, &bytes)
            .is_err()
        {
            return Err(VaultError::Incomplete);
        }
        // A result is accepted only after readback and profile/origin validation.
        let saved = self.record(&id).map_err(|_| VaultError::Incomplete)?;
        if saved.origin != record.origin
            || saved.username != record.username
            || saved.password != record.password
        {
            return Err(VaultError::Incomplete);
        }
        Ok(id)
    }

    pub fn reveal(&self, id: &str, origin: &str) -> VResult<Zeroizing<String>> {
        let origin = normalize_origin(origin)?;
        let record = self.record(id)?;
        if record.origin != origin {
            return Err(VaultError::Foreign);
        }
        Ok(Zeroizing::new(record.password.clone()))
    }

    pub fn delete(&mut self, id: &str, origin: &str) -> VResult<()> {
        let index = self
            .index
            .ids
            .iter()
            .position(|known| known == id)
            .ok_or(VaultError::Missing)?;
        match self.record(id) {
            Ok(record) => {
                if normalize_origin(origin)? != record.origin {
                    return Err(VaultError::Foreign);
                }
                self.backend.delete(&self.index.namespace, id)?;
                if self.backend.get(&self.index.namespace, id)?.is_some() {
                    return Err(VaultError::Incomplete);
                }
            }
            Err(VaultError::Missing) if origin.is_empty() => (), // remove a stale index entry only.
            Err(e) => return Err(e),
        }
        let removed = self.index.ids.remove(index);
        if write_index(&self.directory, &self.index).is_err() {
            self.index.ids.insert(index, removed);
            return Err(VaultError::Incomplete);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        cell::{Cell, RefCell},
        collections::HashMap,
        rc::Rc,
    };

    #[derive(Clone, Default)]
    struct Fake {
        values: Rc<RefCell<HashMap<(String, String), Vec<u8>>>>,
        fail: Rc<Cell<bool>>,
        put_budget: Rc<Cell<Option<usize>>>,
    }
    impl SecretBackend for Fake {
        fn get(&self, ns: &str, id: &str) -> VResult<Option<Zeroizing<Vec<u8>>>> {
            if self.fail.get() {
                return Err(VaultError::Unavailable);
            }
            Ok(self
                .values
                .borrow()
                .get(&(ns.into(), id.into()))
                .cloned()
                .map(Zeroizing::new))
        }
        fn put(&self, ns: &str, id: &str, value: &[u8]) -> VResult<()> {
            if self.fail.get() {
                return Err(VaultError::Unavailable);
            }
            if let Some(budget) = self.put_budget.get() {
                if budget == 0 {
                    return Err(VaultError::Unavailable);
                }
                self.put_budget.set(Some(budget - 1));
            }
            self.values
                .borrow_mut()
                .insert((ns.into(), id.into()), value.to_vec());
            Ok(())
        }
        fn delete(&self, ns: &str, id: &str) -> VResult<()> {
            if self.fail.get() {
                return Err(VaultError::Unavailable);
            }
            self.values.borrow_mut().remove(&(ns.into(), id.into()));
            Ok(())
        }
    }

    #[test]
    fn exact_origin_and_invalid_urls() {
        assert_eq!(
            normalize_origin("https://example.test:443/a?secret=test").unwrap(),
            "https://example.test"
        );
        assert_eq!(
            normalize_origin("https://example.test:444/").unwrap(),
            "https://example.test:444"
        );
        for bad in [
            "file:///tmp/test",
            "low://settings",
            "data:text/html,test",
            "https://name:password@example.test/",
            "http://",
            "https://example.test/\n",
        ] {
            assert_eq!(normalize_origin(bad).unwrap_err(), VaultError::Invalid);
        }
    }

    #[test]
    fn opaque_index_binding_reopen_and_delete() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let backend = Fake::default();
        let mut first = Vault::open(a.path(), "work", false, Box::new(backend.clone())).unwrap();
        let id = first
            .add(
                "https://example.test/path",
                "synthetic-user",
                "synthetic-password",
            )
            .unwrap();
        let raw = fs::read_to_string(a.path().join(INDEX)).unwrap();
        for secret in [
            "synthetic-user",
            "synthetic-password",
            "example.test",
            "work",
        ] {
            assert!(!raw.contains(secret));
        }
        assert!(is_id(&id));
        let second = Vault::open(b.path(), "home", false, Box::new(backend.clone())).unwrap();
        assert_eq!(
            second.reveal(&id, "https://example.test").err(),
            Some(VaultError::Missing)
        );
        assert_eq!(
            first.reveal(&id, "http://example.test").err(),
            Some(VaultError::Foreign)
        );
        assert_eq!(
            first.reveal(&id, "https://example.test:444").err(),
            Some(VaultError::Foreign)
        );
        assert_eq!(
            first.reveal(&id, "https://example.test.evil.test").err(),
            Some(VaultError::Foreign)
        );
        drop(first);
        let mut reopened = Vault::open(a.path(), "work", false, Box::new(backend.clone())).unwrap();
        assert!(reopened
            .reveal(&id, "https://example.test")
            .ok()
            .is_some_and(|s| s.as_str() == "synthetic-password"));
        fs::copy(a.path().join(INDEX), b.path().join(INDEX)).unwrap();
        let copied = Vault::open(b.path(), "home", false, Box::new(backend.clone())).unwrap();
        assert_eq!(
            copied.reveal(&id, "https://example.test").err(),
            Some(VaultError::Foreign)
        );
        assert_eq!(
            reopened.delete(&id, "https://evil.test").err(),
            Some(VaultError::Foreign)
        );
        reopened.delete(&id, "https://example.test").unwrap();
        assert!(reopened.list().unwrap().is_empty());
        assert!(backend.values.borrow().is_empty());
    }

    #[test]
    fn autofill_suggestions_match_only_available_accounts_on_exact_https_origin() {
        let root = tempfile::tempdir().unwrap();
        let backend = Fake::default();
        let mut vault = Vault::open(root.path(), "work", false, Box::new(backend.clone())).unwrap();
        let one = vault
            .add("https://example.test/a", "fixture-one", "synthetic-one")
            .unwrap();
        let two = vault
            .add("HTTPS://EXAMPLE.TEST:443/b", "fixture-two", "synthetic-two")
            .unwrap();
        let port = vault
            .add(
                "https://example.test:444/",
                "fixture-port",
                "synthetic-port",
            )
            .unwrap();
        let other = vault
            .add(
                "https://login.example.test/",
                "fixture-other",
                "synthetic-other",
            )
            .unwrap();
        let http = vault
            .add("http://example.test/", "fixture-http", "synthetic-http")
            .unwrap();
        let low = vault
            .add("https://low.settings/", "fixture-low", "synthetic-low")
            .unwrap();
        let before = fs::read(root.path().join(INDEX)).unwrap();

        let suggestions = vault
            .suggestions_for_origin("https://EXAMPLE.test:443/c@path?next=@fixture")
            .unwrap();
        assert_eq!(suggestions.len(), 2);
        assert!(suggestions
            .iter()
            .any(|s| s.id == one && s.username.as_str() == "fixture-one"));
        assert!(suggestions
            .iter()
            .any(|s| s.id == two && s.username.as_str() == "fixture-two"));
        let selected = vault
            .credential_for_autofill(&two, "https://example.test:443/new")
            .unwrap();
        assert!(
            selected.username.as_str() == "fixture-two"
                && selected.password.as_str() == "synthetic-two"
        );
        let port_accounts = vault
            .suggestions_for_origin("https://example.test:444/path")
            .unwrap();
        assert!(port_accounts.len() == 1 && port_accounts[0].id == port);
        let other_accounts = vault
            .suggestions_for_origin("https://login.example.test/else")
            .unwrap();
        assert!(other_accounts.len() == 1 && other_accounts[0].id == other);
        assert!(vault
            .suggestions_for_origin("https://example.test.evil.test/")
            .unwrap()
            .is_empty());
        for wrong in [
            "https://example.test:444",
            "https://login.example.test",
            "https://example.test.evil.test",
        ] {
            assert_eq!(
                vault.credential_for_autofill(&one, wrong).err(),
                Some(VaultError::Foreign)
            );
        }
        // Manual vault behavior is unchanged; never offer HTTP/low.* via autofill.
        assert!(vault.reveal(&http, "http://example.test").is_ok());
        assert!(vault.reveal(&low, "https://low.settings").is_ok());
        assert_eq!(
            vault
                .credential_for_autofill(&http, "https://example.test")
                .err(),
            Some(VaultError::Foreign)
        );
        for invalid in [
            "http://example.test",
            "low://settings",
            "https://low.settings",
            "https://LOW.settings:8443/path",
            "https://low",
            "https://low./",
            "file:///tmp/test",
            "data:text/html,test",
            "https:example.test",
            "https:///example.test",
            "https://",
            "https://user@example.test",
            "https://user:pass@example.test",
            "https://@example.test",
            "https://:pass@example.test",
            "https://example.test\\@evil.test",
            " https://example.test",
            "https://example.test/\n",
        ] {
            assert_eq!(
                vault.suggestions_for_origin(invalid).err(),
                Some(VaultError::Invalid)
            );
            assert_eq!(
                vault.credential_for_autofill(&one, invalid).err(),
                Some(VaultError::Invalid)
            );
        }
        backend.delete(&vault.index.namespace, &one).unwrap();
        let available = vault
            .suggestions_for_origin("https://example.test")
            .unwrap();
        assert!(available.len() == 1 && available[0].id == two);
        assert_eq!(
            vault
                .credential_for_autofill(&one, "https://example.test")
                .err(),
            Some(VaultError::Missing)
        );
        assert_eq!(fs::read(root.path().join(INDEX)).unwrap(), before);
        assert!(!String::from_utf8_lossy(&before).contains("synthetic-"));
        assert!(!String::from_utf8_lossy(&before).contains("fixture-"));
    }

    #[test]
    fn autofill_rejects_foreign_profile_corrupt_binding_and_unavailable_store() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let backend = Fake::default();
        assert_eq!(
            Vault::open(a.path(), "temporary", true, Box::new(backend.clone())).err(),
            Some(VaultError::Unsupported)
        );
        let mut work = Vault::open(a.path(), "work", false, Box::new(backend.clone())).unwrap();
        let empty = Vault::open(b.path(), "home", false, Box::new(backend.clone())).unwrap();
        let id = work
            .add("https://example.test", "fixture-user", "synthetic-password")
            .unwrap();
        assert_eq!(
            empty
                .credential_for_autofill(&id, "https://example.test")
                .err(),
            Some(VaultError::Missing)
        );
        assert!(empty
            .suggestions_for_origin("https://example.test")
            .unwrap()
            .is_empty());
        backend.fail.set(true);
        assert_eq!(
            empty.suggestions_for_origin("https://example.test").err(),
            Some(VaultError::Unavailable)
        );
        assert_eq!(
            work.suggestions_for_origin("https://example.test").err(),
            Some(VaultError::Unavailable)
        );
        assert_eq!(
            work.credential_for_autofill(&id, "https://example.test")
                .err(),
            Some(VaultError::Unavailable)
        );
        backend.fail.set(false);
        drop(empty);
        fs::copy(a.path().join(INDEX), b.path().join(INDEX)).unwrap();
        let foreign = Vault::open(b.path(), "home", false, Box::new(backend.clone())).unwrap();
        assert_eq!(
            foreign.suggestions_for_origin("https://example.test").err(),
            Some(VaultError::Foreign)
        );
        assert_eq!(
            foreign
                .credential_for_autofill(&id, "https://example.test")
                .err(),
            Some(VaultError::Foreign)
        );

        let key = (work.index.namespace.clone(), id.clone());
        let original = backend.values.borrow().get(&key).unwrap().clone();
        for field in ["namespace", "id", "profile", "origin"] {
            let mut corrupted: serde_json::Value = serde_json::from_slice(&original).unwrap();
            corrupted[field] = serde_json::json!("wrong-binding");
            backend
                .values
                .borrow_mut()
                .insert(key.clone(), serde_json::to_vec(&corrupted).unwrap());
            assert_eq!(
                work.suggestions_for_origin("https://example.test").err(),
                Some(VaultError::Foreign)
            );
            assert_eq!(
                work.credential_for_autofill(&id, "https://example.test")
                    .err(),
                Some(VaultError::Foreign)
            );
        }
        let mut corrupted: serde_json::Value = serde_json::from_slice(&original).unwrap();
        corrupted["password"] = serde_json::json!("");
        backend
            .values
            .borrow_mut()
            .insert(key, serde_json::to_vec(&corrupted).unwrap());
        assert_eq!(
            work.suggestions_for_origin("https://example.test").err(),
            Some(VaultError::Corrupt)
        );
        assert_eq!(
            work.credential_for_autofill(&id, "https://example.test")
                .err(),
            Some(VaultError::Corrupt)
        );
    }

    #[test]
    fn csv_preview_is_read_only_and_partial_os_failure_is_reported() {
        let root = tempfile::tempdir().unwrap();
        let backend = Fake::default();
        let mut vault = Vault::open(root.path(), "work", false, Box::new(backend.clone())).unwrap();
        let csv="url,username,password\nhttps://fixture.invalid,first,first-synthetic\nhttps://fixture.invalid,second,second-synthetic\nhttps://fixture.invalid,third,third-synthetic\n";
        let plan = crate::password_import::prepare(csv, &vault).unwrap();
        assert_eq!(plan.preview().additions, 3);
        assert!(backend.values.borrow().is_empty());
        assert!(!root.path().join(INDEX).exists());
        backend.put_budget.set(Some(1));
        let result = serde_json::to_value(plan.apply(&mut vault)).unwrap();
        assert_eq!(result["imported"], 1);
        assert_eq!(result["unconfirmed"], 1);
        assert_eq!(result["not_attempted"], 1);
        let rows = vault.list().unwrap();
        assert_eq!(rows.iter().filter(|r| r.available).count(), 1);
        let raw = fs::read_to_string(root.path().join(INDEX)).unwrap();
        assert!(
            !raw.contains("fixture.invalid")
                && !raw.contains("first-synthetic")
                && !raw.contains("second-synthetic")
        );
        let retry = crate::password_import::prepare(csv, &vault).unwrap();
        assert_eq!(retry.preview().duplicates, 1);
        assert_eq!(retry.preview().additions, 2);
    }

    #[test]
    fn failures_are_closed_without_plaintext_or_overwrite() {
        let a = tempfile::tempdir().unwrap();
        let backend = Fake::default();
        assert_eq!(
            Vault::open(a.path(), "temporary", true, Box::new(backend.clone())).err(),
            Some(VaultError::Unsupported)
        );
        backend.fail.set(true);
        assert_eq!(
            Vault::open(a.path(), "work", false, Box::new(backend.clone())).err(),
            Some(VaultError::Unavailable)
        );
        assert!(!a.path().join(INDEX).exists());
        backend.fail.set(false);
        let mut vault = Vault::open(a.path(), "work", false, Box::new(backend.clone())).unwrap();
        backend.fail.set(true);
        assert_eq!(
            vault.add("https://example.test", "user", "secret").err(),
            Some(VaultError::Unavailable)
        );
        assert!(!a.path().join(INDEX).exists());
        backend.fail.set(false);
        fs::write(a.path().join(INDEX), b"malformed").unwrap();
        assert_eq!(
            Vault::open(a.path(), "work", false, Box::new(backend)).err(),
            Some(VaultError::Corrupt)
        );
        assert_eq!(fs::read(a.path().join(INDEX)).unwrap(), b"malformed");
    }
}
