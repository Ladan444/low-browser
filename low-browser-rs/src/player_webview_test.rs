//! Native routing, declared foreground policy and muted digital silence decoder acceptance. No audible signal, user files, or external media.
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
    phase: &str,
    check: impl Fn(&Engine) -> bool,
) {
    eprintln!("player fixture: wait {phase}");
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        tick(engine, rx, pump);
        if check(engine) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "native player timed out: {phase}"
        );
    }
}
fn js_bool(
    engine: &mut Engine,
    id: u64,
    phase: &str,
    script: &str,
    rx: &mpsc::Receiver<AppEvent>,
    pump: &mut impl FnMut(),
) -> bool {
    eprintln!("player fixture: native JS probe {phase}");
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
            "native player callback timed out: {phase}"
        );
    }
}
#[cfg(target_os = "linux")]
fn pump_gtk_for_shutdown(duration: Duration) {
    let deadline = Instant::now() + duration;
    while Instant::now() < deadline {
        for _ in 0..64 {
            if Instant::now() >= deadline || !gtk::events_pending() {
                break;
            }
            gtk::main_iteration_do(false);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Test-only redacted numeric/boolean diagnostics. Never log the File name,
/// Blob URL, profile path, or audio bytes. WebView engines can asynchronously
/// deliver visibility and media events when a child view becomes hidden.
fn media_snapshot(
    engine: &mut Engine,
    id: u64,
    rx: &mpsc::Receiver<AppEvent>,
    pump: &mut impl FnMut(),
) -> Value {
    let (send, recv) = mpsc::channel();
    let script = r#"JSON.stringify((()=>{const a=document.getElementById('playerAudio');return {visible:document.body.dataset.playerVisible??null,potato:document.body.dataset.playerPotato??null,documentHidden:document.hidden,paused:a?.paused??null,muted:a?.muted??null,volume:a?.volume??null,currentTime:a?.currentTime??null,duration:a?.duration??null,readyState:a?.readyState??null,seeking:a?.seeking??null,ended:a?.ended??null,localBlob:a?.src.startsWith('blob:')??false,errorCode:a?.error?.code??null}})())"#;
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
            let response: Value =
                serde_json::from_str(&value).expect("native media diagnostic JSON");
            // Some bridges return the JSON.stringify result as a quoted JSON string.
            return match response {
                Value::String(raw) => serde_json::from_str(&raw).expect("native diagnostic object"),
                object => object,
            };
        }
        assert!(
            Instant::now() < deadline,
            "native media diagnostic callback timed out"
        );
    }
}

/// Foreground-only gate: expected visibility, pause state, muted local source,
/// and zero volume must agree after bounded native event delivery. Historical
/// strict hidden-continuation experiment is reproducible at faea33d; it failed
/// on both native engines, and is not reported as a successful test here.
fn wait_foreground_policy(
    engine: &mut Engine,
    id: u64,
    phase: &str,
    visible: bool,
    potato: bool,
    paused: bool,
    rx: &mpsc::Receiver<AppEvent>,
    pump: &mut impl FnMut(),
) -> Result<Value, String> {
    let deadline = Instant::now() + Duration::from_secs(3);
    let expected_visible = if visible { "true" } else { "false" };
    let expected_potato = if potato { "true" } else { "false" };
    let before = media_snapshot(engine, id, rx, pump);
    eprintln!("silent WAV PCM: {phase} first native state {before}");
    let mut state = before.clone();
    loop {
        if state["visible"].as_str() == Some(expected_visible)
            && state["potato"].as_str() == Some(expected_potato)
            && state["paused"] == paused
            && state["muted"] == true
            && state["localBlob"] == true
            && state["volume"].as_f64() == Some(0.0)
            && state["ended"] == false
            && state["errorCode"].is_null()
        {
            eprintln!("silent WAV PCM: {phase} foreground policy gate passed: {state}");
            return Ok(state);
        }
        if Instant::now() >= deadline {
            return Err(format!("native foreground-only playback policy not established: {phase}; initial={before}, final={state}"));
        }
        std::thread::sleep(Duration::from_millis(100));
        state = media_snapshot(engine, id, rx, pump);
    }
}

fn assert_paused_time(
    engine: &mut Engine,
    id: u64,
    phase: &str,
    previous: f64,
    rx: &mpsc::Receiver<AppEvent>,
    pump: &mut impl FnMut(),
) -> Result<(), String> {
    pump_for(engine, rx, pump, Duration::from_millis(450));
    let state = media_snapshot(engine, id, rx, pump);
    if state["paused"] != true
        || state["muted"] != true
        || state["localBlob"] != true
        || !state["currentTime"]
            .as_f64()
            .is_some_and(|t| (t - previous).abs() < 0.15)
    {
        return Err(format!(
            "native foreground-only pause/source/clock changed: {phase}; state={state}"
        ));
    }
    Ok(())
}

/// Poll real native media state, not promises returned by the test callback.
fn js_wait(
    engine: &mut Engine,
    id: u64,
    phase: &str,
    script: &str,
    rx: &mpsc::Receiver<AppEvent>,
    pump: &mut impl FnMut(),
) {
    let deadline = Instant::now() + Duration::from_secs(25);
    loop {
        if js_bool(engine, id, phase, script, rx, pump) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "native silent PCM timeout: {phase}"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}
fn pump_for(
    engine: &mut Engine,
    rx: &mpsc::Receiver<AppEvent>,
    pump: &mut impl FnMut(),
    duration: Duration,
) {
    let deadline = Instant::now() + duration;
    while Instant::now() < deadline {
        tick(engine, rx, pump);
        std::thread::sleep(Duration::from_millis(10));
    }
}
fn evaluate_player(engine: &Engine, id: u64, script: &str) {
    engine
        .tabs
        .iter()
        .find(|t| t.id == id)
        .unwrap()
        .view
        .as_ref()
        .unwrap()
        .evaluate_script(script)
        .unwrap();
}

/// Test actual decoder/media clock with a digitally silent synthetic container.
/// No OS picker automation, no audible signal, no user media, no external traffic.
fn exercise_silent_codec(
    engine: &mut Engine,
    id: u64,
    root: &std::path::Path,
    rx: &mpsc::Receiver<AppEvent>,
    pump: &mut impl FnMut(),
) -> Result<(), String> {
    use std::{
        io::{Read, Write},
        net::TcpListener,
        sync::atomic::AtomicBool,
    };
    let prior = lock_store(&engine.ctx.store).settings().clone();
    assert!(js_bool(
        engine,
        id,
        "controlled File selection (no autoplay)",
        "window.__lowSilentPlayerFixture.select()",
        rx,
        pump
    ));
    js_wait(
        engine,
        id,
        "actual WAV metadata",
        r#"(()=>{const a=document.getElementById('playerAudio');return a.src.startsWith('blob:')&&a.paused&&a.muted&&a.volume===0&&a.readyState>=1&&Math.abs(a.duration-30)<0.25&&!a.error})()"#,
        rx,
        pump,
    );
    eprintln!(
        "silent WAV PCM: native decoder metadata duration ~30s, source local Blob, paused, muted"
    );
    evaluate_player(engine, id, "window.__lowSilentPlayerFixture.play()");
    js_wait(
        engine,
        id,
        "actual playback clock",
        r#"(()=>{const a=document.getElementById('playerAudio');return !a.paused&&a.muted&&a.volume===0&&a.currentTime>0.25&&!a.error})()"#,
        rx,
        pump,
    );
    eprintln!("silent WAV PCM: explicit play and advancing actual media element clock");
    evaluate_player(engine, id, "window.__lowSilentPlayerFixture.pause()");
    js_wait(
        engine,
        id,
        "pause",
        "document.getElementById('playerAudio').paused",
        rx,
        pump,
    );
    evaluate_player(
        engine,
        id,
        "window.__lowSilentPausedAt=document.getElementById('playerAudio').currentTime",
    );
    pump_for(engine, rx, pump, Duration::from_millis(450));
    assert!(js_bool(engine,id,"paused decoder clock stable", "Math.abs(document.getElementById('playerAudio').currentTime-window.__lowSilentPausedAt)<0.15",rx,pump));
    evaluate_player(engine, id, "window.__lowSilentPlayerFixture.seek(250)");
    js_wait(
        engine,
        id,
        "seek while paused",
        r#"(()=>{const a=document.getElementById('playerAudio');return a.paused&&!a.seeking&&Math.abs(a.currentTime-7.5)<0.3})()"#,
        rx,
        pump,
    );
    evaluate_player(engine, id, "window.__lowSilentPlayerFixture.play()");
    js_wait(
        engine,
        id,
        "resume after seek",
        r#"(()=>{const a=document.getElementById('playerAudio');return !a.paused&&a.currentTime>7.7&&a.muted&&a.volume===0})()"#,
        rx,
        pump,
    );
    eprintln!("silent WAV PCM: paused clock, seek and resume verified");

    // A real native CSP check, loopback only. No listener connection is allowed.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let origin = format!("http://{}/", listener.local_addr().unwrap());
    evaluate_player(engine,id,&format!("window.__lowSilentCspBlocked=false;fetch({}).then(()=>{{}},()=>{{window.__lowSilentCspBlocked=true}})",serde_json::to_string(&origin).unwrap()));
    js_wait(
        engine,
        id,
        "CSP rejects network connection",
        "window.__lowSilentCspBlocked===true",
        rx,
        pump,
    );
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock,
        "player attempted a loopback connection despite connect-src none"
    );
    eprintln!(
        "silent WAV PCM: player CSP blocked a synthetic loopback request before any connection"
    );

    // Open a second player tab in the disposable profile; its state is empty.
    eprintln!(
        "silent WAV PCM: state before background transition {}",
        media_snapshot(engine, id, rx, pump)
    );
    evaluate_player(
        engine,
        id,
        "window.__lowSilentOriginalSrc=document.getElementById('playerAudio').src",
    );
    let second = engine.spawn_tab("low://player", 1100., 760.).unwrap();
    engine.sync_chrome();
    until(engine, rx, pump, "second empty player tab", |e| {
        e.active_tab().is_some_and(|t| t.id == second && !t.loading)
    });
    js_wait(engine,second,"second player has no source","document.getElementById('playerAudio')?.paused===true&&!document.getElementById('playerAudio').hasAttribute('src')&&document.getElementById('playerPlay').disabled",rx,pump);
    assert!(engine
        .tabs
        .iter()
        .find(|t| t.id == id)
        .unwrap()
        .blocker(engine.active)
        .is_some());
    let hidden = wait_foreground_policy(
        engine,
        id,
        "background pauses player",
        false,
        false,
        true,
        rx,
        pump,
    )?;
    let hidden_time = hidden["currentTime"]
        .as_f64()
        .ok_or("hidden media clock missing")?;
    if !js_bool(
        engine,
        id,
        "foreground-only status and source",
        r#"document.getElementById('playerStatus').textContent.includes('только в активной вкладке')&&document.getElementById('playerPlay').disabled&&document.getElementById('playerAudio').src===window.__lowSilentOriginalSrc"#,
        rx,
        pump,
    ) {
        return Err("hidden foreground-only status or source identity failed".into());
    }
    // Even the explicit test-only handler cannot play while the player is hidden.
    evaluate_player(engine, id, "window.__lowSilentPlayerFixture.play()");
    assert_paused_time(
        engine,
        id,
        "hidden Play rejected and stable clock",
        hidden_time,
        rx,
        pump,
    )?;
    // Full Potato changes visualization policy only while visible. Hidden player
    // is already deliberately paused and its selected source remains alive.
    engine.energy_command(&json!({"action":"open"}));
    engine.energy_command(&json!({"action":"configure","budget":{"mode":"potato","cpu":25,"ram":1024,"discard":true}}));
    engine.sync_chrome();
    wait_foreground_policy(
        engine,
        id,
        "Potato background remains paused",
        false,
        true,
        true,
        rx,
        pump,
    )?;
    engine.energy_command(&json!({"action":"close"}));
    engine.close_tab(second);
    engine.switch_tab(id);
    wait_foreground_policy(
        engine,
        id,
        "same source restored paused with Full Potato",
        true,
        true,
        true,
        rx,
        pump,
    )?;
    if !js_bool(
        engine,
        id,
        "foreground manual resume prompt",
        r#"document.getElementById('playerStatus').textContent.includes('продолжить с сохранённой позиции')&&!document.getElementById('playerPlay').disabled&&document.getElementById('playerAudio').src===window.__lowSilentOriginalSrc"#,
        rx,
        pump,
    ) {
        return Err("restored source or manual resume prompt missing".into());
    }
    assert_paused_time(
        engine,
        id,
        "no automatic resume after return",
        hidden_time,
        rx,
        pump,
    )?;
    evaluate_player(engine, id, "window.__lowSilentPlayerFixture.play()");
    wait_foreground_policy(
        engine,
        id,
        "manual foreground resume under Full Potato",
        true,
        true,
        false,
        rx,
        pump,
    )?;
    let threshold = hidden_time + 0.2;
    js_wait(engine,id,"foreground Full Potato clock advancing",&format!("!document.getElementById('playerAudio').paused&&document.getElementById('playerAudio').muted&&document.getElementById('playerAudio').volume===0&&document.getElementById('playerAudio').currentTime>{threshold}"),rx,pump);
    // Actual energy overlay is another native hide; returning must not restart.
    engine.energy_command(&json!({"action":"open"}));
    engine.sync_chrome();
    let overlay = wait_foreground_policy(
        engine,
        id,
        "energy overlay pauses visible player",
        false,
        true,
        true,
        rx,
        pump,
    )?;
    let overlay_time = overlay["currentTime"]
        .as_f64()
        .ok_or("overlay media clock missing")?;
    engine.energy_command(&json!({"action":"close"}));
    engine.sync_chrome();
    wait_foreground_policy(
        engine,
        id,
        "energy overlay closed still paused",
        true,
        true,
        true,
        rx,
        pump,
    )?;
    assert_paused_time(
        engine,
        id,
        "energy overlay no auto-resume",
        overlay_time,
        rx,
        pump,
    )?;
    evaluate_player(engine, id, "window.__lowSilentPlayerFixture.play()");
    wait_foreground_policy(
        engine,
        id,
        "manual resume after energy overlay",
        true,
        true,
        false,
        rx,
        pump,
    )?;
    let threshold = overlay_time + 0.2;
    js_wait(engine,id,"foreground resumed clock advances",&format!("!document.getElementById('playerAudio').paused&&document.getElementById('playerAudio').currentTime>{threshold}"),rx,pump);
    eprintln!("silent WAV PCM: independent player tabs, background/overlay pause and stable clock, source preservation, no auto-resume, explicit foreground resume under Full Potato verified");

    // Stop/clear must revoke the real Blob and reset the production element.
    evaluate_player(engine, id, "window.__lowSilentPlayerFixture.stop()");
    js_wait(engine,id,"stop resets actual clock", "document.getElementById('playerAudio').paused&&Math.abs(document.getElementById('playerAudio').currentTime)<0.2",rx,pump);
    evaluate_player(engine, id, "window.__lowSilentPlayerFixture.clear()");
    js_wait(engine,id,"clear releases actual Blob", "!document.getElementById('playerAudio').hasAttribute('src')&&document.getElementById('playerPlay').disabled&&window.__lowSilentPlayerFixture.revocationCount()===1",rx,pump);

    // Serve one explicitly navigated ordinary loopback site (synthetic HTML only).
    struct LoopbackGuard {
        stop: Arc<AtomicBool>,
        worker: Option<std::thread::JoinHandle<()>>,
    }
    impl Drop for LoopbackGuard {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
            if let Some(worker) = self.worker.take() {
                let _ = worker.join();
            }
        }
    }
    let done = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&done);
    let worker = std::thread::spawn(move || {
        while !flag.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
                    let _ = stream.set_write_timeout(Some(Duration::from_secs(1)));
                    let mut request = [0; 4096];
                    let _ = stream.read(&mut request);
                    let body="<!doctype html><meta charset=utf-8><title>Synthetic ordinary player test</title><p>Unprivileged local fixture</p>";
                    let _=write!(stream,"HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",body.len(),body);
                }
                Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(10))
                }
                Err(err) => panic!("synthetic loopback fixture: {err}"),
            }
        }
    });
    let loopback = LoopbackGuard {
        stop: done,
        worker: Some(worker),
    };
    let ordinary = engine.spawn_tab(&origin, 1100., 760.).unwrap();
    engine.sync_chrome();
    until(engine, rx, pump, "ordinary loopback page", |e| {
        e.active_tab().is_some_and(|t| {
            t.id == ordinary && !t.loading && t.title.contains("Synthetic ordinary player test")
        })
    });
    assert!(js_bool(engine,ordinary,"ordinary site has no local player test or authenticated page bridge", "typeof window.__lowSilentPlayerFixture==='undefined'&&typeof window.lowInternalSend==='undefined'&&document.getElementById('playerAudio')===null",rx,pump));
    evaluate_player(engine,ordinary,"window.ipc?.postMessage(JSON.stringify({cmd:'set-theme',value:'light'}));window.ipc?.postMessage(JSON.stringify({cmd:'player-play'}))");
    pump_for(engine, rx, pump, Duration::from_millis(250));
    let store = lock_store(&engine.ctx.store);
    assert_eq!(store.settings().theme, prior.theme);
    assert_eq!(store.settings().search, prior.search);
    assert_eq!(store.settings().homepage, prior.homepage);
    assert_eq!(store.settings().block_ads, prior.block_ads);
    assert!(store
        .bookmarks()
        .iter()
        .any(|b| b.title == "Synthetic codec bookmark"
            && b.url == "https://fixture.invalid/bookmark"));
    assert!(store
        .history()
        .iter()
        .all(|h| !h.url.starts_with("blob:") && !h.title.contains("synthetic-silent-pcm.wav")));
    drop(store);
    let persisted = std::fs::read_to_string(root.join("state.json")).unwrap();
    assert!(!persisted.contains("synthetic-silent-pcm.wav") && !persisted.contains("blob:"));
    engine.close_tab(ordinary);
    engine.switch_tab(id);
    drop(loopback);
    eprintln!("silent WAV PCM: ordinary site IPC denied and no local filename/Blob persisted in profile or history");

    // Re-select and close the tab during active muted decoding. No output device is tested.
    assert!(js_bool(
        engine,
        id,
        "re-select local silent fixture",
        "window.__lowSilentPlayerFixture.select()",
        rx,
        pump
    ));
    js_wait(
        engine,
        id,
        "reselected actual metadata",
        "document.getElementById('playerAudio').readyState>=1",
        rx,
        pump,
    );
    evaluate_player(engine, id, "window.__lowSilentPlayerFixture.play()");
    js_wait(engine,id,"active muted media before close","!document.getElementById('playerAudio').paused&&document.getElementById('playerAudio').muted&&document.getElementById('playerAudio').currentTime>0.15",rx,pump);
    engine.close_tab(id);
    assert!(!engine.tabs.iter().any(|t| t.id == id));
    eprintln!("PASS: actual native silent PCM WAV decode, muted foreground clock, seek/pause/resume/stop/Blob clear, background/overlay pause, preserved source/time, no auto-resume, explicit foreground resume, isolation, Full Potato and active tab close. No OS picker or audible output proof.");
    Ok(())
}

