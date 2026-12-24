//! The native credential-store adapter is explicit on each supported OS.
//! keyring's mock store is never selected in production.
use crate::vault::{SecretBackend, Vault, VaultError};
use zeroize::Zeroizing;

#[cfg(any(windows, target_os = "linux"))]
struct Native;

#[cfg(target_os = "linux")]
fn entry(namespace: &str, id: &str) -> Result<keyring::Entry, VaultError> {
    let service = format!("low-browser-vault-v1.{namespace}");
    let builder = keyring::secret_service::default_credential_builder();
    // Only opaque random IDs are os-store lookup attributes. Using the
    // concrete builder prevents accidental selection of keyring's mock store.
    let credential = builder
        .build(None, &service, id)
        .map_err(|_| VaultError::Unavailable)?;
    Ok(keyring::Entry::new_with_credential(credential))
}

#[cfg(target_os = "linux")]
impl SecretBackend for Native {
    fn get(&self, namespace: &str, id: &str) -> Result<Option<Zeroizing<Vec<u8>>>, VaultError> {
        match entry(namespace, id)?.get_secret() {
            Ok(value) => Ok(Some(Zeroizing::new(value))),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(_) => Err(VaultError::Unavailable),
        }
    }
    fn put(&self, namespace: &str, id: &str, value: &[u8]) -> Result<(), VaultError> {
        entry(namespace, id)?
            .set_secret(value)
            .map_err(|_| VaultError::Unavailable)
    }
    fn delete(&self, namespace: &str, id: &str) -> Result<(), VaultError> {
        entry(namespace, id)?
            .delete_credential()
            .map_err(|_| VaultError::Unavailable)
    }
}

#[cfg(windows)]
mod windows_store {
    use super::*;
    use windows::{
        core::{HRESULT, PCWSTR, PWSTR},
        Win32::{
            Foundation::ERROR_NOT_FOUND,
            Security::Credentials::{
                CredDeleteW, CredFree, CredReadW, CredWriteW, CREDENTIALW,
                CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC,
            },
        },
    };
    use zeroize::Zeroize;

    fn target(namespace: &str, id: &str) -> Vec<u16> {
        format!("low-browser-vault-v1.{namespace}.{id}")
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect()
    }

    struct ReadCredential(*mut CREDENTIALW);
    impl Drop for ReadCredential {
        fn drop(&mut self) {
            // SAFETY: CredReadW owns one OS allocation, valid until CredFree.
            // Its validated blob is mutable; erase that temporary copy first.
            unsafe {
                if self.0.is_null() {
                    return;
                }
                let c = &*self.0;
                if !c.CredentialBlob.is_null() && c.CredentialBlobSize <= 2560 {
                    std::slice::from_raw_parts_mut(c.CredentialBlob, c.CredentialBlobSize as usize)
                        .zeroize();
                }
                CredFree(self.0.cast());
            }
        }
    }

