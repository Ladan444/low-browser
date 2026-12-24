//! Native acceptance of the asynchronous research adapter using actual
//! OS-vault synthetic records. All waiting and world bootstrap is fixture
//! code, never part of the adapter/UI. No production Chrome/IPC is enabled.
use super::*;
use crate::{
    autofill_adapter::{
        self as adapter, Callback, Controller, Effect, LiveBinding, ProfileBinding, Worker,
        WorldBinding,
    },
    autofill_context::{Outcome as ContextOutcome, Owner as ContextOwner},
    profiles::{ProfileSession, Selection},
    vault::Vault,
    vault_native,
};

const USER_A: &str = "low-async-synthetic-a@example.invalid";
const PASS_A: &str = "LOW-ASYNC-SYNTHETIC-A-ONLY";
const USER_B: &str = "low-async-synthetic-b@example.invalid";
const PASS_B: &str = "LOW-ASYNC-SYNTHETIC-B-ONLY";

// Exact IDs only; cleanup in Drop if an assertion fails. Fixture records
// are created in locked disposable profiles, never active user profiles.
struct Records {
    vault: Vault,
    ids: Vec<(String, String)>,
}
impl Records {
    fn new(profile: &ProfileSession) -> Self {
        Self {
            vault: vault_native::open_test_profile(
                profile.path(),
                &profile.info().id,
                profile.info().temporary,
            )
            .expect("disposable real OS vault available"),
            ids: Vec::new(),
        }
    }
    fn add(&mut self, origin: &str, username: &str, password: &str) -> String {
        let id = self
            .vault
            .add(origin, username, password)
            .expect("add synthetic OS-store fixture record");
        self.ids.push((id.clone(), origin.to_owned()));
        id
    }
    fn remove(&mut self, id: &str, origin: &str) {
        self.vault
            .delete(id, origin)
            .expect("remove exact synthetic record");
        self.ids.retain(|(known, _)| known != id);
    }
    fn finish(mut self) {
        for (id, origin) in self.ids.drain(..) {
            self.vault
                .delete(&id, &origin)
                .expect("clean synthetic OS vault");
        }
        assert!(
            self.vault.list().unwrap().is_empty(),
            "fixture vault retained records"
        );
    }
}
impl Drop for Records {
    fn drop(&mut self) {
        for (id, origin) in self.ids.drain(..) {
            let _ = self.vault.delete(&id, &origin);
        }
    }
}

fn live(
    driver: &Native<'_>,
    profile: &ProfileBinding,
    tab: u64,
    active: bool,
) -> Option<LiveBinding> {
    let s = driver.stamp()?;
    // stamp() is created by actual native top-level successful navigation /
    // exact URL and TLS checks, not page script.
    LiveBinding::from_native(profile, tab, s.generation, &s.href, true, active)
}

