//! Production-shaped research adapter. Compiled ONLY into the independent
//! native integration test. No browser startup, Chrome IPC, or real user
//! profile path can reach this module yet. No UI-thread waits/pumping.
#![cfg(test)]

use crate::{
    profiles::ProfileSession,
    vault::{AutofillCredential, AutofillSuggestion},
    vault_native,
};
use std::{
    cell::Cell,
    path::PathBuf,
    rc::Rc,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Sender},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};
use wry::WebView;

fn random_id() -> Option<String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).ok()?;
    Some(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

// Captured from the owning locked profile, never supplied by a page or
// ordinary IPC. ProfileSession remains alive for worker lifetime.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct ProfileBinding {
    id: String,
    path: PathBuf,
    temporary: bool,
}
impl ProfileBinding {
    pub(crate) fn capture(profile: &ProfileSession) -> Option<Self> {
        Some(Self {
            id: profile.info().id.clone(),
            path: profile.path().canonicalize().ok()?,
            temporary: profile.info().temporary,
        })
    }
}
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct LiveBinding {
    profile: ProfileBinding,
    native_tab: u64,
    document_generation: u64,
    href: String,
    origin: String,
}
impl LiveBinding {
    // All fields originate in authoritative native navigation tracker and
    // app-owned selection. This constructor is not an IPC deserializer.
    pub(crate) fn from_native(
        profile: &ProfileBinding,
        tab: u64,
        generation: u64,
        href: &str,
        tls_valid: bool,
        active: bool,
    ) -> Option<Self> {
        if profile.temporary
            || !tls_valid
            || !active
            || generation == 0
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
        if authority.contains('@')
            || authority.is_empty()
            || !url.username().is_empty()
            || url.password().is_some()
            || host.starts_with("low.")
            || host.ends_with('.')
            || url.scheme() != "https"
            || url.as_str() != href
        {
            return None;
        }
        Some(Self {
            profile: profile.clone(),
            native_tab: tab,
            document_generation: generation,
            href: href.to_owned(),
            origin: url.origin().ascii_serialization(),
        })
    }
    pub(crate) fn origin(&self) -> &str {
        &self.origin
    }
    pub(crate) fn href(&self) -> &str {
        &self.href
    }
}

// Native endpoint binding is only constructed by the research harness after
// the real top-frame unique/named world proof. In production the constructor
// must belong to a nonblocking native context-bootstrap controller.
#[derive(Clone)]
struct WorldLease {
    epoch: Rc<Cell<u64>>,
    expected: u64,
}
impl WorldLease {
    fn valid(&self) -> bool {
        self.epoch.get() == self.expected
    }
}
pub(crate) struct WorldBinding {
    native_name: String,
    document: LiveBinding,
    lease: WorldLease,
}
impl WorldBinding {
    pub(crate) fn bind_owned_world(
        native_name: String,
        document: LiveBinding,
        epoch: Rc<Cell<u64>>,
        expected: u64,
    ) -> Option<Self> {
        let lease = WorldLease { epoch, expected };
        if native_name.is_empty() || native_name.len() > 512 || !lease.valid() {
            return None;
        }
        Some(Self {
            native_name,
            document,
            lease,
        })
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Request(String);
#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Probe,
    Suggestions,
    Selection,
    Credential,
    Fill,
}
struct Attempt {
    id: Request,
    binding: LiveBinding,
    world: WorldBinding,
    nonce: String,
    expires: Instant,
    phase: Phase,
    visible_token: Option<String>,
    offered: Vec<String>,
    cancelled: Arc<AtomicBool>,
}
impl Drop for Attempt {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
    }
}

