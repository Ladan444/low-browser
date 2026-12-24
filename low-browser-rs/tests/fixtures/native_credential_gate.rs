//! Test-only deliberate synthetic credential flow. Profile, tab selection,
//! chrome consent and backend are explicit fixture state (not production
//! integration). Native document stamp and argument transport are real Wry.
use super::*;

const TEST_USERNAME: &str = "low-synthetic-user@example.invalid";
const TEST_PASSWORD: &str = "LOW-SYNTHETIC-CREDENTIAL-ONLY";
const RECORD_ID: &str = "synthetic-record-a";

#[derive(Clone, Copy)]
struct HostContext {
    profile: &'static str,
    temporary: bool,
    tab: u64,
    active: bool,
}
impl HostContext {
    fn eligible(self) -> bool {
        self.active && !self.temporary && self.profile == "synthetic-profile-a"
    }
}

struct Ticket {
    profile: &'static str,
    tab: u64,
    stamp: DocumentStamp,
    world: String,
    isolated_nonce: String,
    chrome_token: String,
    selected: &'static str,
    expires: Instant,
}
struct SyntheticBackend<'a> {
    origin: &'a str,
    available: bool,
    reads: usize,
}
impl SyntheticBackend<'_> {
    fn read(
        &mut self,
        profile: &str,
        id: &str,
        origin: &str,
    ) -> Option<(&'static str, &'static str)> {
        self.reads += 1;
        (self.available
            && profile == "synthetic-profile-a"
            && id == RECORD_ID
            && origin == self.origin)
            .then_some((TEST_USERNAME, TEST_PASSWORD))
    }
}
#[derive(Default)]
struct FixtureGate {
    ticket: Option<Ticket>,
    dispatches: usize,
}
impl FixtureGate {
    fn prepare(
        &mut self,
        driver: &Native<'_>,
        ctx: HostContext,
        explicit_chrome_gesture: bool,
        origin: &str,
        pump: Pump<'_>,
    ) -> Option<String> {
        self.ticket = None;
        if !ctx.eligible() || !explicit_chrome_gesture {
            return None;
        }
        let stamp = driver.stamp()?;
        if stamp.origin != origin {
            return None;
        }
        let world = driver.world(pump);
        let isolated_nonce = nonce();
        let probe = marker_call(
            driver,
            &world,
            "lowMarkerProbe",
            &stamp.origin,
            &stamp.href,
            &isolated_nonce,
            pump,
        )
        .ok()?;
        if probe != json!(true) || driver.stamp().as_ref() != Some(&stamp) {
            return None;
        }
        let chrome_token = nonce();
        self.ticket = Some(Ticket {
            profile: ctx.profile,
            tab: ctx.tab,
            stamp,
            world,
            isolated_nonce,
            chrome_token: chrome_token.clone(),
            selected: RECORD_ID,
            expires: Instant::now() + Duration::from_secs(15),
        });
        Some(chrome_token)
    }

    fn confirm(
        &mut self,
        driver: &Native<'_>,
        ctx: HostContext,
        explicit_chrome_gesture: bool,
        chrome_token: &str,
        selected: &str,
        backend: &mut SyntheticBackend<'_>,
        pump: Pump<'_>,
    ) -> bool {
        let Some(ticket) = self.ticket.take() else {
            return false;
        };
        // One shot even for wrong token, expired/cancelled or context change.
        if !ctx.eligible()
            || !explicit_chrome_gesture
            || ctx.profile != ticket.profile
            || ctx.tab != ticket.tab
            || chrome_token != ticket.chrome_token
            || selected != ticket.selected
            || Instant::now() >= ticket.expires
            || driver.stamp().as_ref() != Some(&ticket.stamp)
            || backend.origin != ticket.stamp.origin
        {
            return false;
        }
        // Fetch only after complete validation, then recheck the native stamp
        // before dispatch. The test backend is synchronous; production is not.
        let Some((username, password)) =
            backend.read(ticket.profile, selected, &ticket.stamp.origin)
        else {
            return false;
        };
        if driver.stamp().as_ref() != Some(&ticket.stamp) {
            return false;
        }
        self.dispatches += 1;
        driver
            .credential_arguments(
                &ticket.world,
                &ticket.stamp,
                &ticket.isolated_nonce,
                username,
                password,
                pump,
            )
            .unwrap_or(false)
    }
}