fn exercise(
    spawner: Box<dyn ChildSpawner>,
    root: &std::path::Path,
    silent_codec: bool,
    mut pump: impl FnMut(),
) -> Result<(), String> {
    eprintln!("player fixture: construct disposable engine");
    let mut store = Store::load_path(root.join("state.json")).unwrap();
    store.set_homepage("low://player");
    if silent_codec {
        store.toggle_bookmark(
            "Synthetic codec bookmark",
            "https://fixture.invalid/bookmark",
        );
    }
    let (tx, rx) = mpsc::channel();
    let proxy = Arc::new(move |event| {
        let _ = tx.send(event);
    });
    let mut engine =
        Engine::with_store(spawner, "native player fixture".into(), proxy, store, root);
    eprintln!("player fixture: start native engine");
    engine.start(1100., 760.).unwrap();
    until(
        &mut engine,
        &rx,
        &mut pump,
        "initial player document",
        |e| {
            e.active_tab().is_some_and(|t| {
                !t.loading
                    && t.view
                        .as_ref()
                        .and_then(|v| v.url().ok())
                        .is_some_and(|url| pages::is_player_url(&url))
            })
        },
    );
    let id = engine.active;
    assert!(js_bool(&mut engine,id,"initial metadata-only UI","document.getElementById('playerFile')?.type==='file' && document.getElementById('playerPlay').disabled && !document.getElementById('playerAudio').hasAttribute('src') && document.body.dataset.playerVisible==='true'",&rx,&mut pump));
    let codec_result = if silent_codec {
        let result = exercise_silent_codec(&mut engine, id, root, &rx, &mut pump);
        if let Err(failure) = &result {
            eprintln!("silent WAV PCM: foreground gate FAILED; explicit fixture cleanup before reporting failure: {failure}");
            // Avoid unwinding through a live hidden GStreamer media pipeline.
            // Never play or unmute on the failure path; close only our fixture.
            if engine.panel {
                engine.energy_command(&json!({"action":"close"}));
            }
            if engine.tabs.iter().any(|t| t.id == id) {
                engine.switch_tab(id);
                if let Some(view) = engine
                    .tabs
                    .iter()
                    .find(|t| t.id == id)
                    .and_then(|t| t.view.as_ref())
                {
                    let _=view.evaluate_script("window.__lowSilentPlayerFixture?.stop();window.__lowSilentPlayerFixture?.clear()");
                }
                pump_for(&mut engine, &rx, &mut pump, Duration::from_millis(500));
                engine.close_tab(id);
            }
        }
        result
    } else {
        // Synthetic UI cannot invoke privileged commands; the player uses existing open-only policy.
        eprintln!("player fixture: privileged command rejection and background tab");
        let before = lock_store(&engine.ctx.store).settings().clone();
        engine
            .active_view()
            .unwrap()
            .evaluate_script("window.lowInternalSend?.({cmd:'set-theme',value:'light'})")
            .unwrap();
        engine.spawn_tab("low://home", 1100., 760.).unwrap();
        engine.sync_chrome();
        until(
            &mut engine,
            &rx,
            &mut pump,
            "background player after opening home",
            |e| e.active != id && e.active_tab().is_some_and(|t| !t.loading),
        );
        assert_eq!(lock_store(&engine.ctx.store).settings().theme, before.theme);
        assert!(js_bool(&mut engine,id,"hidden player policy","document.body.dataset.playerVisible==='false' && document.getElementById('playerAudio').paused",&rx,&mut pump));
        assert!(engine
            .tabs
            .iter()
            .find(|t| t.id == id)
            .unwrap()
            .blocker(engine.active)
            .is_some());
        // Apply real budget via the native command; visualization only changes policy.
        eprintln!("player fixture: configure Full Potato via native energy command");
        engine.energy_command(&json!({"action":"open"}));
        engine.energy_command(&json!({"action":"configure","budget":{"mode":"potato","cpu":25,"ram":1024,"discard":true}}));
        engine.sync_chrome();
        assert!(js_bool(
            &mut engine,
            id,
            "Full Potato policy",
            "document.body.dataset.playerPotato==='true'",
            &rx,
            &mut pump
        ));
        eprintln!("player fixture: restore player after energy panel");
        engine.energy_command(&json!({"action":"close"}));
        engine.switch_tab(id);
        assert!(js_bool(&mut engine,id,"restored player policy","document.body.dataset.playerVisible==='true' && document.body.dataset.playerPotato==='true' && !document.getElementById('playerAudio').hasAttribute('src')",&rx,&mut pump));
        eprintln!("player fixture: close player tab");
        engine.close_tab(id);
        assert!(!engine.tabs.iter().any(|t| t.id == id));
        Ok(())
    };
    #[cfg(windows)]
    let exit = engine.browser_exit();
    #[cfg(target_os = "linux")]
    {
        eprintln!("player fixture: stop owned native telemetry meter");
        engine.linux_meter = None;
        engine.linux_epoch = engine.linux_epoch.wrapping_add(1);
    }
    eprintln!("player fixture: drop native engine");
    drop(engine);
    eprintln!("player fixture: native engine dropped");
    #[cfg(windows)]
    {
        eprintln!("player fixture: wait for normal WebView2 process exit");
        assert!(exit.wait(Duration::from_secs(30), &mut pump));
    }
    #[cfg(target_os = "linux")]
    {
        // WebKitGTK emits asynchronous teardown events after the last view
        // and context are dropped. Preserve the main-context drain used by
        // the profile fixture, rather than immediately destroying test state.
        eprintln!("player fixture: pump native WebKit teardown");
        pump_gtk_for_shutdown(Duration::from_secs(2));
        eprintln!("player fixture: native WebKit teardown pump complete");
    }
    drop(rx);
    eprintln!("player fixture: exercise completed");
    codec_result
}
#[test]
#[ignore = "requires native WebView2/WebKitGTK; metadata-only fixture, no playback"]
fn native_player_policy() {
    run_native_player(false);
}

