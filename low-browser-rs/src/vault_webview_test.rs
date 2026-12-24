//! Exercise the real isolated chrome and native credential backend together.
//! The ignored test must be run only against a disposable test keyring.
use super::*;
use std::sync::mpsc;
use std::time::{Duration, Instant};

fn tick(engine: &mut Engine, rx: &mpsc::Receiver<AppEvent>, pump: &mut impl FnMut()) {
    pump();
    for event in rx.try_iter() {
        let _ = engine.handle_event(event);
    }
}
fn until(
    engine: &mut Engine,
    rx: &mpsc::Receiver<AppEvent>,
    pump: &mut impl FnMut(),
    condition: impl Fn(&Engine) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        tick(engine, rx, pump);
        if condition(engine) {
            return;
        }
        assert!(Instant::now() < deadline, "native vault UI timed out");
    }
}
fn drain(engine: &mut Engine, rx: &mpsc::Receiver<AppEvent>, pump: &mut impl FnMut()) {
    let deadline = Instant::now() + Duration::from_millis(750);
    while Instant::now() < deadline {
        tick(engine, rx, pump);
    }
}
fn post(view: &wry::WebView, msg: Value) {
    let json = serde_json::to_string(&msg.to_string()).unwrap();
    view.evaluate_script(&format!("window.ipc.postMessage({json})"))
        .unwrap();
}

fn evaluate_chrome(
    engine: &mut Engine,
    rx: &mpsc::Receiver<AppEvent>,
    pump: &mut impl FnMut(),
    script: &str,
) -> Value {
    let (tx, result) = mpsc::channel();
    engine
        .chrome
        .as_ref()
        .unwrap()
        .evaluate_script_with_callback(script, move |value| {
            let _ = tx.send(value);
        })
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        tick(engine, rx, pump);
        if let Ok(value) = result.try_recv() {
            return serde_json::from_str(&value).expect("native JSON callback");
        }
        assert!(
            Instant::now() < deadline,
            "native chrome evaluation timed out"
        );
    }
}

