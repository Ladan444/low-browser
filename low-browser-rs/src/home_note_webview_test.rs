//! Native acceptance of the local note document authority. Synthetic text only.
use super::*;
use std::sync::mpsc;
use std::time::{Duration, Instant};

fn tick(engine: &mut Engine, rx: &mpsc::Receiver<AppEvent>, pump: &mut impl FnMut()) {
    pump();
    for event in rx.try_iter().take(128) {
        let _ = engine.handle_event(event);
    }
}
fn until(
    engine: &mut Engine,
    rx: &mpsc::Receiver<AppEvent>,
    pump: &mut impl FnMut(),
    phase: &str,
    check: impl Fn(&Engine) -> bool,
) {
    eprintln!("home note fixture: wait {phase}");
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        tick(engine, rx, pump);
        if check(engine) {
            return;
        }
        assert!(Instant::now() < deadline, "native note timed out: {phase}");
    }
}
fn drain(engine: &mut Engine, rx: &mpsc::Receiver<AppEvent>, pump: &mut impl FnMut()) {
    let deadline = Instant::now() + Duration::from_millis(750);
    while Instant::now() < deadline {
        tick(engine, rx, pump);
    }
}
fn probe(
    engine: &mut Engine,
    rx: &mpsc::Receiver<AppEvent>,
    pump: &mut impl FnMut(),
    script: &str,
) -> bool {
    let (tx, result) = mpsc::channel();
    engine
        .active_view()
        .unwrap()
        .evaluate_script_with_callback(script, move |value| {
            let _ = tx.send(value);
        })
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        tick(engine, rx, pump);
        if let Ok(value) = result.try_recv() {
            if value.trim().is_empty() {
                return false;
            }
            return serde_json::from_str::<bool>(&value).expect("native note boolean callback");
        }
        assert!(Instant::now() < deadline, "native note callback timed out");
    }
}
fn wait_home(engine: &mut Engine, rx: &mpsc::Receiver<AppEvent>, pump: &mut impl FnMut()) {
    until(
        engine,
        rx,
        pump,
        "active Home acknowledged note authority",
        |e| {
            e.active_tab().is_some_and(|t| {
                t.exact_home_document()
                    && t.home_note_binding
                        .as_ref()
                        .is_some_and(|b| b.acknowledged && b.document == t.document)
            })
        },
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if probe(engine,rx,pump,"document.readyState==='complete' && document.getElementById('home-note-open')?.disabled===false && document.getElementById('home-note-text')?.value==='' && document.getElementById('home-note-editor')?.hidden===true"){return;}
        assert!(
            Instant::now() < deadline,
            "native note Home renderer unavailable or private text leaked before explicit load"
        );
    }
}
fn bound_request(engine: &Engine, cmd: &str, request: u64) -> Value {
    let tab = engine.active_tab().unwrap();
    let binding = tab.home_note_binding.as_ref().unwrap();
    json!({"cmd":cmd,"instance":tab.instance,"document":tab.document,"token":binding.token.as_str(),"request":request,"confirmed":true})
}
fn post(engine: &Engine, msg: &Value) {
    // Real authenticated top-level Home bridge; users normally invoke through
    // trusted click handlers. Never echo synthetic text into test logs.
    engine
        .active_view()
        .unwrap()
        .evaluate_script(&format!("window.lowInternalSend?.({msg})"))
        .unwrap();
}

