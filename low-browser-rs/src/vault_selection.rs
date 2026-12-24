//! Test-only staged trusted account selection. Real exclusive OS-vault
//! ownership, exact origin and one-shot selection; no production IPC
//! route, no production context proof, no credential release to a page.
#![cfg(test)]
use crate::{
    ipc_policy::Source,
    vault::{AutofillCredential, AutofillSuggestion, VaultError},
    vault_access::{Access, ProfileBinding},
    vault_native,
};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};

fn nonce() -> Result<String, VaultError> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|_| VaultError::Unavailable)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

// Fixture-only constructor: in production the authoritative native
// HTTPS/TLS/frame/context owner must be integrated before this can be
// constructed. Do not equate the simulated proof with a live HTTPS page.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Target {
    profile: ProfileBinding,
    instance: u64,
    document: u64,
    href: String,
    origin: String,
}
impl Target {
    pub(crate) fn fixture(
        profile: ProfileBinding,
        instance: u64,
        document: u64,
        href: &str,
    ) -> Option<Self> {
        if instance == 0
            || document == 0
            || !profile.is_current()
            || href.len() > 1024
            || href.trim() != href
            || href.contains('\\')
            || href.chars().any(|c| c.is_control())
        {
            return None;
        }
        let authority = href
            .strip_prefix("https://")?
            .split(['/', '?', '#'])
            .next()?;
        let url = url::Url::parse(href).ok()?;
        let host = url.host_str()?;
        if authority.is_empty()
            || authority.contains('@')
            || !url.username().is_empty()
            || url.password().is_some()
            || host == "low"
            || host.starts_with("low.")
            || host.ends_with('.')
            || url.scheme() != "https"
            || url.as_str() != href
        {
            return None;
        }
        Some(Self {
            profile,
            instance,
            document,
            href: href.to_owned(),
            origin: url.origin().ascii_serialization(),
        })
    }
}

#[derive(Clone)]
struct Request {
    id: String,
    target: Target,
    expires: Instant,
    cancelled: Arc<AtomicBool>,
}
impl Request {
    fn current(&self, live: &Target) -> bool {
        &self.target == live
            && self.target.profile.is_current()
            && !self.cancelled.load(Ordering::Acquire)
            && Instant::now() < self.expires
    }
}
pub(crate) struct Lookup(Request);
pub(crate) struct Offer {
    pub(crate) token: String,
    pub(crate) origin: String,
    pub(crate) profile: String,
    pub(crate) rows: Vec<AutofillSuggestion>,
}
pub(crate) struct AuthorizedSelection {
    request: Request,
    id: String,
}
struct Pending {
    request: Request,
    token: Option<String>,
    offered: Vec<String>,
    selected: Option<String>,
    offered_once: bool,
}
impl Drop for Pending {
    fn drop(&mut self) {
        self.request.cancelled.store(true, Ordering::Release);
    }
}
#[derive(Default)]
pub(crate) struct Authority {
    pending: Option<Pending>,
}
impl Authority {
    pub(crate) fn cancel(&mut self) {
        self.pending.take();
    }
    pub(crate) fn begin(
        &mut self,
        source: Source,
        explicit: bool,
        live: &Target,
    ) -> Result<Lookup, VaultError> {
        // Untrusted callers cannot even cancel an existing authorised offer.
        if source != Source::Chrome || !explicit || !live.profile.is_current() {
            return Err(VaultError::Foreign);
        }
        self.cancel();
        let request = Request {
            id: nonce()?,
            target: live.clone(),
            expires: Instant::now() + Duration::from_secs(30),
            cancelled: Arc::new(AtomicBool::new(false)),
        };
        self.pending = Some(Pending {
            request: request.clone(),
            token: None,
            offered: Vec::new(),
            selected: None,
            offered_once: false,
        });
        Ok(Lookup(request))
    }
    pub(crate) fn offer(&mut self, reply: Suggestions, live: &Target) -> Result<Offer, VaultError> {
        let Some(pending) = self.pending.as_mut() else {
            return Err(VaultError::Invalid);
        };
        if pending.request.id != reply.request
            || !pending.request.current(live)
            || pending.offered_once
        {
            return Err(VaultError::Foreign);
        }
        let rows = reply.rows?;
        let token = nonce()?;
        pending.offered = rows.iter().map(|row| row.id.clone()).collect();
        pending.token = Some(token.clone());
        pending.offered_once = true;
        Ok(Offer {
            token,
            origin: live.origin.clone(),
            profile: live.profile.label().to_owned(),
            rows,
        })
    }
    pub(crate) fn select(
        &mut self,
        source: Source,
        explicit: bool,
        token: &str,
        id: &str,
        live: &Target,
    ) -> Result<AuthorizedSelection, VaultError> {
        if source != Source::Chrome {
            return Err(VaultError::Foreign);
        }
        // A trusted Chrome confirmation is one-shot even when stale or wrong.
        let Some(pending) = self.pending.as_mut() else {
            return Err(VaultError::Invalid);
        };
        let valid = explicit
            && pending.request.current(live)
            && pending.token.take().as_deref() == Some(token)
            && pending.offered.iter().any(|offered| offered == id);
        pending.offered.clear();
        if !valid {
            self.cancel();
            return Err(VaultError::Foreign);
        }
        // Keep the pending request alive (including cancellation flag) until
        // worker callback consumed, without allowing a second selection.
        pending.selected = Some(id.to_owned());
        Ok(AuthorizedSelection {
            request: pending.request.clone(),
            id: id.to_owned(),
        })
    }
    pub(crate) fn finish(
        &mut self,
        reply: Selected,
        live: &Target,
    ) -> Result<AutofillCredential, VaultError> {
        let Some(pending) = self.pending.take() else {
            return Err(VaultError::Invalid);
        };
        if pending.request.id != reply.request
            || pending.selected.as_deref() != Some(reply.selected.as_str())
            || !pending.request.current(live)
        {
            return Err(VaultError::Foreign);
        }
        reply.credential
    }
}