// Observe only the explicit staging command from real separate Wry sources.
// Production's IPC allowlist still rejects it. This fixture-only interception
// proves source separation; a raw Chrome post simulates the final trusted
// gesture, while the actual fixture renderer must reject scripted clicks.
fn selection_event(
    engine: &mut Engine,
    rx: &mpsc::Receiver<AppEvent>,
    pump: &mut impl FnMut(),
    duration: Duration,
) -> Option<(crate::ipc_policy::Source, Value)> {
    use crate::ipc_policy::Source;
    let deadline = Instant::now() + duration;
    loop {
        pump();
        for event in rx.try_iter() {
            let payload = match &event {
                AppEvent::Chrome(body) => Some((Source::Chrome, body)),
                AppEvent::TrustedPage(_, source, body) => Some((*source, body)),
                AppEvent::Ipc(_, body) => Some((Source::Untrusted, body)),
                _ => None,
            };
            if let Some((source, body)) = payload {
                if body.contains("\"vault-selection-research\"") {
                    if let Ok(value) = serde_json::from_str::<Value>(body) {
                        if value["cmd"] == "vault-selection-research" {
                            return Some((source, value));
                        }
                    }
                }
            }
            let _ = engine.handle_event(event);
        }
        if Instant::now() >= deadline {
            return None;
        }
    }
}
fn selection_reply(
    worker: &crate::vault_selection::Worker,
    engine: &mut Engine,
    rx: &mpsc::Receiver<AppEvent>,
    pump: &mut impl FnMut(),
) -> crate::vault_selection::Reply {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        tick(engine, rx, pump);
        if let Ok(reply) = worker.reply.try_recv() {
            return reply;
        }
        assert!(
            Instant::now() < deadline,
            "synthetic selection OS worker timed out"
        );
    }
}
fn selection_fixture(engine: &mut Engine, rx: &mpsc::Receiver<AppEvent>, pump: &mut impl FnMut()) {
    use crate::{
        ipc_policy::Source,
        vault::VaultError,
        vault_access::ProfileBinding,
        vault_selection::{Authority, Reply, Target, Worker},
    };
    const A: &str = "https://selection-fixture.invalid:444/login";
    const B: &str = "https://selection-fixture.invalid:445/login";
    const USER: &str = "synthetic <account> only";
    const PASS: &str = "LOW-SYNTHETIC-SELECTION-ONLY";
    for source in [
        Source::Chrome,
        Source::Untrusted,
        Source::Settings,
        Source::Home,
    ] {
        assert!(
            !crate::ipc_policy::allow(source, "vault-selection-research"),
            "research selection must remain unreachable through production IPC"
        );
    }
    let profile = ProfileBinding::active().unwrap();
    let mut authority = Authority::default();

    // Seed two real disposable OS-store records in the existing manual UI
    // under the engine's actual exclusive ManualVault lease.
    post(
        engine.chrome.as_ref().unwrap(),
        json!({"cmd":"vault","action":"open"}),
    );
    until(engine, rx, pump, |e| e.vault.is_some());
    for (url, username, password) in [(A, USER, PASS), (B, "other-port", "other-synthetic-only")] {
        post(
            engine.chrome.as_ref().unwrap(),
            json!({"cmd":"vault","action":"add",
            "origin":url,"username":username,"password":password}),
        );
        drain(engine, rx, pump);
    }
    let saved = serde_json::to_value(engine.vault.as_ref().unwrap().list().unwrap()).unwrap();
    let rows = saved.as_array().unwrap();
    assert_eq!(rows.len(), 2);
    let account = rows.iter().find(|row| row["username"] == USER).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let other = rows
        .iter()
        .find(|row| row["username"] == "other-port")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let target = || {
        let tab = engine.active_tab().unwrap();
        Target::fixture(profile.clone(), tab.instance, tab.document, A).unwrap()
    };
    let initial = target();
    // Even a synthetic authorized selection cannot open a worker while
    // existing manual management retains its production ownership lease.
    let lookup = authority.begin(Source::Chrome, true, &initial).unwrap();
    assert!(matches!(
        Worker::start(&engine.vault_access, lookup),
        Err(VaultError::Busy)
    ));
    assert!(engine.vault_access.busy());
    // A mistakenly created second Access handle cannot bypass the actual
    // process-wide exclusive ownership slot.
    assert!(matches!(
        crate::vault_access::ManualVault::open(&crate::vault_access::Access::default()),
        Err(VaultError::Busy)
    ));
    authority.cancel();
    post(
        engine.chrome.as_ref().unwrap(),
        json!({"cmd":"vault","action":"close"}),
    );
    until(engine, rx, pump, |e| e.vault.is_none());
    assert!(!engine.vault_access.busy());

    // Real separate native ordinary page, not the privileged Chrome view.
    // The target stamp remains explicitly synthetic (no production HTTPS
    // proof or fill); the ordinary page itself has no selection capability.
    engine
        .active_view()
        .unwrap()
        .load_html(
            "<!doctype html><title>LOW ordinary selection fixture</title><p>Unprivileged</p>",
        )
        .unwrap();
    until(engine, rx, pump, |e| {
        e.active_tab().is_some_and(|t| !t.loading)
            && e.active_view()
                .and_then(|v| v.url().ok())
                .is_some_and(|url| {
                    crate::ipc_policy::page_source(&url, cfg!(windows)) == Source::Untrusted
                })
    });
    drain(engine, rx, pump);
    post(
        engine.active_view().unwrap(),
        json!({"cmd":"vault-selection-research","action":"begin","confirmed":true}),
    );
    assert!(
        selection_event(engine, rx, pump, Duration::from_millis(750)).is_none(),
        "ordinary Wry page must not reach selection authorization"
    );
    let target = {
        let tab = engine.active_tab().unwrap();
        Target::fixture(profile.clone(), tab.instance, tab.document, A).unwrap()
    };

    // Actual privileged Chrome posts the explicit begin fixture action;
    // production handler is still absent/denies this staging command.
    post(
        engine.chrome.as_ref().unwrap(),
        json!({"cmd":"vault-selection-research","action":"begin","confirmed":true}),
    );
    let (source, begin) = selection_event(engine, rx, pump, Duration::from_secs(10)).unwrap();
    assert_eq!(source, Source::Chrome);
    let lookup = authority
        .begin(
            source,
            begin["action"] == "begin" && begin["confirmed"] == true,
            &target,
        )
        .unwrap();
    let worker = Worker::start(&engine.vault_access, lookup).unwrap();
    let Reply::Suggestions(reply) = selection_reply(&worker, engine, rx, pump) else {
        panic!("expected profile-bound suggestions")
    };
    let offer = authority.offer(reply, &target).unwrap();
    assert!(
        offer.rows.len() == 1
            && offer.rows[0].id == account
            && offer.rows[0].username.as_str() == USER,
        "exact HTTPS port/account only"
    );

    // While the worker owns its Vault, the real manual Chrome open action
    // must not open another index snapshot.
    post(
        engine.chrome.as_ref().unwrap(),
        json!({"cmd":"vault","action":"open"}),
    );
    drain(engine, rx, pump);
    assert!(engine.vault.is_none() && engine.vault_access.busy());

    engine
        .chrome
        .as_ref()
        .unwrap()
        .evaluate_script(include_str!("../tests/fixtures/vault_selection_chrome.js"))
        .unwrap();
    #[derive(serde::Serialize)]
    struct Account<'a> {
        id: &'a str,
        username: &'a str,
    }
    #[derive(serde::Serialize)]
    struct UiOffer<'a> {
        token: &'a str,
        origin: &'a str,
        profile: &'a str,
        accounts: Vec<Account<'a>>,
    }
    engine.vault_send(
        "lowVaultSelectionResearchOffer",
        &UiOffer {
            token: &offer.token,
            origin: &offer.origin,
            profile: &offer.profile,
            accounts: offer
                .rows
                .iter()
                .map(|row| Account {
                    id: &row.id,
                    username: row.username.as_str(),
                })
                .collect(),
        },
    );
    drain(engine, rx, pump);
    assert_eq!(evaluate_chrome(engine,rx,pump,
        "(()=>{const d=document.getElementById('lowVaultSelectionResearch'); const row=document.getElementById('lowVaultSelectionResearchRows');return !!d?.open && row.children.length===1 && row.textContent==='synthetic <account> only' && !row.querySelector('account') && document.getElementById('lowVaultSelectionResearchConfirm').disabled})()"),json!(true));
    // A native renderer's ordinary programmatic clicks cannot count as
    // the trusted account selection or final explicit confirmation.
    engine.chrome.as_ref().unwrap().evaluate_script(
        "document.getElementById('lowVaultSelectionResearchRows').firstElementChild.click(); document.getElementById('lowVaultSelectionResearchConfirm').click();"
    ).unwrap();
    assert!(selection_event(engine, rx, pump, Duration::from_millis(750)).is_none());
    assert_eq!(
        evaluate_chrome(
            engine,
            rx,
            pump,
            "document.getElementById('lowVaultSelectionResearchConfirm').disabled"
        ),
        json!(true)
    );

    // Defence in depth even if a future route mistakenly hands an ordinary
    // source to the authorizer: it cannot consume a valid Chrome offer.
    assert!(authority
        .select(Source::Untrusted, true, &offer.token, &account, &target)
        .is_err());
    assert!(authority
        .select(Source::Settings, true, &offer.token, &account, &target)
        .is_err());

    // Synthetic direct Chrome post simulates the real explicit selection
    // gesture; trusted physical click behavior is separately renderer-tested.
    post(
        engine.chrome.as_ref().unwrap(),
        json!({"cmd":"vault-selection-research","action":"select",
        "token":offer.token,"id":account,"confirmed":true}),
    );
    let (source, select) = selection_event(engine, rx, pump, Duration::from_secs(10)).unwrap();
    let selected = authority
        .select(
            source,
            select["action"] == "select" && select["confirmed"] == true,
            select["token"].as_str().unwrap(),
            select["id"].as_str().unwrap(),
            &target,
        )
        .unwrap();
    worker.select(selected).unwrap();
    let Reply::Selected(reply) = selection_reply(&worker, engine, rx, pump) else {
        panic!("expected private selected record")
    };
    let credential = authority.finish(reply, &target).unwrap();
    assert!(
        credential.username.as_str() == USER && credential.password.as_str() == PASS,
        "selected actual OS-store synthetic credential"
    );
    drop(credential); // Never sent to Chrome/ordinary page, no fill.
    assert!(authority
        .select(Source::Chrome, true, &offer.token, &account, &target)
        .is_err());
    assert!(
        engine.vault_access.busy(),
        "worker retains ownership through confirmation completion"
    );
    worker.stop_fixture();
    assert!(!engine.vault_access.busy());

    // Wrong record ID (same hostname but another port) and expired document
    // are denied with no selected worker command. The worker keeps lease
    // until stopped even though the UI authorization is cancelled.
    for case in 0..4 {
        let stale_document = case == 1;
        let lookup = authority.begin(Source::Chrome, true, &target).unwrap();
        let worker = Worker::start(&engine.vault_access, lookup).unwrap();
        let Reply::Suggestions(reply) = selection_reply(&worker, engine, rx, pump) else {
            panic!("expected suggestions")
        };
        let offer = authority.offer(reply, &target).unwrap();
        let tab = engine.active_tab().unwrap();
        let stale = Target::fixture(profile.clone(), tab.instance, tab.document + 1, A).unwrap();
        assert!(authority
            .select(
                Source::Chrome,
                case != 3,
                if case == 2 {
                    "wrong-token"
                } else {
                    &offer.token
                },
                if case == 0 { &other } else { &account },
                if stale_document { &stale } else { &target }
            )
            .is_err());
        assert!(engine.vault_access.busy());
        worker.stop_fixture();
        assert!(!engine.vault_access.busy());
    }
    engine.vault_send("lowVaultSelectionResearchClear", &true);
    // Exact cleanup under real existing manual ownership once worker has
    // closed its OS backend and released the lease.
    post(
        engine.chrome.as_ref().unwrap(),
        json!({"cmd":"vault","action":"open"}),
    );
    until(engine, rx, pump, |e| e.vault.is_some());
    for row in rows {
        post(
            engine.chrome.as_ref().unwrap(),
            json!({"cmd":"vault","action":"delete",
            "id":row["id"],"origin":row["origin"],"confirmed":true}),
        );
        drain(engine, rx, pump);
    }
    assert!(engine.vault.as_ref().unwrap().list().unwrap().is_empty());
    post(
        engine.chrome.as_ref().unwrap(),
        json!({"cmd":"vault","action":"close"}),
    );
    until(engine, rx, pump, |e| e.vault.is_none());
    assert!(!engine.vault_access.busy());
    eprintln!("[native staged selection] exclusive real OS-store ownership, Chrome-only one-shot selection, port/stale/ordinary denial and exact cleanup PASSED (synthetic target stamp, no fill)");
}

