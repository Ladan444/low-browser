//! Single app-owned access lease for the current locked profile. Manual
//! management and a future autofill worker cannot open concurrent Vault
//! snapshots. Acquisition is nonblocking; a worker retains its lease until
//! its native store is dropped, not until the UI closes or cancellation.
use crate::{
    profiles,
    vault::{Vault, VaultError},
    vault_native,
};
use std::{
    ops::{Deref, DerefMut},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
};

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct ProfileBinding {
    id: String,
    label: String,
    directory: PathBuf,
}
impl ProfileBinding {
    pub(crate) fn active() -> Result<Self, VaultError> {
        let (info, path) = profiles::active_vault_identity().ok_or(VaultError::Unsupported)?;
        if info.temporary {
            return Err(VaultError::Unsupported);
        }
        // ProfileSession already canonicalizes, validates path components and
        // owns the lock; detect a changed/aliased profile path before access.
        let directory = path.canonicalize().map_err(|_| VaultError::Index)?;
        if directory != path {
            return Err(VaultError::Foreign);
        }
        Ok(Self {
            id: info.id,
            label: info.label,
            directory,
        })
    }
    pub(crate) fn id(&self) -> &str {
        &self.id
    }
    pub(crate) fn label(&self) -> &str {
        &self.label
    }
    pub(crate) fn directory(&self) -> &Path {
        &self.directory
    }
    pub(crate) fn is_current(&self) -> bool {
        Self::active().is_ok_and(|value| value == *self)
    }
}

// LOW owns one locked active profile per process. Even a second Engine
// or mistakenly constructed Access handle shares the same exclusive slot.
static OCCUPIED: OnceLock<Arc<Mutex<bool>>> = OnceLock::new();
#[derive(Clone)]
pub(crate) struct Access {
    occupied: Arc<Mutex<bool>>,
}
impl Default for Access {
    fn default() -> Self {
        Self {
            occupied: OCCUPIED.get_or_init(|| Arc::new(Mutex::new(false))).clone(),
        }
    }
}
pub(crate) struct Lease {
    profile: ProfileBinding,
    occupied: Arc<Mutex<bool>>,
}
impl Lease {
    pub(crate) fn profile(&self) -> &ProfileBinding {
        &self.profile
    }
}
impl Drop for Lease {
    fn drop(&mut self) {
        // No native I/O under this mutex. On poisoning, leave future
        // acquisitions fail-closed instead of opening a second Vault.
        if let Ok(mut occupied) = self.occupied.lock() {
            *occupied = false
        }
    }
}
impl Access {
    pub(crate) fn acquire(&self, profile: ProfileBinding) -> Result<Lease, VaultError> {
        if !profile.is_current() {
            return Err(VaultError::Foreign);
        }
        let mut occupied = self.occupied.try_lock().map_err(|_| VaultError::Busy)?;
        if *occupied {
            return Err(VaultError::Busy);
        }
        *occupied = true;
        Ok(Lease {
            profile,
            occupied: self.occupied.clone(),
        })
    }
    #[cfg(test)]
    pub(crate) fn busy(&self) -> bool {
        self.occupied.try_lock().map_or(true, |value| *value)
    }
}

/// The existing manual vault UI retains its behavior. This wrapper ensures
/// the Vault (including OS backend) drops before releasing the exclusive lease.
pub(crate) struct ManualVault {
    vault: Vault,
    _lease: Lease,
}
impl ManualVault {
    pub(crate) fn open(access: &Access) -> Result<Self, VaultError> {
        let lease = access.acquire(ProfileBinding::active()?)?;
        let vault = vault_native::open_bound(&lease)?;
        Ok(Self {
            vault,
            _lease: lease,
        })
    }
}
impl Deref for ManualVault {
    type Target = Vault;
    fn deref(&self) -> &Vault {
        &self.vault
    }
}
impl DerefMut for ManualVault {
    fn deref_mut(&mut self) -> &mut Vault {
        &mut self.vault
    }
}