    impl SecretBackend for Native {
        fn get(&self, namespace: &str, id: &str) -> Result<Option<Zeroizing<Vec<u8>>>, VaultError> {
            let target = target(namespace, id);
            let mut raw = std::ptr::null_mut();
            // SAFETY: target is terminated UTF-16, output points to a local
            // pointer; the returned OS allocation is guarded immediately.
            match unsafe { CredReadW(PCWSTR(target.as_ptr()), CRED_TYPE_GENERIC, None, &mut raw) } {
                Ok(()) => (),
                Err(error) if error.code() == HRESULT::from_win32(ERROR_NOT_FOUND.0) => {
                    return Ok(None)
                }
                Err(_) => return Err(VaultError::Unavailable),
            }
            let owned = ReadCredential(raw);
            let c = unsafe { owned.0.as_ref() }.ok_or(VaultError::Unavailable)?;
            if c.Type != CRED_TYPE_GENERIC
                || c.Persist != CRED_PERSIST_LOCAL_MACHINE
                || c.CredentialBlob.is_null()
                || c.CredentialBlobSize == 0
                || c.CredentialBlobSize > 2400
            {
                return Err(VaultError::Corrupt);
            }
            // SAFETY: the OS returned the blob pointer and its validated size.
            let bytes = unsafe {
                std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize)
            }
            .to_vec();
            Ok(Some(Zeroizing::new(bytes)))
        }
        fn put(&self, namespace: &str, id: &str, value: &[u8]) -> Result<(), VaultError> {
            if value.is_empty() || value.len() > 2400 {
                return Err(VaultError::Invalid);
            }
            let mut target = target(namespace, id);
            let mut username: Vec<u16> = id.encode_utf16().chain(std::iter::once(0)).collect();
            let mut secret = Zeroizing::new(value.to_vec());
            // CRED_PERSIST_LOCAL_MACHINE keeps this current-user credential on
            // the local Windows machine rather than requesting roaming.
            let credential = CREDENTIALW {
                Type: CRED_TYPE_GENERIC,
                TargetName: PWSTR(target.as_mut_ptr()),
                UserName: PWSTR(username.as_mut_ptr()),
                CredentialBlobSize: secret.len() as u32,
                CredentialBlob: secret.as_mut_ptr(),
                Persist: CRED_PERSIST_LOCAL_MACHINE,
                ..Default::default()
            };
            // SAFETY: all backing allocations outlive the synchronous OS API.
            unsafe { CredWriteW(&credential, 0) }.map_err(|_| VaultError::Unavailable)
        }
        fn delete(&self, namespace: &str, id: &str) -> Result<(), VaultError> {
            let target = target(namespace, id);
            unsafe { CredDeleteW(PCWSTR(target.as_ptr()), CRED_TYPE_GENERIC, None) }
                .map_err(|_| VaultError::Unavailable)
        }
    }
}

pub fn open() -> Result<Vault, VaultError> {
    #[cfg(any(windows, target_os = "linux"))]
    {
        let info = crate::profiles::active_info();
        let dir = crate::profiles::active_dir().ok_or(VaultError::Unsupported)?;
        Vault::open(&dir, &info.id, info.temporary, Box::new(Native))
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    Err(VaultError::Unsupported)
}

// Research harness only: opens the real OS backend from the caller's
// explicitly captured, locked fixture profile. No global profile mutation.
#[cfg(all(test, any(windows, target_os = "linux")))]
pub(crate) fn open_test_profile(
    directory: &std::path::Path,
    profile: &str,
    temporary: bool,
) -> Result<Vault, VaultError> {
    Vault::open(directory, profile, temporary, Box::new(Native))
}

#[cfg(all(test, any(windows, target_os = "linux")))]
#[test]
#[ignore = "requires an OS credential store; uses only synthetic random-ID records"]
fn native_vault_roundtrip() {
    let root = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let mut vault = Vault::open(root.path(), "test-a", false, Box::new(Native)).unwrap();
    let id = vault
        .add(
            "https://fixture.invalid",
            "synthetic-username",
            "synthetic-credential",
        )
        .unwrap();
    let second = Vault::open(other.path(), "test-b", false, Box::new(Native)).unwrap();
    let cross_profile = second.reveal(&id, "https://fixture.invalid").err();
    let cross_origin = vault.reveal(&id, "https://other.invalid").err();
    let index_is_opaque = std::fs::read_to_string(root.path().join("vault-index-v1.json"))
        .is_ok_and(|index| !index.contains("synthetic") && !index.contains("fixture.invalid"));
    drop(vault);
    let mut reopened = Vault::open(root.path(), "test-a", false, Box::new(Native)).unwrap();
    let readback = reopened
        .reveal(&id, "https://fixture.invalid")
        .is_ok_and(|s| s.as_str() == "synthetic-credential");
    // Delete the synthetic credential before assertions to avoid a leftover secret
    // on a runner even when an isolation assertion fails.
    reopened.delete(&id, "https://fixture.invalid").unwrap();
    assert!(reopened.list().unwrap().is_empty());
    assert_eq!(cross_profile, Some(VaultError::Missing));
    assert_eq!(cross_origin, Some(VaultError::Foreign));
    assert!(index_is_opaque && readback);
}