struct Harness<'a, 'b> {
    driver: &'a Native<'b>,
    controller: Controller,
    owner: ContextOwner<'b>,
    worker: Worker,
    tx: mpsc::Sender<Callback>,
    rx: mpsc::Receiver<Callback>,
    native_dispatches: usize,
}
impl<'a, 'b> Harness<'a, 'b> {
    fn new(driver: &'a Native<'b>, profile: ProfileBinding, origins: &[&str]) -> Self {
        let (tx, rx) = mpsc::channel();
        let worker = Worker::start(profile, tx.clone());
        Self {
            driver,
            controller: Controller::default(),
            owner: ContextOwner::new(driver.view, origins),
            worker,
            tx,
            rx,
            native_dispatches: 0,
        }
    }
    fn wait_context(
        &mut self,
        mut outcome: ContextOutcome,
        profile: &ProfileBinding,
        tab: u64,
        pump: Pump<'_>,
    ) -> Option<WorldBinding> {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            match outcome {
                ContextOutcome::Ready(world) => return Some(world),
                ContextOutcome::Denied => return None,
                _ => {}
            }
            assert!(
                Instant::now() < deadline,
                "native nonblocking context owner timed out"
            );
            // Only the test fixture pumps UI; Owner itself never pumps, waits
            // or dispatches the next CDP step inside a native callback.
            pump();
            let current = live(self.driver, profile, tab, true);
            outcome = if let Some(event) = self.owner.try_event() {
                self.owner.handle(event, current.as_ref())
            } else {
                self.owner.tick(current.as_ref())
            };
        }
    }
    fn begin(
        &mut self,
        profile: &ProfileBinding,
        tab: u64,
        gesture: bool,
        pump: Pump<'_>,
    ) -> Effect {
        self.controller.cancel();
        let initial = self
            .owner
            .request(live(self.driver, profile, tab, true), gesture);
        let Some(world) = self.wait_context(initial, profile, tab, pump) else {
            return Effect::Done(false);
        };
        // New actual live native snapshot after the callback-driven owner has
        // correlated top-frame+loader+document and bound the unique world.
        self.controller
            .begin(live(self.driver, profile, tab, true), world, gesture)
    }
    fn advance(
        &mut self,
        effect: Effect,
        profile: &ProfileBinding,
        tab: u64,
        pump: Pump<'_>,
    ) -> Effect {
        match effect {
            Effect::Native(call) => {
                self.native_dispatches += 1;
                adapter::dispatch(
                    self.driver.view,
                    call,
                    live(self.driver, profile, tab, true).as_ref(),
                    self.tx.clone(),
                );
            }
            Effect::Worker(command) => {
                assert!(self.worker.send(command), "worker request accepted")
            }
            other => return other,
        }
        let event = wait(&self.rx, pump, "async research adapter callback");
        self.controller
            .callback(event, live(self.driver, profile, tab, true).as_ref())
    }
    fn reach_offer(
        &mut self,
        profile: &ProfileBinding,
        tab: u64,
        pump: Pump<'_>,
    ) -> (String, String) {
        let e = self.begin(profile, tab, true, pump);
        let e = self.advance(e, profile, tab, pump);
        let e = self.advance(e, profile, tab, pump);
        match e {
            Effect::Offer {
                token,
                origin,
                profile,
                suggestions,
            } => {
                assert_eq!(origin, self.driver.stamp().unwrap().origin);
                assert_eq!(profile, "research-a");
                assert!(
                    suggestions.len() == 1 && suggestions[0].username.as_str() == USER_A,
                    "real OS-store matching suggestions must exclude other profile and port"
                );
                (token, suggestions[0].id.clone())
            }
            _ => panic!("expected real matching OS-store account offer"),
        }
    }
    fn choose(
        &mut self,
        profile: &ProfileBinding,
        tab: u64,
        token: &str,
        id: &str,
        gesture: bool,
    ) -> Effect {
        self.controller.choose(
            live(self.driver, profile, tab, true).as_ref(),
            token,
            id,
            gesture,
        )
    }
    fn finish(self) {
        self.worker.join_fixture();
    }
}
fn denied(e: Effect) {
    assert!(matches!(e, Effect::Done(false)), "expected adapter denied");
}
fn blank_fixture(driver: &Native<'_>, pump: Pump<'_>) {
    blank(driver.view, pump);
}
fn verify_real_store_fill(driver: &Native<'_>, pump: Pump<'_>) {
    let world = driver.verification_world(pump);
    let read = driver
        .evaluate(
            &world,
            "Array.from(document.querySelectorAll('input[name=u],input[name=p]')).map(e=>e.value)",
            pump,
        )
        .expect("synthetic readback");
    assert!(
        read == json!([USER_A, PASS_A]),
        "actual OS-store synthetic fields must match"
    );
}