// No Debug or Serialize for these command/event/effect types. Credential
// ownership stays Zeroizing and is never accessible to a Chrome suggestion.
pub(crate) enum WorkerCommand {
    Suggestions {
        request: Request,
        profile: ProfileBinding,
        origin: String,
        cancelled: Arc<AtomicBool>,
        expires: Instant,
    },
    Credential {
        request: Request,
        profile: ProfileBinding,
        origin: String,
        selected: String,
        cancelled: Arc<AtomicBool>,
        expires: Instant,
    },
    Stop,
}
pub(crate) enum Callback {
    Probe {
        request: Request,
        ok: bool,
    },
    Suggestions {
        request: Request,
        result: Result<Vec<AutofillSuggestion>, ()>,
    },
    Credential {
        request: Request,
        result: Result<AutofillCredential, ()>,
    },
    Fill {
        request: Request,
        ok: bool,
    },
}
impl Callback {
    fn request(&self) -> &Request {
        match self {
            Self::Probe { request, .. }
            | Self::Suggestions { request, .. }
            | Self::Credential { request, .. }
            | Self::Fill { request, .. } => request,
        }
    }
}
pub(crate) struct NativeCall {
    request: Request,
    binding: LiveBinding,
    world: String,
    nonce: String,
    lease: WorldLease,
    credential: Option<AutofillCredential>,
    cancelled: Arc<AtomicBool>,
    expires: Instant,
}
impl NativeCall {
    fn done(self, ok: bool) -> Callback {
        if self.credential.is_some() {
            Callback::Fill {
                request: self.request,
                ok,
            }
        } else {
            Callback::Probe {
                request: self.request,
                ok,
            }
        }
    }
}
pub(crate) enum Effect {
    Native(NativeCall),
    Worker(WorkerCommand),
    Offer {
        token: String,
        origin: String,
        profile: String,
        suggestions: Vec<AutofillSuggestion>,
    },
    Done(bool),
    Ignore,
}

#[derive(Default)]
pub(crate) struct Controller {
    pending: Option<Attempt>,
}
impl Controller {
    pub(crate) fn cancel(&mut self) {
        self.pending.take();
    }
    pub(crate) fn begin(
        &mut self,
        live: Option<LiveBinding>,
        world: WorldBinding,
        deliberate_chrome_action: bool,
    ) -> Effect {
        self.cancel();
        let Some(binding) = live
            .filter(|b| deliberate_chrome_action && *b == world.document && world.lease.valid())
        else {
            return Effect::Done(false);
        };
        let (Some(id), Some(nonce)) = (random_id(), random_id()) else {
            return Effect::Done(false);
        };
        let id = Request(id);
        let cancelled = Arc::new(AtomicBool::new(false));
        let expires = Instant::now() + Duration::from_secs(15);
        let call = NativeCall {
            request: id.clone(),
            binding: binding.clone(),
            world: world.native_name.clone(),
            nonce: nonce.clone(),
            lease: world.lease.clone(),
            credential: None,
            cancelled: cancelled.clone(),
            expires,
        };
        self.pending = Some(Attempt {
            id,
            binding,
            world,
            nonce,
            expires,
            phase: Phase::Probe,
            visible_token: None,
            offered: Vec::new(),
            cancelled,
        });
        Effect::Native(call)
    }
    fn current(attempt: &Attempt, live: Option<&LiveBinding>) -> bool {
        live == Some(&attempt.binding)
            && attempt.world.lease.valid()
            && Instant::now() < attempt.expires
    }
    pub(crate) fn choose(
        &mut self,
        live: Option<&LiveBinding>,
        token: &str,
        selected: &str,
        deliberate_chrome_action: bool,
    ) -> Effect {
        let Some(mut pending) = self.pending.take() else {
            return Effect::Done(false);
        };
        if !deliberate_chrome_action
            || pending.phase != Phase::Selection
            || !Self::current(&pending, live)
            || pending.visible_token.take().as_deref() != Some(token)
            || !pending.offered.iter().any(|id| id == selected)
        {
            return Effect::Done(false);
        }
        pending.phase = Phase::Credential;
        pending.offered.clear();
        let effect = Effect::Worker(WorkerCommand::Credential {
            request: pending.id.clone(),
            profile: pending.binding.profile.clone(),
            origin: pending.binding.origin.clone(),
            selected: selected.to_owned(),
            cancelled: pending.cancelled.clone(),
            expires: pending.expires,
        });
        self.pending = Some(pending);
        effect
    }
    pub(crate) fn callback(&mut self, event: Callback, live: Option<&LiveBinding>) -> Effect {
        let Some(attempt) = self.pending.as_ref() else {
            return Effect::Ignore;
        };
        // A stale event must not cancel a newer attempt; a stale credential
        // is dropped/zeroized when its private callback is discarded.
        if event.request() != &attempt.id {
            return Effect::Ignore;
        }
        let mut pending = self.pending.take().expect("checked");
        if !Self::current(&pending, live) {
            return Effect::Done(false);
        }
        let effect = match (pending.phase, event) {
            (Phase::Probe, Callback::Probe { ok: true, .. }) => {
                pending.phase = Phase::Suggestions;
                Effect::Worker(WorkerCommand::Suggestions {
                    request: pending.id.clone(),
                    profile: pending.binding.profile.clone(),
                    origin: pending.binding.origin.clone(),
                    cancelled: pending.cancelled.clone(),
                    expires: pending.expires,
                })
            }
            (
                Phase::Suggestions,
                Callback::Suggestions {
                    result: Ok(rows), ..
                },
            ) if !rows.is_empty() => {
                let Some(token) = random_id() else {
                    return Effect::Done(false);
                };
                pending.offered = rows.iter().map(|row| row.id.clone()).collect();
                pending.visible_token = Some(token.clone());
                pending.phase = Phase::Selection;
                Effect::Offer {
                    token,
                    origin: pending.binding.origin.clone(),
                    profile: pending.binding.profile.id.clone(),
                    suggestions: rows,
                }
            }
            (
                Phase::Credential,
                Callback::Credential {
                    result: Ok(credential),
                    ..
                },
            ) => {
                pending.phase = Phase::Fill;
                Effect::Native(NativeCall {
                    request: pending.id.clone(),
                    binding: pending.binding.clone(),
                    world: pending.world.native_name.clone(),
                    nonce: pending.nonce.clone(),
                    lease: pending.world.lease.clone(),
                    credential: Some(credential),
                    cancelled: pending.cancelled.clone(),
                    expires: pending.expires,
                })
            }
            (Phase::Fill, Callback::Fill { ok, .. }) => return Effect::Done(ok),
            _ => return Effect::Done(false),
        };
        self.pending = Some(pending);
        effect
    }
}

