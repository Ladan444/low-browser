//! Test-only nonblocking context owner. No production UI/IPC, password
//! retrieval or credential release here. All native callbacks publish a
//! bounded private event; only the outer event loop advances the owner.
#![cfg(test)]

use crate::autofill_adapter::{LiveBinding, WorldBinding};
use serde_json::{json, Value};
use std::{
    cell::Cell,
    rc::Rc,
    sync::mpsc::{self, Receiver, SyncSender},
    time::{Duration, Instant},
};
use wry::WebView;

const BOOTSTRAP: &str = include_str!("../tests/fixtures/native_autofill_marker.js");
fn nonce() -> Option<String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).ok()?;
    Some(bytes.iter().map(|b| format!("{b:02x}")).collect())
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    Runtime,
    Page,
    Frame,
    Create,
    VerifyFrame,
    Init,
    LinuxReady,
}
#[derive(Clone)]
pub(crate) struct Created {
    local: i64,
    unique: String,
    name: String,
    frame: String,
}
pub(crate) enum Event {
    Reply {
        request: String,
        step: Step,
        result: Result<Value, ()>,
    },
    Created(Created),
    Destroyed {
        local: Option<i64>,
        unique: Option<String>,
    },
}
pub(crate) enum Outcome {
    Pending,
    Ready(WorldBinding),
    Denied,
    Ignore,
}
struct Pending {
    request: String,
    live: LiveBinding,
    epoch: u64,
    expires: Instant,
    step: Step,
    name: String,
    frame: String,
    loader: String,
    local: Option<i64>,
    created: Option<Created>,
}