pub(super) fn exercise(driver: &Native<'_>, a: &str, b: &str, pump: Pump<'_>) {
    let root = tempfile::tempdir().unwrap();
    let pa = ProfileSession::open(root.path(), Selection::from_id("research-a").unwrap()).unwrap();
    let pb = ProfileSession::open(root.path(), Selection::from_id("research-b").unwrap()).unwrap();
    let temp = ProfileSession::open(root.path(), Selection::Temporary).unwrap();
    let ba = ProfileBinding::capture(&pa).unwrap();
    let bb = ProfileBinding::capture(&pb).unwrap();
    let bt = ProfileBinding::capture(&temp).unwrap();
    let mut records_a = Records::new(&pa);
    let mut records_b = Records::new(&pb);
    let actual_id = records_a.add(a, USER_A, PASS_A);
    records_a.add(b, USER_B, PASS_B); // same host, different real HTTPS port
    let other_id = records_b.add(a, USER_B, PASS_B); // other actual locked profile
    let mut h = Harness::new(driver, ba.clone(), &[a, b]);
    let href = format!("{a}/");
    let tab = 17;

    assert_eq!(driver.load(&href, pump), Load::Success);
    assert!(live(driver, &bt, tab, true).is_none());
    denied(h.begin(&ba, tab, false, pump));

    // Native owner cancellation without waiting inside the UI: stale
    // callbacks are ignored, and actual document navigation denies pending
    // context even if a callback from the previous request arrives later.
    assert!(matches!(
        h.owner.request(live(driver, &ba, tab, true), true),
        ContextOutcome::Pending
    ));
    h.owner.cancel();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        pump();
        if let Some(event) = h.owner.try_event() {
            assert!(matches!(
                h.owner.handle(event, live(driver, &ba, tab, true).as_ref()),
                ContextOutcome::Ignore
            ));
            break;
        }
        assert!(
            Instant::now() < deadline,
            "cancelled native context did not callback"
        );
    }
    assert!(matches!(
        h.owner.request(live(driver, &ba, tab, true), true),
        ContextOutcome::Pending
    ));
    assert_eq!(driver.load(&href, pump), Load::Success);
    assert!(matches!(
        h.owner.tick(live(driver, &ba, tab, true).as_ref()),
        ContextOutcome::Denied
    ));
    blank_fixture(driver, pump);

    blank_fixture(driver, pump);
    // A verified world is a revocable lease, not merely a string.
    // Invalidate it without changing native URL/generation; the controller
    // must not even dispatch a probe to the cancelled owner context.
    let initial = h.owner.request(live(driver, &ba, tab, true), true);
    let world = h
        .wait_context(initial, &ba, tab, pump)
        .expect("callback-driven native world");
    h.owner.cancel();
    denied(
        h.controller
            .begin(live(driver, &ba, tab, true), world, true),
    );
    blank_fixture(driver, pump);

    let (token, id) = h.reach_offer(&ba, tab, pump);
    assert!(id == actual_id, "selected record binding");
    blank_fixture(driver, pump);
    let credential = h.choose(&ba, tab, &token, &id, true);
    let fill = h.advance(credential, &ba, tab, pump);
    let result = h.advance(fill, &ba, tab, pump);
    assert!(
        matches!(result, Effect::Done(true)),
        "actual async credential transport failed"
    );
    verify_real_store_fill(driver, pump);
    denied(h.choose(&ba, tab, &token, &id, true));

    // Wrong Chrome token, record, profile, tab, explicit permission and stale
    // native document: all must deny before a credential callback.
    for case in 0..6 {
        assert_eq!(driver.load(&href, pump), Load::Success);
        let (token, id) = h.reach_offer(&ba, tab, pump);
        let effect = match case {
            0 => h.choose(&ba, tab, "wrong-token", &id, true),
            1 => h.choose(&ba, tab, &token, &other_id, true),
            2 => h.choose(&bb, tab, &token, &id, true),
            3 => h.choose(&ba, tab + 1, &token, &id, true),
            4 => h.choose(&ba, tab, &token, &id, false),
            5 => {
                assert_eq!(driver.load(&href, pump), Load::Success);
                h.choose(&ba, tab, &token, &id, true)
            }
            _ => unreachable!(),
        };
        denied(effect);
        blank_fixture(driver, pump);
    }

    assert_eq!(driver.load(&href, pump), Load::Success);
    let (token, id) = h.reach_offer(&ba, tab, pump);
    assert_eq!(driver.load(&format!("{b}/"), pump), Load::Success);
    denied(h.choose(&ba, tab, &token, &id, true));
    blank_fixture(driver, pump);

    // Probe for an ambiguous real form denies without starting Vault lookup.
    assert_eq!(driver.load(&format!("{a}/ambiguous"), pump), Load::Success);
    let probe = h.begin(&ba, tab, true, pump);
    denied(h.advance(probe, &ba, tab, pump));
    blank_fixture(driver, pump);

    // The worker is independently bound to actual profile A. Even a host
    // accidentally routing a profile-B command to worker A must fail closed.
    assert_eq!(driver.load(&href, pump), Load::Success);
    let probe = h.begin(&bb, tab, true, pump);
    let lookup = h.advance(probe, &bb, tab, pump);
    denied(h.advance(lookup, &bb, tab, pump));
    blank_fixture(driver, pump);

    // Cancel/replace document while a real private credential callback is
    // in flight. Drop the zeroized stale credential without dispatch.
    assert_eq!(driver.load(&href, pump), Load::Success);
    let (token, id) = h.reach_offer(&ba, tab, pump);
    let Effect::Worker(command) = h.choose(&ba, tab, &token, &id, true) else {
        panic!("expected private worker read")
    };
    assert!(h.worker.send(command));
    let event = wait(&h.rx, pump, "private OS credential callback");
    assert_eq!(driver.load(&href, pump), Load::Success);
    let dispatches = h.native_dispatches;
    denied(
        h.controller
            .callback(event, live(driver, &ba, tab, true).as_ref()),
    );
    assert_eq!(dispatches, h.native_dispatches);
    blank_fixture(driver, pump);

    // Explicit cancellation invalidates even a queued real backend request;
    // a completion on the private callback queue is ignored, never filled.
    assert_eq!(driver.load(&href, pump), Load::Success);
    let (token, id) = h.reach_offer(&ba, tab, pump);
    let Effect::Worker(command) = h.choose(&ba, tab, &token, &id, true) else {
        panic!("expected private worker read")
    };
    h.controller.cancel();
    assert!(h.worker.send(command));
    let event = wait(&h.rx, pump, "cancelled OS-store request");
    assert!(matches!(
        h.controller
            .callback(event, live(driver, &ba, tab, true).as_ref()),
        Effect::Ignore
    ));
    blank_fixture(driver, pump);

    // Actual elapsed deadline, without advancing controller internals.
    let (token, id) = h.reach_offer(&ba, tab, pump);
    let expires = Instant::now() + Duration::from_secs(16);
    while Instant::now() < expires {
        pump();
        std::thread::sleep(Duration::from_millis(5));
    }
    denied(h.choose(&ba, tab, &token, &id, true));
    blank_fixture(driver, pump);

    // Credential is already privately read, but the live stamp changes just
    // before native dispatch. The dispatch adapter itself must deny it.
    assert_eq!(driver.load(&href, pump), Load::Success);
    let (token, id) = h.reach_offer(&ba, tab, pump);
    let req = h.choose(&ba, tab, &token, &id, true);
    let queued = h.advance(req, &ba, tab, pump);
    assert!(matches!(queued, Effect::Native(_)));
    assert_eq!(driver.load(&format!("{b}/"), pump), Load::Success);
    denied(h.advance(queued, &ba, tab, pump));
    blank_fixture(driver, pump);

    // The owner can revoke a ready unique/named context while the
    // top-level document is still unchanged (e.g. explicit cancel).
    // Even an already queued private credential effect is then rejected.
    assert_eq!(driver.load(&href, pump), Load::Success);
    let (token, id) = h.reach_offer(&ba, tab, pump);
    let read = h.choose(&ba, tab, &token, &id, true);
    let queued = h.advance(read, &ba, tab, pump);
    assert!(matches!(queued, Effect::Native(_)));
    h.owner.cancel();
    denied(h.advance(queued, &ba, tab, pump));
    blank_fixture(driver, pump);

    // Actual OS credential removed between matching offer and selection: the
    // worker must fail closed on missing backend data; no recreated entry.
    assert_eq!(driver.load(&href, pump), Load::Success);
    let (token, id) = h.reach_offer(&ba, tab, pump);
    records_a.remove(&id, a);
    let read = h.choose(&ba, tab, &token, &id, true);
    denied(h.advance(read, &ba, tab, pump));
    blank_fixture(driver, pump);

    h.finish();
    records_a.finish();
    records_b.finish();
    temp.close().unwrap();
    pa.close().unwrap();
    pb.close().unwrap();
    eprintln!("[native async autofill research] actual isolated OS-store selection, argument transport, stale/profile/port/tab/temporary/backend denials PASSED");
}