// OS-bound worker creates and owns its Vault in its own thread; Vault and its
// native backend never cross threads. No writes or fallback profile.
pub(crate) struct Worker {
    sender: Sender<WorkerCommand>,
    join: Option<thread::JoinHandle<()>>,
}
impl Worker {
    pub(crate) fn start(profile: ProfileBinding, events: Sender<Callback>) -> Self {
        let (sender, receiver) = mpsc::channel();
        let join = thread::spawn(move || {
            // Lazily open only on the first current, profile-bound command.
            // No OS backend probe from idle startup or misrouted requests.
            let mut vault = None;
            let open =
                || vault_native::open_test_profile(&profile.path, &profile.id, profile.temporary);
            for command in receiver {
                let callback = match command {
                    WorkerCommand::Suggestions {
                        request,
                        profile: bound,
                        origin,
                        cancelled,
                        expires,
                    } => Callback::Suggestions {
                        request,
                        result: if bound == profile
                            && !cancelled.load(Ordering::Acquire)
                            && Instant::now() < expires
                        {
                            let result = vault
                                .get_or_insert_with(&open)
                                .as_ref()
                                .map_err(|_| ())
                                .and_then(|v| v.suggestions_for_origin(&origin).map_err(|_| ()));
                            if cancelled.load(Ordering::Acquire) || Instant::now() >= expires {
                                Err(())
                            } else {
                                result
                            }
                        } else {
                            Err(())
                        },
                    },
                    WorkerCommand::Credential {
                        request,
                        profile: bound,
                        origin,
                        selected,
                        cancelled,
                        expires,
                    } => Callback::Credential {
                        request,
                        result: if bound == profile
                            && !cancelled.load(Ordering::Acquire)
                            && Instant::now() < expires
                        {
                            let result = vault
                                .get_or_insert_with(&open)
                                .as_ref()
                                .map_err(|_| ())
                                .and_then(|v| {
                                    v.credential_for_autofill(&selected, &origin)
                                        .map_err(|_| ())
                                });
                            if cancelled.load(Ordering::Acquire) || Instant::now() >= expires {
                                Err(())
                            } else {
                                result
                            }
                        } else {
                            Err(())
                        },
                    },
                    WorkerCommand::Stop => break,
                };
                if events.send(callback).is_err() {
                    break;
                }
            }
        });
        Self {
            sender,
            join: Some(join),
        }
    }
    pub(crate) fn send(&self, command: WorkerCommand) -> bool {
        self.sender.send(command).is_ok()
    }
    // Test teardown only (never UI). Production joins from shutdown worker.
    pub(crate) fn join_fixture(mut self) {
        let _ = self.sender.send(WorkerCommand::Stop);
        if let Some(join) = self.join.take() {
            join.join().expect("fixture worker")
        }
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.sender.send(WorkerCommand::Stop);
    }
}

// Dispatch receives the new authoritative native snapshot immediately before
// scheduling. Secrets remain in private typed native arguments. Native callbacks
// post only request ID + boolean; the caller checks live stamp again.
pub(crate) fn dispatch(
    view: &WebView,
    call: NativeCall,
    live: Option<&LiveBinding>,
    events: Sender<Callback>,
) {
    if live != Some(&call.binding)
        || !call.lease.valid()
        || call.cancelled.load(Ordering::Acquire)
        || Instant::now() >= call.expires
    {
        let _ = events.send(call.done(false));
        return;
    }
    native_dispatch(view, call, events);
}