fn exercise(spawner: Box<dyn ChildSpawner>, root: &std::path::Path, mut pump: impl FnMut()) {
    crate::profiles::initialize(root, crate::profiles::Selection::Named("vault-ui".into()))
        .unwrap();
    let dir = crate::profiles::active_dir().unwrap();
    let store = Store::load().unwrap();
    let (tx, rx) = mpsc::channel();
    let proxy = Arc::new(move |event| {
        let _ = tx.send(event);
    });
    let mut engine = Engine::with_store(spawner, "native vault fixture".into(), proxy, store, &dir);
    engine.test_track_tabs = true;
    engine.start(1100., 760.).unwrap();
    until(&mut engine, &rx, &mut pump, |e| {
        e.active_tab().is_some_and(|t| !t.loading)
    });
    drain(&mut engine, &rx, &mut pump);
    assert!(
        engine.vault_ready,
        "native chrome must prove secure configuration"
    );
    // Active tab (including privileged low://settings) is not the vault chrome.
    post(
        engine.active_view().unwrap(),
        json!({"cmd":"vault","action":"open"}),
    );
    drain(&mut engine, &rx, &mut pump);
    assert!(engine.vault.is_none());
    // All vault messages below originate from the actual privileged native
    // chrome, not a WebView containing an ordinary page.
    post(
        engine.chrome.as_ref().unwrap(),
        json!({"cmd":"vault","action":"open"}),
    );
    until(&mut engine, &rx, &mut pump, |e| e.vault.is_some());
    drain(&mut engine, &rx, &mut pump);
    assert_eq!(
        evaluate_chrome(
            &mut engine,
            &rx,
            &mut pump,
            "document.getElementById('vault').open"
        ),
        Value::Bool(true)
    );
    // Native IPC and response validation for generated synthetic credentials.
    // The test observes only booleans and counters, never a generated secret.
    engine
        .chrome
        .as_ref()
        .unwrap()
        .evaluate_script(
            r#"
        window.fixtureGenerated={count:0,valid:false,error:false};
        const originalGenerated=window.lowVaultGenerated;
        window.lowVaultGenerated=data=>{
            window.fixtureGenerated.count++;
            window.fixtureGenerated.valid=typeof data.secret==='string' &&
                data.secret.length===20 && /[a-z]/.test(data.secret) &&
                /[A-Z]/.test(data.secret) && /[0-9]/.test(data.secret) &&
                /[^a-zA-Z0-9]/.test(data.secret);
            window.fixtureGenerated.error=typeof data.error==='string' && data.secret===null;
            originalGenerated(data);
        };
    "#,
        )
        .unwrap();
    let request = json!({"cmd":"vault","action":"generate","request":1,"confirmed":true,"options":{"length":20,"lower":true,"upper":true,"digits":true,"symbols":true}});
    post(engine.active_view().unwrap(), request.clone());
    let mut unconfirmed = request.clone();
    unconfirmed["confirmed"] = Value::Bool(false);
    post(engine.chrome.as_ref().unwrap(), unconfirmed);
    drain(&mut engine, &rx, &mut pump);
    assert_eq!(
        evaluate_chrome(
            &mut engine,
            &rx,
            &mut pump,
            "window.fixtureGenerated.count===0"
        ),
        Value::Bool(true)
    );
    post(engine.chrome.as_ref().unwrap(), request.clone());
    drain(&mut engine, &rx, &mut pump);
    assert_eq!(
        evaluate_chrome(&mut engine,&rx,&mut pump,"window.fixtureGenerated.count===1 && window.fixtureGenerated.valid && !window.fixtureGenerated.error && document.getElementById('vaultGenerated').hidden && document.getElementById('vaultGenerated').textContent===''"),
        Value::Bool(true)
    );
    assert!(engine.vault.as_ref().unwrap().list().unwrap().is_empty());
    let mut invalid = request;
    invalid["request"] = json!(2);
    invalid["options"]["length"] = json!(129);
    post(engine.chrome.as_ref().unwrap(), invalid);
    drain(&mut engine, &rx, &mut pump);
    assert_eq!(
        evaluate_chrome(&mut engine,&rx,&mut pump,"window.fixtureGenerated.count===2 && !window.fixtureGenerated.valid && window.fixtureGenerated.error"),
        Value::Bool(true)
    );
    post(
        engine.chrome.as_ref().unwrap(),
        json!({"cmd":"vault","action":"add","origin":"https://synthetic.invalid/path","username":"fixture-user","password":"fixture-password"}),
    );
    drain(&mut engine, &rx, &mut pump);
    let list = serde_json::to_value(engine.vault.as_ref().unwrap().list().unwrap()).unwrap();
    let id = list[0]["id"].as_str().expect("synthetic ID").to_owned();
    assert!(list.to_string().contains("https://synthetic.invalid"));
    assert!(!list.to_string().contains("fixture-password"));
    post(
        engine.chrome.as_ref().unwrap(),
        json!({"cmd":"vault","action":"reveal","id":id,"origin":"https://synthetic.invalid"}),
    );
    drain(&mut engine, &rx, &mut pump);
    // Compare the synthetic password inside the fixture; never return it
    // through the test harness or log it in an assertion message.
    assert_eq!(
        evaluate_chrome(
            &mut engine,
            &rx,
            &mut pump,
            "document.getElementById('vaultReveal').textContent==='fixture-password'"
        ),
        Value::Bool(true)
    );
    post(
        engine.chrome.as_ref().unwrap(),
        json!({"cmd":"vault","action":"close"}),
    );
    until(&mut engine, &rx, &mut pump, |e| e.vault.is_none());
    drain(&mut engine, &rx, &mut pump);
    assert_eq!(evaluate_chrome(&mut engine,&rx,&mut pump,"!document.getElementById('vault').open && document.getElementById('vaultReveal').textContent==='' && document.getElementById('vaultGenerated').textContent==='' && document.getElementById('vaultGenerated').hidden"),Value::Bool(true));
    post(
        engine.chrome.as_ref().unwrap(),
        json!({"cmd":"vault","action":"open"}),
    );
    until(&mut engine, &rx, &mut pump, |e| e.vault.is_some());
    let saved = engine
        .vault
        .as_ref()
        .unwrap()
        .reveal(&id, "https://synthetic.invalid")
        .is_ok_and(|v| v.as_str() == "fixture-password");
    assert!(saved, "OS-backed vault did not restore synthetic record");
    post(
        engine.chrome.as_ref().unwrap(),
        json!({"cmd":"vault","action":"delete","id":id,"origin":"https://synthetic.invalid","confirmed":true}),
    );
    drain(&mut engine, &rx, &mut pump);
    assert!(engine.vault.as_ref().unwrap().list().unwrap().is_empty());
    // Actual privileged file-input handling with a synthetic browser export,
    // a count-only preview, cancellation and a one-time native confirmation.
    let csv="name,url,username,password,note\r\nOne,https://csv-fixture.invalid/path,csv-user,csv-synthetic-secret,ignored\r\nDuplicate,https://csv-fixture.invalid/another,csv-user,duplicate-secret,ignored\r\nTwo,https://csv-fixture.invalid,second-user,second-synthetic-secret,ignored\r\nBad,file:///tmp/file,nobody,synthetic,ignored\r\n";
    let encoded = serde_json::to_string(csv).unwrap();
    engine.chrome.as_ref().unwrap().evaluate_script(&format!(r#"
       (()=>{{const dt=new DataTransfer();dt.items.add(new File([{encoded}],'synthetic.csv',{{type:'text/csv'}}));
       const input=document.getElementById('vaultCsv'); input.files=dt.files;input.dispatchEvent(new Event('change',{{bubbles:true}}));}})()
    "#)).unwrap();
    until(&mut engine, &rx, &mut pump, |e| e.password_import.is_some());
    let pending = engine.password_import.as_ref().unwrap();
    assert_eq!(pending.plan.preview().additions, 2);
    assert_eq!(pending.plan.preview().duplicates, 1);
    assert_eq!(pending.plan.preview().skipped, 1);
    let request = pending.request;
    let token = pending.token.clone();
    assert!(
        engine.vault.as_ref().unwrap().list().unwrap().is_empty(),
        "CSV preview must not save passwords"
    );
    assert_eq!(evaluate_chrome(&mut engine,&rx,&mut pump,"!document.getElementById('vaultCsvStatus').textContent.includes('csv-synthetic-secret')&&!document.getElementById('vaultCsvStatus').textContent.includes('csv-user')"),Value::Bool(true));
    post(
        engine.chrome.as_ref().unwrap(),
        json!({"cmd":"vault","action":"password-import-cancel"}),
    );
    until(&mut engine, &rx, &mut pump, |e| e.password_import.is_none());
    post(
        engine.chrome.as_ref().unwrap(),
        json!({"cmd":"vault","action":"password-import-confirm","request":request,"token":token,"confirmed":true}),
    );
    drain(&mut engine, &rx, &mut pump);
    assert!(
        engine.vault.as_ref().unwrap().list().unwrap().is_empty(),
        "cancelled CSV token must not write"
    );
    post(
        engine.chrome.as_ref().unwrap(),
        json!({"cmd":"vault","action":"password-import-preview","request":42,"csv":csv}),
    );
    until(&mut engine, &rx, &mut pump, |e| {
        e.password_import.as_ref().is_some_and(|p| p.request == 42)
    });
    let token = engine.password_import.as_ref().unwrap().token.clone();
    post(
        engine.chrome.as_ref().unwrap(),
        json!({"cmd":"vault","action":"password-import-confirm","request":42,"token":token,"confirmed":true}),
    );
    drain(&mut engine, &rx, &mut pump);
    let rows = serde_json::to_value(engine.vault.as_ref().unwrap().list().unwrap()).unwrap();
    assert_eq!(rows.as_array().unwrap().len(), 2);
    let index = std::fs::read_to_string(dir.join("vault-index-v1.json")).unwrap();
    assert!(
        !index.contains("csv-fixture")
            && !index.contains("csv-user")
            && !index.contains("synthetic-secret")
    );
    for row in rows.as_array().unwrap() {
        let id = row["id"].as_str().unwrap();
        let origin = row["origin"].as_str().unwrap();
        let username = row["username"].as_str().unwrap();
        let expected = if username == "csv-user" {
            "csv-synthetic-secret"
        } else {
            "second-synthetic-secret"
        };
        let correct = engine
            .vault
            .as_ref()
            .unwrap()
            .reveal(id, origin)
            .is_ok_and(|s| s.as_str() == expected);
        assert!(correct, "CSV credential did not round-trip in OS store");
        post(
            engine.chrome.as_ref().unwrap(),
            json!({"cmd":"vault","action":"delete","id":id,"origin":origin,"confirmed":true}),
        );
        drain(&mut engine, &rx, &mut pump);
    }
    assert!(engine.vault.as_ref().unwrap().list().unwrap().is_empty());
    post(
        engine.chrome.as_ref().unwrap(),
        json!({"cmd":"vault","action":"close"}),
    );
    until(&mut engine, &rx, &mut pump, |e| e.vault.is_none());
    selection_fixture(&mut engine, &rx, &mut pump);
    // Observe real native page transitions without going through Engine's
    // navigate command. Witnesses are revocation markers, not TLS grants.
    drain(&mut engine, &rx, &mut pump);
    let witness = |engine: &Engine| {
        engine
            .active_tab()
            .unwrap()
            .autofill_tracker
            .as_ref()
            .expect("native tracker registration")
            .witness()
    };
    let before = witness(&engine);
    assert!(before.unchanged());
    engine
        .active_view()
        .unwrap()
        .load_html("<!doctype html><title>native revocation fixture</title><p>synthetic</p>")
        .unwrap();
    until(&mut engine, &rx, &mut pump, |_| !before.unchanged());
    drain(&mut engine, &rx, &mut pump);
    let original = engine.active;
    let before = witness(&engine);
    let other = engine.spawn_tab("low://home", 1100., 760.).unwrap();
    assert!(
        !before.unchanged(),
        "opening tab revokes previous selection synchronously"
    );
    until(&mut engine, &rx, &mut pump, |e| {
        e.active_tab().is_some_and(|t| !t.loading)
    });
    let before = witness(&engine);
    engine.switch_tab(original);
    assert!(
        !before.unchanged(),
        "tab switch revokes previous selection synchronously"
    );
    engine.switch_tab(other);
    let closing = witness(&engine);
    engine.close_tab(other);
    assert!(
        !closing.unchanged(),
        "owner destruction poisons outstanding witness"
    );
    let teardown = witness(&engine);
    eprintln!("[native tab observer] native load, tab change and owner destruction invalidate witnesses; no TLS authorization or credential transport");

    #[cfg(windows)]
    let exit = engine.browser_exit();
    drop(engine);
    assert!(
        !teardown.unchanged(),
        "window destruction poisons outstanding witness"
    );
    #[cfg(windows)]
    assert!(
        exit.wait(Duration::from_secs(30), &mut pump),
        "native fixture normal shutdown"
    );
    crate::profiles::shutdown();
}

#[test]
#[ignore = "native privileged UI against disposable OS credential storage only"]
fn native_vault_ui() {
    let root = tempfile::tempdir().unwrap();
    #[cfg(windows)]
    {
        use winit::{
            event_loop::EventLoop,
            platform::{pump_events::EventLoopExtPumpEvents, windows::EventLoopBuilderExtWindows},
            window::Window,
        };
        let mut events = EventLoop::builder().with_any_thread(true).build().unwrap();
        #[allow(deprecated)]
        let window = events
            .create_window(
                Window::default_attributes()
                    .with_title("LOW synthetic vault fixture")
                    .with_visible(true),
            )
            .unwrap();
        let spawner = crate::backend_winit::test_spawner(window, root.path().join("native"));
        exercise(spawner, root.path(), || {
            let _ = events.pump_events(Some(Duration::from_millis(10)), |_, _| {});
        });
    }
    #[cfg(target_os = "linux")]
    {
        use gtk::prelude::*;
        gtk::init().unwrap();
        let window = gtk::Window::new(gtk::WindowType::Toplevel);
        let fixed = gtk::Fixed::new();
        window.add(&fixed);
        window.show_all();
        let spawner = crate::backend_linux::test_spawner(fixed, root.path().join("native"));
        exercise(spawner, root.path(), || {
            while gtk::events_pending() {
                gtk::main_iteration_do(false);
            }
            std::thread::sleep(Duration::from_millis(5));
        });
        window.close();
    }
}
