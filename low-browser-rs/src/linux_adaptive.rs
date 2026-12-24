//! Linux cannot suspend an individual WebKitGTK view reliably: web processes
//! may be shared. Only reload explicitly permitted documents instead. Never
//! stop/kill OS processes or turn off arbitrary website scripts.
use super::*;
use crate::{
    energy::{Budget, Mode},
    linux_meter::Reading,
};
use javascriptcore::prelude::*;
use std::time::{Duration, Instant};
use webkit2gtk::{prelude::*, MediaCaptureState};
use wry::WebViewExtUnix;

#[derive(Default)]
pub(super) struct Governor {
    pressure: u8,
    pending: Option<Request>,
    token: u64,
    last_discard: Option<Instant>,
}
struct Request {
    instance: u64,
    document: u64,
    id: u64,
    url: String,
    token: u64,
    started: Instant,
}
pub(super) struct Background {
    since: Instant,
    pub(super) permitted_document: Option<u64>,
    retry: Instant,
}
impl Default for Background {
    fn default() -> Self {
        let now = Instant::now();
        Self {
            since: now,
            permitted_document: None,
            retry: now,
        }
    }
}
// A conservative DOM-shape proof in an isolated WebKit world; no input
// values, script contents, URLs or document data leave this world. Dynamic
// documents are excluded rather than presumed safe. Even this cannot prove
// absence of deleted scripts, closed shadow roots or unseen transient state;
// explicit per-document user consent and native signals remain mandatory.
const PROBE: &str = r#"(() => {
  try {
    if(document.readyState!=='complete'||!document.hidden||document.designMode!=='off') return false;
    if(document.querySelector('script,iframe,frame,object,embed,canvas,audio,video,form,input,textarea,select,[contenteditable],meta[http-equiv="refresh" i]')) return false;
    if(navigator.serviceWorker?.controller) return false;
    if(typeof performance?.getEntriesByType!=='function') return false;
    const dynamicKinds=new Set(['script','fetch','xmlhttprequest','worker','beacon','iframe','video','audio']);
    if(performance.getEntriesByType('resource').some(r=>dynamicKinds.has(r.initiatorType))) return false;
    const nodes=document.querySelectorAll('*');
    if(nodes.length>10000) return false;
    for(const el of nodes){
      if(el.shadowRoot||el.localName.includes('-')) return false;
      if(el.getAttributeNames().some(name=>name.toLowerCase().startsWith('on'))) return false;
    }
    return true;
  } catch(_) { return false; }
})()"#;