#[cfg(target_os = "linux")]
fn native_dispatch(view: &WebView, call: NativeCall, events: Sender<Callback>) {
    use javascriptcore::ValueExt;
    use webkit2gtk::{gio, glib::VariantDict, WebViewExt};
    use wry::WebViewExtUnix;
    let args = VariantDict::new(None);
    args.insert("origin", call.binding.origin.as_str());
    args.insert("href", call.binding.href.as_str());
    args.insert("nonce", call.nonce.as_str());
    let filling = call.credential.is_some();
    let body = if let Some(ref credential) = call.credential {
        args.insert("username", credential.username.as_str());
        args.insert("password", credential.password.as_str());
        "return globalThis.lowSyntheticCredentialConfirm?.(origin,href,nonce,username,password)===true"
    } else {
        "return globalThis.lowMarkerProbe?.(origin,href,nonce)===true"
    };
    let args = args.end();
    let request = call.request.clone();
    view.webview().call_async_javascript_function(
        body,
        Some(&args),
        Some(&call.world),
        None,
        None::<&gio::Cancellable>,
        move |result| {
            let ok = result.is_ok_and(|value| value.is_boolean() && value.to_boolean());
            let callback = if filling {
                Callback::Fill { request, ok }
            } else {
                Callback::Probe { request, ok }
            };
            let _ = events.send(callback);
        },
    );
    // The Rust credential is dropped/zeroized here. Native immutable copies
    // in the GLib argument variant / renderer are outside Rust's control.
}

#[cfg(windows)]
fn native_dispatch(view: &WebView, call: NativeCall, events: Sender<Callback>) {
    use serde::{Deserialize, Serialize};
    use webview2_com::CallDevToolsProtocolMethodCompletedHandler;
    use windows::core::{w, PCWSTR};
    use wry::WebViewExtWindows;
    use zeroize::Zeroizing;
    #[derive(Serialize)]
    struct Argument<'a> {
        value: &'a str,
    }
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Params<'a> {
        function_declaration: &'static str,
        unique_context_id: &'a str,
        arguments: Vec<Argument<'a>>,
        silent: bool,
        return_by_value: bool,
    }
    #[derive(Deserialize)]
    struct BoolValue {
        value: Option<bool>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct ResultOnly {
        result: Option<BoolValue>,
        exception_details: Option<serde::de::IgnoredAny>,
    }
    let mut arguments = vec![
        Argument {
            value: &call.binding.origin,
        },
        Argument {
            value: &call.binding.href,
        },
        Argument { value: &call.nonce },
    ];
    let filling = call.credential.is_some();
    let function = if let Some(ref credential) = call.credential {
        arguments.push(Argument {
            value: credential.username.as_str(),
        });
        arguments.push(Argument {
            value: credential.password.as_str(),
        });
        "function(origin,href,nonce,username,password){return globalThis.lowSyntheticCredentialConfirm?.(origin,href,nonce,username,password)===true}"
    } else {
        "function(origin,href,nonce){return globalThis.lowMarkerProbe?.(origin,href,nonce)===true}"
    };
    let params = Params {
        function_declaration: function,
        unique_context_id: &call.world,
        arguments,
        silent: true,
        return_by_value: true,
    };
    let Ok(data) = serde_json::to_string(&params) else {
        let _ = events.send(call.done(false));
        return;
    };
    let data = Zeroizing::new(data);
    let wide = Zeroizing::new(data.encode_utf16().chain([0]).collect::<Vec<_>>());
    let request = call.request.clone();
    let callback_events = events.clone();
    let handler =
        CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |status, data| {
            let data = Zeroizing::new(data);
            let ok = status.is_ok()
                && serde_json::from_str::<ResultOnly>(&data).is_ok_and(|r| {
                    r.exception_details.is_none() && r.result.is_some_and(|v| v.value == Some(true))
                });
            let callback = if filling {
                Callback::Fill { request, ok }
            } else {
                Callback::Probe { request, ok }
            };
            let _ = callback_events.send(callback);
            Ok(())
        }));
    // No credential-bearing HSTRING: caller-owned UTF-16 storage is wiped
    // immediately after the native COM method accepts its arguments.
    let result = unsafe {
        view.webview().CallDevToolsProtocolMethod(
            w!("Runtime.callFunctionOn"),
            PCWSTR(wide.as_ptr()),
            &handler,
        )
    };
    if result.is_err() {
        let _ = events.send(call.done(false));
    }
}
