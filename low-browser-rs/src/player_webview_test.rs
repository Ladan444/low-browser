//! Native routing and drawing-policy acceptance only. Never creates or plays audio.
use super::*;
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};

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
    check: impl Fn(&Engine) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        tick(engine, rx, pump);
        if check(engine) {
            return;
        }
        assert!(Instant::now() < deadline, "native player timed out");
    }
}
fn js_bool(
    engine: &mut Engine,
    id: u64,
    script: &str,
    rx: &mpsc::Receiver<AppEvent>,
    pump: &mut impl FnMut(),
) -> bool {
    let (send, recv) = mpsc::channel();
    engine
        .tabs
        .iter()
        .find(|t| t.id == id)
        .unwrap()
        .view
        .as_ref()
        .unwrap()
        .evaluate_script_with_callback(script, move |answer| {
            let _ = send.send(answer);
        })
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        tick(engine, rx, pump);
        if let Ok(value) = recv.try_recv() {
            return serde_json::from_str::<bool>(&value).unwrap_or(false);
        }
        assert!(
            Instant::now() < deadline,
            "native player callback timed out"
        );
    }
}
fn exercise(spawner: Box<dyn ChildSpawner>, root: &std::path::Path, mut pump: impl FnMut()) {
    let mut store = Store::load_path(root.join("state.json")).unwrap();
    store.set_homepage("low://player");
    let (tx, rx) = mpsc::channel();
    let proxy = Arc::new(move |event| {
        let _ = tx.send(event);
    });
    let mut engine =
        Engine::with_store(spawner, "native player fixture".into(), proxy, store, root);
    engine.start(1100., 760.).unwrap();
    until(&mut engine, &rx, &mut pump, |e| {
        e.active_tab().is_some_and(|t| {
            !t.loading
                && t.view
                    .as_ref()
                    .and_then(|v| v.url().ok())
                    .is_some_and(|url| pages::is_player_url(&url))
        })
    });
    let id = engine.active;
    assert!(js_bool(&mut engine,id,"document.getElementById('playerFile')?.type==='file' && document.getElementById('playerPlay').disabled && !document.getElementById('playerAudio').hasAttribute('src') && document.body.dataset.playerVisible==='true'",&rx,&mut pump));
    // Synthetic UI cannot invoke privileged commands; the player uses existing open-only policy.
    let before = lock_store(&engine.ctx.store).settings().clone();
    engine
        .active_view()
        .unwrap()
        .evaluate_script("window.lowInternalSend?.({cmd:'set-theme',value:'light'})")
        .unwrap();
    engine.spawn_tab("low://home", 1100., 760.).unwrap();
    engine.sync_chrome();
    until(&mut engine, &rx, &mut pump, |e| {
        e.active != id && e.active_tab().is_some_and(|t| !t.loading)
    });
    assert_eq!(lock_store(&engine.ctx.store).settings().theme, before.theme);
    assert!(js_bool(&mut engine,id,"document.body.dataset.playerVisible==='false' && document.getElementById('playerAudio').paused",&rx,&mut pump));
    assert!(engine
        .tabs
        .iter()
        .find(|t| t.id == id)
        .unwrap()
        .blocker(engine.active)
        .is_some());
    // Apply real budget via the native command; visualization only changes policy.
    engine.energy_command(&json!({"action":"open"}));
    engine.energy_command(&json!({"action":"configure","budget":{"mode":"potato","cpu":25,"ram":1024,"discard":true}}));
    engine.sync_chrome();
    assert!(js_bool(
        &mut engine,
        id,
        "document.body.dataset.playerPotato==='true'",
        &rx,
        &mut pump
    ));
    engine.energy_command(&json!({"action":"close"}));
    engine.switch_tab(id);
    assert!(js_bool(&mut engine,id,"document.body.dataset.playerVisible==='true' && document.body.dataset.playerPotato==='true' && !document.getElementById('playerAudio').hasAttribute('src')",&rx,&mut pump));
    engine.close_tab(id);
    assert!(!engine.tabs.iter().any(|t| t.id == id));
    #[cfg(windows)]
    let exit = engine.browser_exit();
    drop(engine);
    #[cfg(windows)]
    assert!(exit.wait(Duration::from_secs(30), &mut pump));
}
#[test]
#[ignore = "requires native WebView2/WebKitGTK; metadata-only fixture, no playback"]
fn native_player_policy() {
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
                    .with_title("LOW player policy fixture")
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
    }
}