#[test]
#[ignore = "requires native WebView2/WebKitGTK; test-only silent PCM, muted, no audible output"]
fn native_player_silent_codec() {
    run_native_player(true);
}

fn run_native_player(silent_codec: bool) {
    // The test-only hook is disabled again even on a failed assertion.
    struct ResetFixture;
    impl Drop for ResetFixture {
        fn drop(&mut self) {
            pages::enable_player_silent_fixture(false);
        }
    }
    pages::enable_player_silent_fixture(silent_codec);
    let _reset = ResetFixture;
    eprintln!("player fixture: create disposable profile directory");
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
                    .with_visible(silent_codec),
            )
            .unwrap();
        std::fs::create_dir_all(root.path().join("native/sites")).unwrap();
        std::fs::create_dir_all(root.path().join("native/chrome")).unwrap();
        let spawner = crate::backend_winit::test_spawner(window, root.path().join("native"));
        let result = exercise(spawner, root.path(), silent_codec, || {
            let _ = events.pump_events(Some(Duration::from_millis(10)), |_, _| {});
        });
        result.unwrap_or_else(|failure| panic!("{failure}"));
    }
    #[cfg(target_os = "linux")]
    {
        use gtk::prelude::*;
        eprintln!("player fixture: GTK init");
        gtk::init().unwrap();
        eprintln!("player fixture: construct GTK window");
        let window = gtk::Window::new(gtk::WindowType::Toplevel);
        let fixed = gtk::Fixed::new();
        window.add(&fixed);
        window.show_all();
        let spawner = crate::backend_linux::test_spawner(fixed, root.path().join("native"));
        let result = exercise(spawner, root.path(), silent_codec, || {
            for _ in 0..64 {
                if !gtk::events_pending() {
                    break;
                }
                gtk::main_iteration_do(false);
            }
            std::thread::sleep(Duration::from_millis(5));
        });
        eprintln!("player fixture: close GTK window");
        window.close();
        pump_gtk_for_shutdown(Duration::from_millis(500));
        eprintln!("player fixture: drop GTK window wrapper");
        drop(window);
        pump_gtk_for_shutdown(Duration::from_millis(500));
        eprintln!("player fixture: remove disposable native profile directory");
        root.close()
            .expect("native player temporary profile cleanup");
        eprintln!("player fixture: all explicit teardown complete");
        result.unwrap_or_else(|failure| panic!("{failure}"));
    }
}
