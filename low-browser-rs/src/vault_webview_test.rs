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
    assert_eq!(evaluate_chrome(&mut engine,&rx,&mut pump,"!document.getElementById('vault').open && document.getElementById('vaultReveal').textContent===''"),Value::Bool(true));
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
    post(
        engine.chrome.as_ref().unwrap(),
        json!({"cmd":"vault","action":"close"}),
    );
    until(&mut engine, &rx, &mut pump, |e| e.vault.is_none());
    #[cfg(windows)]
    let exit = engine.browser_exit();
    drop(engine);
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