pub(crate) struct Owner<'a> {
    native: platform::Native<'a>,
    events: Receiver<Event>,
    pending: Option<Pending>,
}
impl<'a> Owner<'a> {
    // Must run before initial navigation of a participating view. Existing
    // fixture registers before its first native async adapter navigation.
    pub(crate) fn new(view: &'a WebView, allowed: &[&str]) -> Self {
        let (tx, events) = mpsc::sync_channel(64);
        Self {
            native: platform::Native::new(view, allowed, tx),
            events,
            pending: None,
        }
    }
    pub(crate) fn try_event(&self) -> Option<Event> {
        self.events.try_recv().ok()
    }
    pub(crate) fn cancel(&mut self) {
        self.pending.take();
        self.native.invalidate();
    }
    pub(crate) fn request(&mut self, live: Option<LiveBinding>, explicit_action: bool) -> Outcome {
        self.cancel();
        let Some(live) = live.filter(|_| explicit_action) else {
            return Outcome::Denied;
        };
        let Some(request) = nonce() else {
            return Outcome::Denied;
        };
        let Some(name) = self.native.name() else {
            return Outcome::Denied;
        };
        let mut pending = Pending {
            request,
            live,
            epoch: self.native.epoch(),
            expires: Instant::now() + Duration::from_secs(10),
            step: self.native.initial_step(),
            name,
            frame: String::new(),
            loader: String::new(),
            local: None,
            created: None,
        };
        if !self.native.schedule(&mut pending) {
            return Outcome::Denied;
        }
        self.pending = Some(pending);
        Outcome::Pending
    }
    fn current(&self, p: &Pending, live: Option<&LiveBinding>) -> bool {
        live == Some(&p.live) && self.native.epoch() == p.epoch && Instant::now() < p.expires
    }
    pub(crate) fn tick(&mut self, live: Option<&LiveBinding>) -> Outcome {
        if self
            .pending
            .as_ref()
            .is_some_and(|p| !self.current(p, live))
        {
            self.cancel();
            Outcome::Denied
        } else {
            Outcome::Pending
        }
    }
    pub(crate) fn handle(&mut self, event: Event, live: Option<&LiveBinding>) -> Outcome {
        let Some(mut pending) = self.pending.take() else {
            return Outcome::Ignore;
        };
        if !self.current(&pending, live) {
            return Outcome::Denied;
        }
        match event {
            Event::Created(created) => {
                // Native event can arrive before or after Page.createIsolatedWorld
                // completion. Correlate only this random world in the top frame.
                if pending.step == Step::Create
                    && created.name == pending.name
                    && created.frame == pending.frame
                {
                    if pending.created.is_some()
                        && pending
                            .created
                            .as_ref()
                            .is_some_and(|c| c.local != created.local || c.unique != created.unique)
                    {
                        return Outcome::Denied;
                    }
                    pending.created = Some(created);
                    return self.continue_create(pending);
                }
            }
            Event::Destroyed { local, unique } => {
                if pending.created.as_ref().is_some_and(|c| {
                    local == Some(c.local) || unique.as_deref() == Some(c.unique.as_str())
                }) || pending.local.is_some() && pending.local == local
                {
                    return Outcome::Denied;
                }
            }
            Event::Reply {
                request,
                step,
                result,
            } => {
                if request != pending.request {
                    self.pending = Some(pending);
                    return Outcome::Ignore;
                }
                if step != pending.step {
                    return Outcome::Denied;
                }
                let Ok(result) = result else {
                    return Outcome::Denied;
                };
                match step {
                    Step::Runtime => pending.step = Step::Page,
                    Step::Page => pending.step = Step::Frame,
                    Step::Frame => {
                        let frame = &result["frameTree"]["frame"];
                        let Some(id) = frame["id"].as_str().filter(|v| !v.is_empty()) else {
                            return Outcome::Denied;
                        };
                        let Some(loader) = frame["loaderId"].as_str().filter(|v| !v.is_empty())
                        else {
                            return Outcome::Denied;
                        };
                        if frame["url"].as_str() != Some(pending.live.href())
                            || frame["securityOrigin"].as_str() != Some(pending.live.origin())
                        {
                            return Outcome::Denied;
                        }
                        pending.frame = id.to_owned();
                        pending.loader = loader.to_owned();
                        pending.step = Step::Create;
                    }
                    Step::Create => {
                        let Some(local) = result["executionContextId"].as_i64() else {
                            return Outcome::Denied;
                        };
                        pending.local = Some(local);
                        return self.continue_create(pending);
                    }
                    Step::VerifyFrame => {
                        let frame = &result["frameTree"]["frame"];
                        if frame["id"].as_str() != Some(pending.frame.as_str())
                            || frame["loaderId"].as_str() != Some(pending.loader.as_str())
                            || frame["url"].as_str() != Some(pending.live.href())
                            || frame["securityOrigin"].as_str() != Some(pending.live.origin())
                        {
                            return Outcome::Denied;
                        }
                        pending.step = Step::Init;
                    }
                    Step::Init => {
                        if result.get("exceptionDetails").is_some()
                            || result["result"]["value"] != true
                        {
                            return Outcome::Denied;
                        }
                        let Some(context) = pending.created.take() else {
                            return Outcome::Denied;
                        };
                        return WorldBinding::bind_owned_world(
                            context.unique,
                            pending.live,
                            self.native.epoch_cell(),
                            pending.epoch,
                        )
                        .map_or(Outcome::Denied, Outcome::Ready);
                    }
                    Step::LinuxReady => {
                        if result != true {
                            return Outcome::Denied;
                        }
                        return WorldBinding::bind_owned_world(
                            pending.name,
                            pending.live,
                            self.native.epoch_cell(),
                            pending.epoch,
                        )
                        .map_or(Outcome::Denied, Outcome::Ready);
                    }
                }
                if !self.native.schedule(&mut pending) {
                    return Outcome::Denied;
                }
            }
        }
        self.pending = Some(pending);
        Outcome::Pending
    }
    fn continue_create(&mut self, mut pending: Pending) -> Outcome {
        if let (Some(local), Some(created)) = (pending.local, pending.created.as_ref()) {
            if local != created.local || created.unique.is_empty() {
                return Outcome::Denied;
            }
            pending.step = Step::VerifyFrame;
            if !self.native.schedule(&mut pending) {
                return Outcome::Denied;
            }
        }
        // Wait for either missing side of the event/result pair, without
        // blocking UI or polling from the owner.
        self.pending = Some(pending);
        Outcome::Pending
    }
}

impl Drop for Owner<'_> {
    fn drop(&mut self) {
        self.native.invalidate();
    }
}