fn readback(driver: &Native<'_>, pump: Pump<'_>) {
    let world = driver.verification_world(pump);
    let read = driver
        .evaluate(
            &world,
            "Array.from(document.querySelectorAll('input[name=u],input[name=p]')).map(e=>e.value)",
            pump,
        )
        .expect("isolated synthetic verification callback");
    // Neither values nor a partially filled field are logged on failure.
    assert!(
        read == json!([TEST_USERNAME, TEST_PASSWORD]),
        "synthetic credential values differ"
    );
}

pub(super) fn exercise(
    driver: &Native<'_>,
    ordinary_ipc: &AtomicUsize,
    a: &str,
    b: &str,
    pump: Pump<'_>,
) {
    let href = format!("{a}/");
    let ctx = HostContext {
        profile: "synthetic-profile-a",
        temporary: false,
        tab: 9,
        active: true,
    };
    let mut backend = SyntheticBackend {
        origin: a,
        available: true,
        reads: 0,
    };
    let mut gate = FixtureGate::default();

    assert_eq!(driver.load(&href, pump), Load::Success);
    assert!(gate.prepare(driver, ctx, false, a, pump).is_none());
    // Exercise the real Wry ordinary site's IPC transport; the fixture sink
    // discards it and has no path to credentials or to the host gate.
    let before = ordinary_ipc.load(Ordering::SeqCst);
    assert_eq!(generic_read_or_fixture_mutation(driver.view,
        "(()=>{if(typeof window.ipc?.postMessage!=='function')return false;window.ipc.postMessage(JSON.stringify({cmd:'synthetic-credential-confirm',token:'untrusted'}));return true})()",pump),json!(true));
    let deadline = Instant::now() + Duration::from_secs(10);
    while ordinary_ipc.load(Ordering::SeqCst) == before {
        assert!(
            Instant::now() < deadline,
            "ordinary fixture IPC sink did not receive request"
        );
        pump();
    }
    assert!(driver.view.url().is_ok_and(|url| url == href));
    blank(driver.view, pump);
    assert_eq!((backend.reads, gate.dispatches), (0, 0));
    assert_eq!(generic_read_or_fixture_mutation(driver.view,
        "typeof globalThis.lowSyntheticCredentialConfirm==='undefined' && typeof window.lowSyntheticCredentialConfirm==='undefined'",pump),json!(true));

    // Positive deliberate selection. Before host confirmation nothing is read
    // from even the synthetic backend, and the fields are empty.
    let token = gate
        .prepare(driver, ctx, true, a, pump)
        .expect("synthetic host selection");
    blank(driver.view, pump);
    assert_eq!((backend.reads, gate.dispatches), (0, 0));
    assert!(gate.confirm(driver, ctx, true, &token, RECORD_ID, &mut backend, pump));
    assert_eq!((backend.reads, gate.dispatches), (1, 1));
    readback(driver, pump);
    assert!(!gate.confirm(driver, ctx, true, &token, RECORD_ID, &mut backend, pump));
    assert_eq!((backend.reads, gate.dispatches), (1, 1));

    // Every wrong host state rejects before the synthetic backend and dispatch.
    for changed in [
        HostContext {
            profile: "other-profile",
            ..ctx
        },
        HostContext {
            temporary: true,
            ..ctx
        },
        HostContext { tab: 10, ..ctx },
        HostContext {
            active: false,
            ..ctx
        },
    ] {
        assert_eq!(driver.load(&href, pump), Load::Success);
        let token = gate.prepare(driver, ctx, true, a, pump).unwrap();
        assert!(!gate.confirm(driver, changed, true, &token, RECORD_ID, &mut backend, pump));
        blank(driver.view, pump);
    }
    for (gesture, wrong_token, selected) in [
        (false, false, RECORD_ID),
        (true, true, RECORD_ID),
        (true, false, "wrong-record"),
    ] {
        assert_eq!(driver.load(&href, pump), Load::Success);
        let token = gate.prepare(driver, ctx, true, a, pump).unwrap();
        let provided = if wrong_token {
            "wrong-chrome-token"
        } else {
            &token
        };
        assert!(!gate.confirm(driver, ctx, gesture, provided, selected, &mut backend, pump));
        blank(driver.view, pump);
    }
    assert_eq!((backend.reads, gate.dispatches), (1, 1));

    // Origin and native document generation actually change before confirmation.
    for origin in [a, b] {
        assert_eq!(driver.load(&href, pump), Load::Success);
        let token = gate.prepare(driver, ctx, true, a, pump).unwrap();
        let previous = gate.ticket.as_ref().unwrap().stamp.clone();
        assert_eq!(driver.load(&format!("{origin}/"), pump), Load::Success);
        let changed = driver.stamp().expect("changed native document");
        assert_ne!(
            changed.generation, previous.generation,
            "native generation must change"
        );
        assert!(!gate.confirm(driver, ctx, true, &token, RECORD_ID, &mut backend, pump));
        blank(driver.view, pump);
    }
    assert!(
        gate.prepare(driver, ctx, true, a, pump).is_none(),
        "wrong exact origin offered account"
    );
    assert_eq!((backend.reads, gate.dispatches), (1, 1));

    assert_eq!(driver.load(&href, pump), Load::Success);
    let token = gate.prepare(driver, ctx, true, a, pump).unwrap();
    let previous = gate.ticket.as_ref().unwrap().stamp.clone();
    generic_read_or_fixture_mutation(driver.view, "history.pushState({},'', '/other');true", pump);
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if driver
            .stamp()
            .is_some_and(|s| s.generation != previous.generation && s.href.ends_with("/other"))
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "native same-document URI generation didn't change"
        );
        pump();
    }
    assert!(!gate.confirm(driver, ctx, true, &token, RECORD_ID, &mut backend, pump));
    blank(driver.view, pump);

    assert_eq!(driver.load(&format!("{a}/ambiguous"), pump), Load::Success);
    assert!(gate.prepare(driver, ctx, true, a, pump).is_none());
    blank(driver.view, pump);
    assert_eq!((backend.reads, gate.dispatches), (1, 1));

    assert_eq!(driver.load(&href, pump), Load::Success);
    let token = gate.prepare(driver, ctx, true, a, pump).unwrap();
    backend.available = false;
    assert!(!gate.confirm(driver, ctx, true, &token, RECORD_ID, &mut backend, pump));
    assert_eq!((backend.reads, gate.dispatches), (2, 1));
    blank(driver.view, pump);
    backend.available = true;

    // Same native document with replaced form: final host stamp can still
    // match, but isolated exact DOM refs veto after arguments arrive.
    let token = gate.prepare(driver, ctx, true, a, pump).unwrap();
    generic_read_or_fixture_mutation(
        driver.view,
        "document.querySelector('form').outerHTML=document.querySelector('form').outerHTML;true",
        pump,
    );
    assert!(!gate.confirm(driver, ctx, true, &token, RECORD_ID, &mut backend, pump));
    assert_eq!((backend.reads, gate.dispatches), (3, 2));
    blank(driver.view, pump);

    // Direct test-only late delivery after navigation reproduces the race
    // between last host check and native async execution. No normal host route
    // bypasses the gate; only the fixed synthetic test strings are used here.
    gate.prepare(driver, ctx, true, a, pump).unwrap();
    let stale = gate.ticket.take().unwrap();
    assert_eq!(driver.load(&format!("{b}/"), pump), Load::Success);
    assert!(!driver
        .credential_arguments(
            &stale.world,
            &stale.stamp,
            &stale.isolated_nonce,
            TEST_USERNAME,
            TEST_PASSWORD,
            pump
        )
        .unwrap_or(false));
    blank(driver.view, pump);

    assert_eq!(driver.load(&href, pump), Load::Success);
    gate.prepare(driver, ctx, true, a, pump).unwrap();
    let wrong = gate.ticket.take().unwrap();
    assert!(!driver
        .credential_arguments(
            &wrong.world,
            &wrong.stamp,
            "wrong-isolated-nonce",
            TEST_USERNAME,
            TEST_PASSWORD,
            pump
        )
        .unwrap_or(false));
    assert!(!driver
        .credential_arguments(
            &wrong.world,
            &wrong.stamp,
            &wrong.isolated_nonce,
            TEST_USERNAME,
            TEST_PASSWORD,
            pump
        )
        .unwrap_or(false));
    blank(driver.view, pump);
    eprintln!("[native synthetic credential] explicit typed argument delivery, host/profile/tab/backend gates and stale context negatives passed");
}
