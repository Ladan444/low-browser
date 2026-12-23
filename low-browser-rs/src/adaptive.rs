//! Windows policy. Only the UI thread touches a WebView.
use super::*;
use crate::{
    energy::{playing, Budget, Mode},
    meter::Reading,
};
use std::time::{Duration, Instant};
use webview2_com::{Microsoft::Web::WebView2::Win32::ICoreWebView2_3, TrySuspendCompletedHandler};
use windows::core::Interface;
use wry::WebViewExtWindows;

#[derive(Default)]
pub(super) struct Governor {
    pressure: u32,
    token: u64,
    pending: Option<Request>,
}
struct Request {
    instance: u64,
    document: u64,
    token: u64,
    started: Instant,
    discard: bool,
    suspending: bool,
}
pub(super) struct Background {
    since: Instant,
    retry: Instant,
    pub(super) paused: bool,
    pending: bool,
}
impl Default for Background {
    fn default() -> Self {
        let now = Instant::now();
        Self {
            since: now,
            retry: now,
            paused: false,
            pending: false,
        }
    }
}
fn api(view: &wry::WebView) -> Option<ICoreWebView2_3> {
    view.webview().cast().ok()
}
impl TabView {
    pub(super) fn wake(&mut self) {
        if self.background.paused || self.background.pending {
            if let Some(api) = self.view.as_ref().and_then(api) {
                // SAFETY: this live controller is used on its owning thread.
                let _ = unsafe { api.Resume() };
            }
        }
        self.background = Background::default();
    }
    fn matches_request(&self, req: &Request, active: u64) -> bool {
        self.owns(req.instance)
            && self.document == req.document
            && self.background.pending
            && self.blocker(active).is_none()
            && self.view.as_ref().is_some_and(|v| {
                v.url().ok().as_ref() == Some(&self.url) && playing(v) == Some(false)
            })
    }
}
impl Governor {
    fn decide(&mut self, b: Budget, r: Option<Reading>) -> Option<(Duration, bool)> {
        let Some(r) = r.filter(|r| !r.partial) else {
            self.pressure = 0;
            return None;
        };
        self.pressure = if b.over(r) {
            self.pressure.saturating_add(1)
        } else {
            0
        };
        match b.mode {
            Mode::Normal => None,
            Mode::Adaptive if self.pressure >= 2 => Some((Duration::from_secs(8), b.discard)),
            Mode::Adaptive => None,
            Mode::Potato => Some((Duration::from_secs(3), b.discard && self.pressure > 0)),
        }
    }
}
impl Engine {
    pub(super) fn mark_background(&mut self) {
        if let Some(index) = self.active_index() {
            self.tabs[index].background.since = Instant::now();
        }
    }
    fn budget(&self) -> Budget {
        let b = lock_store(&self.ctx.store).settings().power;
        if b.valid() {
            b
        } else {
            Budget::default()
        }
    }
    fn cancel_check(&mut self) {
        if let Some(req) = self.governor.pending.take() {
            if let Some(t) = self.tabs.iter_mut().find(|t| t.owns(req.instance)) {
                t.wake();
            }
        }
    }
    pub(super) fn restart_meter(&mut self) {
        self.cancel_check();
        self.epoch += 1;
        self.governor.pressure = 0;
        self.meter = None;
        if self.panel || self.budget().mode != Mode::Normal {
            self.meter = Some(crate::meter::start(self.ctx.proxy.clone(), self.epoch));
        }
    }
    pub(super) fn on_sample(&mut self, reading: Option<Reading>) {
        let budget = self.budget();
        if self.panel {
            if let Some(chrome) = &self.chrome {
                let _ = chrome.evaluate_script(&format!("window.lowMeter?.({})", json!(reading)));
            }
            return;
        }
        let decision = self.governor.decide(budget, reading);
        if let Some(req) = &self.governor.pending {
            if req.started.elapsed() > Duration::from_secs(3)
                || decision.is_none()
                || (req.discard && !reading.is_some_and(|r| budget.over(r)))
            {
                self.cancel_check();
            }
            return;
        }
        let Some((idle, discard)) = decision else {
            return;
        };
        let now = Instant::now();
        let Some(t) = self
            .tabs
            .iter_mut()
            .filter(|t| {
                t.blocker(self.active).is_none()
                    && now.duration_since(t.background.since) >= idle
                    && t.background.retry <= now
                    && (!t.background.paused || (discard && t.document == t.reloadable_document))
                    && !t.background.pending
            })
            .min_by_key(|t| t.background.since)
        else {
            return;
        };
        let Some(view) = &t.view else { return };
        t.background.retry = now + Duration::from_secs(30);
        if playing(view) != Some(false) {
            return;
        }
        if t.background.paused {
            t.wake();
            return;
        }
        let instance = t.instance;
        self.governor.token += 1;
        let token = self.governor.token;
        let proxy = self.ctx.proxy.clone();
        if view
            .evaluate_script_with_callback("window.__lowBackgroundSafe?.() === true", move |s| {
                proxy(AppEvent::Checked(instance, token, s))
            })
            .is_ok()
        {
            t.background.pending = true;
            self.governor.pending = Some(Request {
                instance,
                token,
                started: now,
                document: t.document,
                discard: discard && t.document == t.reloadable_document,
                suspending: false,
            });
        }
    }
    pub(super) fn on_checked(&mut self, instance: u64, token: u64, result: &str) {
        let Some(req) = self
            .governor
            .pending
            .as_mut()
            .filter(|r| r.token == token && r.instance == instance)
        else {
            return;
        };
        let Some(t) = self.tabs.iter_mut().find(|t| t.owns(instance)) else {
            self.governor.pending = None;
            return;
        };
        if result != "true"
            || !t.matches_request(req, self.active)
            || req.started.elapsed() > Duration::from_secs(2)
        {
            t.background.pending = false;
            self.governor.pending = None;
            return;
        }
        if req.discard {
            drop(t.view.take());
            t.background = Background::default();
            self.governor.pending = None;
            self.sync_chrome();
            return;
        }
        let proxy = self.ctx.proxy.clone();
        let handler = TrySuspendCompletedHandler::create(Box::new(move |hr, success| {
            proxy(AppEvent::Suspended(instance, token, hr.is_ok() && success));
            Ok(())
        }));
        req.suspending = true;
        // SAFETY: WebView2 retains the COM callback. It only posts a token to the UI loop.
        if !t
            .view
            .as_ref()
            .and_then(api)
            .is_some_and(|v| unsafe { v.TrySuspend(&handler) }.is_ok())
        {
            t.background.pending = false;
            self.governor.pending = None;
        }
    }
    pub(super) fn on_suspended(&mut self, instance: u64, token: u64, ok: bool) {
        let Some(t) = self.tabs.iter_mut().find(|t| t.owns(instance)) else {
            return;
        };
        if !self
            .governor
            .pending
            .as_ref()
            .is_some_and(|r| r.instance == instance && r.token == token && r.suspending)
        {
            if ok && !t.background.paused {
                t.background.pending = true;
                t.wake();
            }
            return;
        }
        let req = self.governor.pending.take().unwrap();
        if ok && t.matches_request(&req, self.active) {
            t.background.paused = true;
            t.background.pending = false;
            self.sync_chrome();
        } else {
            t.wake();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const BASE: Reading = Reading {
        cpu: Some(25.),
        mib: 1024.,
        count: 4,
        partial: false,
    };
    #[test]
    fn normal_ignores_pressure_even_when_discard_previously_enabled() {
        let b = Budget {
            cpu: 1,
            ram: 256,
            discard: true,
            ..Default::default()
        };
        let mut g = Governor::default();
        for _ in 0..4 {
            assert!(g.decide(b, Some(BASE)).is_none());
        }
    }
    #[test]
    fn adaptive_requires_two_samples_and_consent() {
        let mut g = Governor::default();
        let b = Budget {
            mode: Mode::Adaptive,
            ..Default::default()
        };
        for high in [
            Reading {
                cpu: Some(26.),
                ..BASE
            },
            Reading { mib: 1025., ..BASE },
        ] {
            for gap in [
                None,
                Some(BASE),
                Some(Reading {
                    partial: true,
                    ..high
                }),
            ] {
                assert!(g.decide(b, Some(high)).is_none());
                assert!(g.decide(b, gap).is_none());
            }
            assert!(g.decide(b, Some(high)).is_none());
            assert_eq!(
                g.decide(b, Some(high)),
                Some((Duration::from_secs(8), false))
            );
            assert_eq!(
                g.decide(Budget { discard: true, ..b }, Some(high)),
                Some((Duration::from_secs(8), true))
            );
            assert!(g.decide(b, None).is_none());
        }
    }
    #[test]
    fn potato_only_discards_over_target() {
        let mut g = Governor::default();
        let b = Budget {
            mode: Mode::Potato,
            discard: true,
            ..Default::default()
        };
        assert_eq!(
            g.decide(b, Some(BASE)),
            Some((Duration::from_secs(3), false))
        );
        assert_eq!(
            g.decide(
                b,
                Some(Reading {
                    cpu: Some(30.),
                    ..BASE
                })
            ),
            Some((Duration::from_secs(3), true))
        );
        assert_eq!(
            g.decide(
                b,
                Some(Reading {
                    partial: true,
                    ..BASE
                })
            ),
            None
        );
    }
    #[test]
    fn reject_out_of_range_budgets() {
        for (cpu, ram) in [(0, 256), (101, 1024), (5, 255), (65, 65537)] {
            assert!(!Budget {
                cpu,
                ram,
                ..Default::default()
            }
            .valid());
        }
    }
}