pub(super) fn check_document(view: &wry::WebView, callback: impl FnOnce(bool) + 'static) {
    #[allow(deprecated)]
    view.webview().run_javascript_in_world(
        PROBE,
        "low-energy-isolated",
        None::<&gtk::gio::Cancellable>,
        move |result| {
            let safe = result
                .ok()
                .and_then(|r| r.js_value())
                .and_then(|value| value.to_json(0))
                .is_some_and(|v| v.as_str() == "true");
            callback(safe);
        },
    );
}
pub(super) fn native_safe(view: &wry::WebView) -> bool {
    let native = view.webview();
    native.is_web_process_responsive()
        && !native.is_loading()
        && !native.is_playing_audio()
        && native.camera_capture_state() == MediaCaptureState::None
        && native.microphone_capture_state() == MediaCaptureState::None
        && native.display_capture_state() == MediaCaptureState::None
        && !native.is_editable()
}
impl TabView {
    pub(super) fn linux_reset(&mut self) {
        self.linux_background = Background::default();
    }
    pub(super) fn linux_permittable(&self) -> bool {
        self.view.is_some()
            && self.document == self.reloadable_document
            && !self.loading
            && self.downloads == 0
            && !self.pinned
            && crate::energy::restorable(&self.url)
            && self
                .view
                .as_ref()
                .is_some_and(|v| v.url().ok().as_ref() == Some(&self.url) && native_safe(v))
    }
    pub(super) fn linux_candidate(&self, active: u64) -> bool {
        self.blocker(active).is_none()
            && self.linux_background.permitted_document == Some(self.document)
            && self.linux_permittable()
    }
}
impl Engine {
    fn linux_budget(&self) -> Budget {
        let b = lock_store(&self.ctx.store).settings().power;
        if b.valid() {
            b
        } else {
            Budget::default()
        }
    }
    pub(super) fn linux_mark_background(&mut self) {
        if let Some(i) = self.active_index() {
            self.tabs[i].linux_background.since = Instant::now();
        }
    }
    pub(super) fn linux_restart_meter(&mut self) {
        self.linux_governor.pending = None;
        self.linux_governor.pressure = 0;
        self.linux_epoch = self.linux_epoch.wrapping_add(1);
        self.linux_meter = None;
        if self.panel || self.linux_budget().mode != Mode::Normal {
            self.linux_meter = Some(crate::linux_meter::start(
                self.ctx.proxy.clone(),
                self.linux_epoch,
            ));
        }
    }
    pub(super) fn linux_permission(&mut self, id: u64, msg: &Value) {
        let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) else {
            return;
        };
        if msg["document"].as_u64() != Some(tab.document) {
            return;
        }
        if tab.linux_background.permitted_document.is_some() {
            tab.linux_background.permitted_document = None;
        } else if msg["confirmed"] == true && tab.linux_permittable() {
            tab.linux_background.permitted_document = Some(tab.document);
            tab.linux_background.since = Instant::now();
        }
        self.linux_governor.pending = None;
    }
    fn linux_pressure(&mut self, b: Budget, reading: Option<Reading>) -> Option<Duration> {
        let high =
            reading.is_some_and(|r| !r.partial && r.mib.is_finite() && r.mib > f64::from(b.ram));
        if !high || !b.discard || b.mode == Mode::Normal {
            self.linux_governor.pressure = 0;
            return None;
        }
        self.linux_governor.pressure = self.linux_governor.pressure.saturating_add(1);
        let (samples, age) = match b.mode {
            Mode::Adaptive => (3, 8),
            Mode::Potato => (2, 3),
            _ => return None,
        };
        (self.linux_governor.pressure >= samples).then_some(Duration::from_secs(age))
    }
    pub(super) fn linux_on_sample(&mut self, reading: Option<Reading>) {
        if self.panel {
            if let Some(chrome) = &self.chrome {
                let _ = chrome.evaluate_script(&format!("window.lowMeter?.({})", json!(reading)));
            }
            return;
        }
        // Never unload while privileged overlays are open.
        if self.vault.is_some()
            || self.password_import.is_some()
            || self.bookmark_import.is_some()
            || self.css_extension_pending.is_some()
        {
            self.linux_governor.pending = None;
            self.linux_governor.pressure = 0;
            return;
        }
        let decision = self.linux_pressure(self.linux_budget(), reading);
        if let Some(req) = &self.linux_governor.pending {
            if req.started.elapsed() >= Duration::from_secs(3) || decision.is_none() {
                self.linux_governor.pending = None;
            }
            return;
        }
        let Some(age) = decision else { return };
        let now = Instant::now();
        if self
            .linux_governor
            .last_discard
            .is_some_and(|t| now.duration_since(t) < Duration::from_secs(12))
        {
            return;
        }
        let Some(tab) = self
            .tabs
            .iter_mut()
            .filter(|t| {
                t.linux_candidate(self.active)
                    && now.duration_since(t.linux_background.since) >= age
                    && t.linux_background.retry <= now
            })
            .min_by_key(|t| t.linux_background.since)
        else {
            return;
        };
        let view = tab.view.as_ref().unwrap();
        tab.linux_background.retry = now + Duration::from_secs(30);
        self.linux_governor.token = self.linux_governor.token.wrapping_add(1);
        let req = Request {
            instance: tab.instance,
            id: tab.id,
            document: tab.document,
            url: tab.url.clone(),
            token: self.linux_governor.token,
            started: now,
        };
        let (instance, token) = (req.instance, req.token);
        self.linux_governor.pending = Some(req);
        let proxy = self.ctx.proxy.clone();
        check_document(view, move |safe| {
            proxy(AppEvent::LinuxChecked(instance, token, safe))
        });
    }
    pub(super) fn linux_checked(&mut self, instance: u64, token: u64, safe: bool) {
        if self
            .linux_governor
            .pending
            .as_ref()
            .is_none_or(|r| r.token != token || r.instance != instance)
        {
            return;
        }
        let req = self.linux_governor.pending.take().unwrap();
        let b = self.linux_budget();
        if self.panel
            || self.vault.is_some()
            || self.password_import.is_some()
            || self.bookmark_import.is_some()
            || self.css_extension_pending.is_some()
            || !b.discard
            || b.mode == Mode::Normal
            || req.started.elapsed() >= Duration::from_secs(3)
        {
            return;
        }
        let Some(tab) = self.tabs.iter_mut().find(|t| t.id == req.id) else {
            return;
        };
        if !tab.owns(instance)
            || tab.document != req.document
            || tab.url != req.url
            || !tab.linux_candidate(self.active)
        {
            return;
        }
        if !safe {
            // No automatic retry of a document whose static proof failed.
            // A user may separately consent again, but unknown remains blocked.
            tab.linux_background.permitted_document = None;
            self.set_status(
                "Автовыгрузка отменена: сложная страница или состояние неизвестно.".into(),
            );
            self.sync_chrome();
            return;
        }
        drop(tab.view.take());
        tab.linux_reset();
        self.linux_governor.last_discard = Some(Instant::now());
        self.linux_governor.pressure = 0;
        self.set_status(
            "LOW: выгружена разрешённая фоновая вкладка. Откройте её для перезагрузки.".into(),
        );
        self.sync_chrome();
    }
}