pub(crate) struct Suggestions {
    request: String,
    rows: Result<Vec<AutofillSuggestion>, VaultError>,
}
pub(crate) struct Selected {
    request: String,
    selected: String,
    credential: Result<AutofillCredential, VaultError>,
}
pub(crate) enum Reply {
    Suggestions(Suggestions),
    Selected(Selected),
}
enum Command {
    Select(AuthorizedSelection),
    Stop,
}
pub(crate) struct Worker {
    sender: Sender<Command>,
    pub(crate) reply: Receiver<Reply>,
    join: Option<thread::JoinHandle<()>>,
}
impl Worker {
    pub(crate) fn start(access: &Access, lookup: Lookup) -> Result<Self, VaultError> {
        let request = lookup.0;
        if !request.current(&request.target) {
            return Err(VaultError::Foreign);
        }
        // Acquire before spawn; opening the manual modal while this worker
        // runs must fail without opening a second index/backend.
        let lease = access.acquire(request.target.profile.clone())?;
        let (sender, commands) = mpsc::channel();
        let (tx, reply) = mpsc::channel();
        let join = thread::Builder::new()
            .name("low-vault-selection-fixture".into())
            .spawn(move || {
                // The thread owns its Vault; only read-only selectors are allowed.
                // Vault drops before lease even on open failure/panic/cancellation.
                let vault = vault_native::open_bound(&lease);
                let rows = if request.current(&request.target) {
                    vault
                        .as_ref()
                        .map_err(|e| *e)
                        .and_then(|v| v.suggestions_for_origin(&request.target.origin))
                } else {
                    Err(VaultError::Foreign)
                };
                let offered: Vec<String> = rows
                    .as_ref()
                    .map_or_else(|_| Vec::new(), |r| r.iter().map(|x| x.id.clone()).collect());
                let rows = if request.current(&request.target) {
                    rows
                } else {
                    Err(VaultError::Foreign)
                };
                if tx
                    .send(Reply::Suggestions(Suggestions {
                        request: request.id.clone(),
                        rows,
                    }))
                    .is_ok()
                {
                    // Exactly one selected opaque account on this worker, never
                    // generic selected ID from ordinary page IPC.
                    if let Ok(Command::Select(selection)) = commands
                        .recv_timeout(request.expires.saturating_duration_since(Instant::now()))
                    {
                        let valid = selection.request.id == request.id
                            && selection.request.target == request.target
                            && Arc::ptr_eq(&selection.request.cancelled, &request.cancelled)
                            && offered.iter().any(|id| id == &selection.id)
                            && request.current(&request.target);
                        let result = if valid {
                            vault.as_ref().map_err(|e| *e).and_then(|v| {
                                v.credential_for_autofill(&selection.id, &request.target.origin)
                            })
                        } else {
                            Err(VaultError::Foreign)
                        };
                        let credential = if request.current(&request.target) {
                            result
                        } else {
                            Err(VaultError::Foreign)
                        };
                        // This private fixture callback is never rendered in
                        // Chrome or sent to site: test checks and drops directly.
                        if tx
                            .send(Reply::Selected(Selected {
                                request: request.id.clone(),
                                selected: selection.id,
                                credential,
                            }))
                            .is_ok()
                        {
                            // Keep exclusive ownership until the fixture acknowledges
                            // completion/cancellation (or bounded expiry). Production
                            // must retain this through actual native commit callback.
                            let _ = commands.recv_timeout(
                                request.expires.saturating_duration_since(Instant::now()),
                            );
                        }
                    }
                }
                drop(vault);
                drop(lease);
            })
            .map_err(|_| VaultError::Unavailable)?;
        Ok(Self {
            sender,
            reply,
            join: Some(join),
        })
    }
    pub(crate) fn select(&self, selection: AuthorizedSelection) -> Result<(), VaultError> {
        self.sender
            .send(Command::Select(selection))
            .map_err(|_| VaultError::Unavailable)
    }
    pub(crate) fn stop_fixture(mut self) {
        let _ = self.sender.send(Command::Stop);
        if let Some(join) = self.join.take() {
            join.join().expect("synthetic OS-store worker")
        }
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.sender.send(Command::Stop);
    }
}