fn advance(epoch: &Cell<u64>) {
    epoch.set(
        epoch
            .get()
            .checked_add(1)
            .expect("native context epoch exhausted"),
    );
}
fn reply(tx: &SyncSender<Event>, request: String, step: Step, result: Result<Value, ()>) {
    // Full queue means fail closed via expiry. Never block a native callback.
    let _ = tx.try_send(Event::Reply {
        request,
        step,
        result,
    });
}

#[cfg(target_os = "linux")]
mod platform {
    use super::*;
    use javascriptcore::ValueExt;
    use webkit2gtk::{
        gio,
        glib::{self, prelude::ObjectExt, VariantDict},
        LoadEvent, UserContentInjectedFrames, UserContentManager, UserContentManagerExt,
        UserScript, UserScriptInjectionTime, WebViewExt,
    };
    use wry::WebViewExtUnix;
    pub(super) struct Native<'a> {
        view: &'a WebView,
        manager: UserContentManager,
        script: UserScript,
        name: String,
        tx: SyncSender<Event>,
        epoch: Rc<Cell<u64>>,
        handlers: Vec<glib::SignalHandlerId>,
    }
    impl<'a> Native<'a> {
        pub fn new(view: &'a WebView, allowed: &[&str], tx: SyncSender<Event>) -> Self {
            let web = view.webview();
            let manager = web.user_content_manager().expect("native content manager");
            let name = format!("low-owner-fixture-{}", nonce().expect("fixture nonce"));
            let origins = json!(allowed);
            let source = format!(
                "if(window===window.top && {origins}.includes(location.origin)){{ {BOOTSTRAP} }}"
            );
            let script = UserScript::for_world(
                &source,
                UserContentInjectedFrames::TopFrame,
                UserScriptInjectionTime::Start,
                &name,
                &[],
                &[],
            );
            manager.add_script(&script);
            let epoch = Rc::new(Cell::new(0));
            let e = epoch.clone();
            let nav = web.connect_load_changed(move |_, event| {
                if matches!(event, LoadEvent::Started | LoadEvent::Redirected) {
                    advance(&e)
                }
            });
            let e = epoch.clone();
            let uri = web.connect_uri_notify(move |_| advance(&e));
            let e = epoch.clone();
            let failed = web.connect_load_failed(move |_, _, _, _| {
                advance(&e);
                false
            });
            Self {
                view,
                manager,
                script,
                name,
                tx,
                epoch,
                handlers: vec![nav, uri, failed],
            }
        }
        pub fn epoch(&self) -> u64 {
            self.epoch.get()
        }
        pub fn epoch_cell(&self) -> Rc<Cell<u64>> {
            self.epoch.clone()
        }
        pub fn invalidate(&self) {
            advance(&self.epoch);
        }

        pub fn name(&self) -> Option<String> {
            Some(self.name.clone())
        }
        pub fn initial_step(&self) -> Step {
            Step::LinuxReady
        }
        pub fn schedule(&self, p: &mut Pending) -> bool {
            if p.step != Step::LinuxReady {
                return false;
            }
            // Typed nonsecret native arguments to the registered document-start
            // world. No new ad-hoc world's global or ordinary DOM state.
            let args = VariantDict::new(None);
            args.insert("origin", p.live.origin());
            args.insert("href", p.live.href());
            let args = args.end();
            let tx = self.tx.clone();
            let request = p.request.clone();
            let step = p.step;
            self.view.webview().call_async_javascript_function(
                "return window===window.top && isSecureContext && location.origin===origin && location.href===href && typeof globalThis.lowMarkerProbe==='function' && typeof globalThis.lowSyntheticCredentialConfirm==='function'",
                Some(&args),Some(&self.name),None,None::<&gio::Cancellable>,move |result|{
                    let value=result.ok().filter(|v|v.is_boolean()).map(|v|json!(v.to_boolean())).ok_or(());
                    reply(&tx,request,step,value);
                });
            true
        }
    }
    impl Drop for Native<'_> {
        fn drop(&mut self) {
            self.manager.remove_script(&self.script);
            let web = self.view.webview();
            for handler in self.handlers.drain(..) {
                web.disconnect(handler)
            }
        }
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::cell::RefCell;
    use webview2_com::{
        take_pwstr, CallDevToolsProtocolMethodCompletedHandler,
        DevToolsProtocolEventReceivedEventHandler,
        Microsoft::Web::WebView2::Win32::ICoreWebView2DevToolsProtocolEventReceiver,
        NavigationStartingEventHandler, ProcessFailedEventHandler, SourceChangedEventHandler,
    };
    use windows::core::{HSTRING, PWSTR};
    use wry::WebViewExtWindows;
    pub(super) struct Native<'a> {
        view: &'a WebView,
        tx: SyncSender<Event>,
        epoch: Rc<Cell<u64>>,
        receivers: Vec<(ICoreWebView2DevToolsProtocolEventReceiver, i64)>,
        tokens: [i64; 3],
        active: Rc<RefCell<Option<(i64, String)>>>,
    }
    impl<'a> Native<'a> {
        pub fn new(view: &'a WebView, _: &[&str], tx: SyncSender<Event>) -> Self {
            let core = view.webview();
            let mut receivers = Vec::new();
            let epoch = Rc::new(Cell::new(0));
            let owned = Rc::new(RefCell::new(Vec::<(i64, String)>::new()));
            let active = Rc::new(RefCell::new(None::<(i64, String)>));
            for name in [
                "Runtime.executionContextCreated",
                "Runtime.executionContextDestroyed",
                "Runtime.executionContextsCleared",
            ] {
                let receiver = unsafe {
                    core.GetDevToolsProtocolEventReceiver(&HSTRING::from(name))
                        .unwrap()
                };
                let tx = tx.clone();
                let e = epoch.clone();
                let owned = owned.clone();
                let active = active.clone();
                let handler =
                    DevToolsProtocolEventReceivedEventHandler::create(Box::new(move |_, args| {
                        if name == "Runtime.executionContextsCleared" {
                            owned.borrow_mut().clear();
                            active.borrow_mut().take();
                            advance(&e);
                            return Ok(());
                        }
                        let Some(args) = args else { return Ok(()) };
                        let mut data = PWSTR::null();
                        unsafe { args.ParameterObjectAsJson(&mut data)? }
                        let Ok(data) = serde_json::from_str::<Value>(&take_pwstr(data)) else {
                            return Ok(());
                        };
                        if name == "Runtime.executionContextCreated" {
                            let c = &data["context"];
                            if c["auxData"]["isDefault"] != false {
                                return Ok(());
                            }
                            let (Some(local), Some(unique), Some(name), Some(frame)) = (
                                c["id"].as_i64(),
                                c["uniqueId"].as_str(),
                                c["name"].as_str(),
                                c["auxData"]["frameId"].as_str(),
                            ) else {
                                return Ok(());
                            };
                            if !name.starts_with("low-owner-fixture-") || unique.is_empty() {
                                return Ok(());
                            }
                            let mut owned = owned.borrow_mut();
                            if owned.len() >= 64 {
                                owned.clear();
                                advance(&e);
                                return Ok(());
                            }
                            if !owned
                                .iter()
                                .any(|(id, value)| *id == local && value == unique)
                            {
                                owned.push((local, unique.to_owned()));
                            }
                            let _ = tx.try_send(Event::Created(Created {
                                local,
                                unique: unique.to_owned(),
                                name: name.to_owned(),
                                frame: frame.to_owned(),
                            }));
                        } else {
                            let local = data["executionContextId"].as_i64();
                            let unique =
                                data["executionContextUniqueId"].as_str().map(str::to_owned);
                            let mut owned = owned.borrow_mut();
                            let before = owned.len();
                            owned.retain(|(id, value)| {
                                if let Some(unique) = unique.as_deref() {
                                    value != unique
                                } else {
                                    Some(*id) != local
                                }
                            });
                            if owned.len() != before {
                                // Only revoke the active lease for its actual
                                // context. Destroying a previously cancelled
                                // owner world must not invalidate a newer one.
                                let matched =
                                    active.borrow().as_ref().is_some_and(|(id, value)| {
                                        if let Some(unique) = unique.as_deref() {
                                            value == unique
                                        } else {
                                            Some(*id) == local
                                        }
                                    });
                                if matched {
                                    active.borrow_mut().take();
                                    advance(&e);
                                }
                                let _ = tx.try_send(Event::Destroyed { local, unique });
                            }
                        }
                        Ok(())
                    }));
                let mut token = 0;
                unsafe {
                    receiver
                        .add_DevToolsProtocolEventReceived(&handler, &mut token)
                        .unwrap()
                };
                receivers.push((receiver, token));
            }
            let e = epoch.clone();
            let nav = NavigationStartingEventHandler::create(Box::new(move |_, _| {
                advance(&e);
                Ok(())
            }));
            let e = epoch.clone();
            let source = SourceChangedEventHandler::create(Box::new(move |_, _| {
                advance(&e);
                Ok(())
            }));
            let e = epoch.clone();
            let failure = ProcessFailedEventHandler::create(Box::new(move |_, _| {
                advance(&e);
                Ok(())
            }));
            let (mut a, mut b, mut c) = (0, 0, 0);
            unsafe {
                core.add_NavigationStarting(&nav, &mut a).unwrap();
                core.add_SourceChanged(&source, &mut b).unwrap();
                core.add_ProcessFailed(&failure, &mut c).unwrap();
            }
            Self {
                view,
                tx,
                epoch,
                receivers,
                tokens: [a, b, c],
                active,
            }
        }
        pub fn epoch(&self) -> u64 {
            self.epoch.get()
        }
        pub fn epoch_cell(&self) -> Rc<Cell<u64>> {
            self.epoch.clone()
        }
        pub fn invalidate(&self) {
            self.active.borrow_mut().take();
            advance(&self.epoch);
        }

        pub fn name(&self) -> Option<String> {
            Some(format!("low-owner-fixture-{}", nonce()?))
        }
        pub fn initial_step(&self) -> Step {
            Step::Runtime
        }
        pub fn schedule(&self, p: &mut Pending) -> bool {
            // The fixed protocol allowlist is chosen by owner phase, never
            // supplied by an ordinary page or by a generic IPC command.
            let (method, params) = match p.step {
                Step::Runtime => ("Runtime.enable", json!({})),
                Step::Page => ("Page.enable", json!({})),
                Step::Frame | Step::VerifyFrame => ("Page.getFrameTree", json!({})),
                Step::Create => (
                    "Page.createIsolatedWorld",
                    json!({"frameId":p.frame,"worldName":p.name,"grantUniveralAccess":false}),
                ),
                Step::Init => {
                    let Some(c) = p.created.as_ref() else {
                        return false;
                    };
                    self.active.replace(Some((c.local, c.unique.clone())));
                    let origin = serde_json::to_string(p.live.origin()).unwrap();
                    let href = serde_json::to_string(p.live.href()).unwrap();
                    // Fixed, credential-free bootstrap only in correlated
                    // system-unique context, with independent document guard.
                    let expression=format!("(()=>{{if(window!==window.top||!isSecureContext||location.origin!=={origin}||location.href!=={href})return false;{BOOTSTRAP} return typeof globalThis.lowMarkerProbe==='function'&&typeof globalThis.lowSyntheticCredentialConfirm==='function';}})()");
                    (
                        "Runtime.evaluate",
                        json!({"expression":expression,"uniqueContextId":c.unique,"silent":true,"returnByValue":true}),
                    )
                }
                _ => return false,
            };
            let tx = self.tx.clone();
            let request = p.request.clone();
            let step = p.step;
            let handler = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(
                move |status, data| {
                    let result = status
                        .map_err(|_| ())
                        .and_then(|_| serde_json::from_str(&data).map_err(|_| ()));
                    reply(&tx, request, step, result);
                    Ok(())
                },
            ));
            unsafe {
                self.view.webview().CallDevToolsProtocolMethod(
                    &HSTRING::from(method),
                    &HSTRING::from(params.to_string()),
                    &handler,
                )
            }
            .is_ok()
        }
    }
    impl Drop for Native<'_> {
        fn drop(&mut self) {
            for (r, t) in self.receivers.drain(..) {
                let _ = unsafe { r.remove_DevToolsProtocolEventReceived(t) };
            }
            let core = self.view.webview();
            unsafe {
                let _ = core.remove_NavigationStarting(self.tokens[0]);
                let _ = core.remove_SourceChanged(self.tokens[1]);
                let _ = core.remove_ProcessFailed(self.tokens[2]);
            }
        }
    }
}