fn exercise(spawner: Box<dyn ChildSpawner>, root: &std::path::Path, mut pump: impl FnMut()) {
    let path = root.join("state.json");
    let mut store = Store::load_path(path.clone()).unwrap();
    store.set_homepage("low://home");
    assert!(store.set_home_note_enabled(true));
    assert_eq!(store.save_home_note(0, "SYNTHETIC_NOTE_FIRST").unwrap(), 1);
    let (tx, rx) = mpsc::channel();
    let proxy = Arc::new(move |event| {
        let _ = tx.send(event);
    });
    let mut engine = Engine::with_store(spawner, "native note fixture".into(), proxy, store, root);
    engine.start(1100., 760.).unwrap();
    wait_home(&mut engine, &rx, &mut pump);
    // Inspect only a boolean; never extract the note into the harness.
    engine.active_view().unwrap().evaluate_script(r#"
        window.fixtureNoteReply={count:0,correct:false};
        const originalNoteReply=window.lowHomeNoteReply;
        window.lowHomeNoteReply=data=>{
            window.fixtureNoteReply.count++;
            window.fixtureNoteReply.correct=data.ok===true&&data.revision===1&&data.text==='SYNTHETIC_NOTE_FIRST';
            originalNoteReply(data);
        };
    "#).unwrap();
    let load = bound_request(&engine, "home-note-load", 1);
    let mut deny = load.clone();
    deny["confirmed"] = Value::Bool(false);
    post(&engine, &deny);
    // Even current metadata cannot authorize an ordinary or Settings source.
    for source in [
        crate::ipc_policy::Source::Untrusted,
        crate::ipc_policy::Source::Settings,
        crate::ipc_policy::Source::Chrome,
    ] {
        engine.handle_ipc(&load.to_string(), source);
    }
    drain(&mut engine, &rx, &mut pump);
    assert!(probe(
        &mut engine,
        &rx,
        &mut pump,
        "window.fixtureNoteReply.count===0"
    ));
    post(&engine, &load);
    let deadline = Instant::now() + Duration::from_secs(10);
    while !probe(
        &mut engine,
        &rx,
        &mut pump,
        "window.fixtureNoteReply.count===1 && window.fixtureNoteReply.correct",
    ) {
        assert!(
            Instant::now() < deadline,
            "explicit native note read was not delivered to selected Home"
        );
    }
    let mut save = bound_request(&engine, "home-note-save", 2);
    save["revision"] = json!(1);
    save["value"] = json!("SYNTHETIC_NOTE_SECOND");
    post(&engine, &save);
    until(
        &mut engine,
        &rx,
        &mut pump,
        "authenticated note save",
        |e| lock_store(&e.ctx.store).settings().home_note.revision() == 2,
    );
    assert!(
        Store::load_path(path.clone())
            .unwrap()
            .settings()
            .home_note
            .text()
            == "SYNTHETIC_NOTE_SECOND"
    );
    let mut stale = bound_request(&engine, "home-note-save", 3);
    stale["revision"] = json!(1);
    stale["value"] = json!("SYNTHETIC_STALE");
    post(&engine, &stale);
    drain(&mut engine, &rx, &mut pump);
    assert!(lock_store(&engine.ctx.store).settings().home_note.text() == "SYNTHETIC_NOTE_SECOND");
    let mut forged = bound_request(&engine, "home-note-clear", 4);
    forged["revision"] = json!(2);
    forged["document"] = json!(0);
    post(&engine, &forged);
    drain(&mut engine, &rx, &mut pump);
    assert_eq!(
        lock_store(&engine.ctx.store)
            .settings()
            .home_note
            .revision(),
        2
    );

    let mut old_clear = bound_request(&engine, "home-note-clear", 4);
    old_clear["revision"] = json!(2);
    let home = engine.active;
    // An ordinary native page cannot use the old Home authority even via raw IPC.
    engine
        .spawn_tab(
            "data:text/html,<title>Synthetic%20ordinary%20page</title>",
            1100.,
            760.,
        )
        .unwrap();
    until(&mut engine, &rx, &mut pump, "ordinary page active", |e| {
        e.active != home
            && e.active_tab().is_some_and(|t| !t.loading)
            && e.active_view().and_then(|v| v.url().ok()).is_some_and(|u| {
                crate::ipc_policy::page_source(&u, cfg!(windows))
                    == crate::ipc_policy::Source::Untrusted
            })
    });
    let raw = serde_json::to_string(&old_clear.to_string()).unwrap();
    engine
        .active_view()
        .unwrap()
        .evaluate_script(&format!("window.ipc.postMessage({raw})"))
        .unwrap();
    drain(&mut engine, &rx, &mut pump);
    assert_eq!(
        lock_store(&engine.ctx.store)
            .settings()
            .home_note
            .revision(),
        2
    );
    engine.spawn_tab("low://home", 1100., 760.).unwrap();
    wait_home(&mut engine, &rx, &mut pump);
    post(&engine, &old_clear); // same origin, wrong native instance/token
    drain(&mut engine, &rx, &mut pump);
    assert_eq!(
        lock_store(&engine.ctx.store)
            .settings()
            .home_note
            .revision(),
        2
    );
    let mut clear = bound_request(&engine, "home-note-clear", 1);
    clear["revision"] = json!(2);
    post(&engine, &clear);
    until(
        &mut engine,
        &rx,
        &mut pump,
        "authenticated note clear",
        |e| lock_store(&e.ctx.store).settings().home_note.revision() == 3,
    );
    assert!(Store::load_path(path)
        .unwrap()
        .settings()
        .home_note
        .text()
        .is_empty());
    #[cfg(windows)]
    let exit = engine.browser_exit();
    #[cfg(target_os = "linux")]
    {
        engine.linux_meter = None;
        engine.linux_epoch = engine.linux_epoch.wrapping_add(1);
    }
    drop(engine);
    #[cfg(windows)]
    assert!(exit.wait(Duration::from_secs(30), &mut pump));
    #[cfg(target_os = "linux")]
    pump_shutdown(Duration::from_secs(2));
}

#[cfg(target_os = "linux")]
fn pump_shutdown(duration: Duration) {
    let deadline = Instant::now() + duration;
    while Instant::now() < deadline {
        for _ in 0..64 {
            if !gtk::events_pending() {
                break;
            }
            gtk::main_iteration_do(false);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
#[ignore = "native WebView2/WebKitGTK, synthetic local note only"]
fn native_home_note_authority() {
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
                    .with_title("LOW home note fixture")
                    .with_visible(false),
            )
            .unwrap();
        std::fs::create_dir_all(root.path().join("native/sites")).unwrap();
        std::fs::create_dir_all(root.path().join("native/chrome")).unwrap();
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
            for _ in 0..64 {
                if !gtk::events_pending() {
                    break;
                }
                gtk::main_iteration_do(false);
            }
            std::thread::sleep(Duration::from_millis(5));
        });
        window.close();
        pump_shutdown(Duration::from_millis(500));
        drop(window);
        pump_shutdown(Duration::from_millis(500));
        root.close().unwrap();
    }
}
