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
    pressure: Pressure,
    token: u64,
    pending: Option<Request>,
}
struct Request {
    instance: u64,
    document: u64,
    token: u64,
    started: Instant,
    discard: Option<Cause>,
    suspending: bool,
}
pub(super) struct Background {
    since: Instant,
    retry: Instant,
    pub(super) paused: bool,
    paused_at: u64,
    pending: bool,
}
impl Default for Background {
    fn default() -> Self {
        let now = Instant::now();
        Self {
            since: now,
            retry: now,
            paused: false,
            paused_at: 0,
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
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Cause {
    Memory,
    Cpu,
}

#[derive(Default)]
struct Pressure {
    tick: u64,
    memory: u32,
    cpu: u32,
    // Wait for three complete readings after a CPU-only discard. If it
    // didn't help, stop sacrificing tabs for a busy foreground page.
    trial: Option<Trial>,
    last_cpu: f64,
}

struct Trial {
    before: f64,
    total: f64,
    samples: u8,
}

impl Pressure {
    fn observe(&mut self, b: Budget, reading: Option<Reading>) -> bool {
        self.tick += 1;
        let Some(r) = reading.filter(|r| !r.partial) else {
            self.memory = 0;
            self.cpu = 0;
            return false;
        };
        self.memory = if r.mib > f64::from(b.ram) {
            self.memory.saturating_add(1)
        } else {
            0
        };
        let Some(cpu) = r.cpu.filter(|v| v.is_finite()) else {
            self.cpu = 0;
            return true;
        };
        self.last_cpu = cpu;
        if cpu <= f64::from(b.cpu) {
            self.cpu = 0;
            self.trial = None;
        } else {
            self.cpu = self.cpu.saturating_add(1);
            if let Some(t) = self.trial.as_mut().filter(|t| t.samples < 3) {
                t.total += cpu;
                t.samples += 1;
                // Demand at least half a percentage point of improvement.
                if t.samples == 3 && t.total / 3.0 + 0.5 < t.before {
                    self.trial = None;
                }
            }
        }
        true
    }

    fn discarded_cpu(&mut self) {
        self.trial = Some(Trial {
            before: self.last_cpu,
            total: 0.,
            samples: 0,
        });
    }
}

impl Governor {
    fn decide(&mut self, b: Budget, r: Option<Reading>) -> Option<(Duration, Option<Cause>)> {
        let p = &mut self.pressure;
        if !p.observe(b, r) {
            return None;
        }
        let (idle, reason) = match b.mode {
            Mode::Normal => return None,
            Mode::Adaptive if p.memory >= 2 => (8, Some(Cause::Memory)),
            Mode::Adaptive if p.cpu >= 2 => (8, None),
            Mode::Adaptive => return None,
            Mode::Potato if p.memory > 0 => (3, Some(Cause::Memory)),
            Mode::Potato if p.cpu >= 3 && p.trial.is_none() => (3, Some(Cause::Cpu)),
            Mode::Potato => (3, None),
        };
        Some((Duration::from_secs(idle), reason.filter(|_| b.discard)))
    }
}

impl Background {
    fn eligible(&self, cause: Option<Cause>, tick: u64, reloadable: bool) -> bool {
        if !self.paused {
            return true;
        }
        reloadable
            && match cause {
                Some(Cause::Cpu) => tick.saturating_sub(self.paused_at) >= 3,
                Some(Cause::Memory) => true,
                None => false,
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
        self.governor.pressure = Pressure {
            tick: self.governor.pressure.tick,
            ..Pressure::default()
        };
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
                || (req.discard.is_some() && decision.and_then(|(_, cause)| cause) != req.discard)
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
                    && t.background.eligible(
                        discard,
                        self.governor.pressure.tick,
                        t.document == t.reloadable_document,
                    )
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
        // CPU escalation is permitted only for an already suspended page.
        let discard = discard.filter(|cause| {
            t.document == t.reloadable_document && (*cause == Cause::Memory || t.background.paused)
        });
        let resumed = t.background.paused;
        if resumed {
            let Some(controller) = api(view) else { return };
            // SAFETY: this WebView belongs to this UI thread. Recheck the
            // document immediately, preserving its original background age.
            if unsafe { controller.Resume() }.is_err() {
                return;
            }
            t.background.paused = false;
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
                discard,
                suspending: false,
            });
        }
        if resumed {
            self.sync_chrome();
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
        if let Some(cause) = req.discard {
            if cause == Cause::Cpu {
                self.governor.pressure.discarded_cpu();
            }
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
            if ok && !t.background.paused && !t.background.pending {
                t.background.pending = true;
                t.wake();
            }
            return;
        }
        let req = self.governor.pending.take().unwrap();
        if ok && t.matches_request(&req, self.active) {
            t.background.paused = true;
            t.background.paused_at = self.governor.pressure.tick;
            t.background.retry = Instant::now();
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
                Some((Duration::from_secs(8), None))
            );
            assert_eq!(
                g.decide(Budget { discard: true, ..b }, Some(high)),
                Some((
                    Duration::from_secs(8),
                    (high.mib > 1024.).then_some(Cause::Memory)
                ))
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
            Some((Duration::from_secs(3), None))
        );
        assert_eq!(
            g.decide(
                b,
                Some(Reading {
                    cpu: Some(30.),
                    ..BASE
                })
            ),
            Some((Duration::from_secs(3), None))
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
    fn adaptive_never_combines_unrelated_samples() {
        let b = Budget {
            mode: Mode::Adaptive,
            discard: true,
            ..Default::default()
        };
        let mut g = Governor::default();
        let cpu = Reading {
            cpu: Some(30.),
            ..BASE
        };
        let ram = Reading { mib: 1100., ..BASE };
        let both = Reading { mib: 1100., ..cpu };
        for r in [cpu, ram, cpu] {
            assert_eq!(g.decide(b, Some(r)), None);
        }
        assert_eq!(g.decide(b, Some(both)).unwrap().1, None);
        assert_eq!(g.decide(b, Some(both)).unwrap().1, Some(Cause::Memory));
        assert_eq!(g.decide(b, Some(cpu)).unwrap().1, None);
    }

    #[test]
    fn potato_requires_pause_consent_and_three_valid_samples() {
        let b = Budget {
            mode: Mode::Potato,
            discard: true,
            ..Default::default()
        };
        let mut g = Governor::default();
        let high = Reading {
            cpu: Some(32.),
            ..BASE
        };
        let paused = Background {
            paused: true,
            paused_at: 4,
            ..Default::default()
        };
        for r in [high, high, Reading { cpu: None, ..BASE }, high, high] {
            assert_eq!(g.decide(b, Some(r)).unwrap().1, None);
        }
        let cause = g.decide(b, Some(high)).unwrap().1;
        assert_eq!(cause, Some(Cause::Cpu));
        assert!(!paused.eligible(cause, g.pressure.tick, true));
        assert!(paused.eligible(cause, 7, true));
        assert!(!paused.eligible(cause, 7, false));
        assert_eq!(
            g.decide(
                Budget {
                    discard: false,
                    ..b
                },
                Some(high)
            )
            .unwrap()
            .1,
            None
        );
        assert_eq!(
            g.decide(b, Some(Reading { mib: 1300., ..high })).unwrap().1,
            Some(Cause::Memory)
        );
    }

    #[test]
    fn ineffective_cpu_discard_stops_until_recovery() {
        let b = Budget {
            mode: Mode::Potato,
            discard: true,
            ..Default::default()
        };
        let mut g = Governor::default();
        let high = Reading {
            cpu: Some(32.),
            ..BASE
        };
        for _ in 0..3 {
            g.decide(b, Some(high));
        }
        g.pressure.discarded_cpu();
        for _ in 0..8 {
            assert_eq!(g.decide(b, Some(high)).unwrap().1, None);
        }
        g.decide(b, Some(BASE));
        for _ in 0..3 {
            g.decide(b, Some(high));
        }
        assert_eq!(g.decide(b, Some(high)).unwrap().1, Some(Cause::Cpu));
        g.pressure.discarded_cpu();
        for _ in 0..3 {
            g.decide(
                b,
                Some(Reading {
                    cpu: Some(29.),
                    ..BASE
                }),
            );
        }
        assert!(g.pressure.trial.is_none());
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
