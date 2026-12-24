//! Native acceptance of the actual settings renderer, IPC routing and
//! transactional bookmark store. Only synthetic HTML and a loopback site.
use super::*;
use std::{
    io::{Read, Write},
    net::TcpListener,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

struct Fixture {
    url: String,
    stop: Arc<AtomicBool>,
    worker: Option<std::thread::JoinHandle<()>>,
}
impl Fixture {
    fn new() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let worker = std::thread::spawn(move || {
            while !flag.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                        let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
                        let mut buf = [0; 4096];
                        let _ = stream.read(&mut buf);
                        let body="<!doctype html><title>Synthetic ordinary site</title><p>Unprivileged fixture</p>";
                        let _=write!(stream,"HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",body.len(),body);
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5))
                    }
                    Err(e) => panic!("fixture {e}"),
                }
            }
        });
        Self {
            url,
            stop,
            worker: Some(worker),
        }
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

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
    stage: &str,
    condition: impl Fn(&Engine) -> bool,
) {
    eprintln!("[native bookmark/CSS] wait: {stage}");
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        tick(engine, rx, pump);
        if condition(engine) {
            return;
        }
        if Instant::now() >= deadline {
            eprintln!(
                "[native bookmark/CSS] {stage}: tab={:?}, settings_ready={}, pending_css={}",
                engine
                    .active_tab()
                    .map(|t| (t.instance, t.document, t.loading)),
                engine.active_settings_document().is_some(),
                engine.css_extension_pending.is_some()
            );
            if stage == "CSS preview received" && engine.active_settings_document().is_some() {
                let ui = evaluate_active(
                    engine,
                    rx,
                    pump,
                    r#"
                    ({ready:document.readyState, wrapper:typeof window.lowInternalSend,
                    field:!!document.getElementById('lowCssFiles'),
                    handler:typeof document.getElementById('lowCssFiles')?.onchange,
                    status:document.getElementById('lowCssStatus')?.textContent})
                "#,
                );
                eprintln!("[native bookmark/CSS] synthetic CSS UI: {ui}");
            }
            panic!("native bookmark/CSS UI timed out: {stage}");
        }
    }
}
fn drain(engine: &mut Engine, rx: &mpsc::Receiver<AppEvent>, pump: &mut impl FnMut()) {
    let deadline = Instant::now() + Duration::from_millis(750);
    while Instant::now() < deadline {
        tick(engine, rx, pump);
    }
}
fn post(engine: &Engine, msg: Value) {
    let json = msg.to_string();
    engine
        .active_view()
        .unwrap()
        .evaluate_script(&format!("if(window.lowInternalSend)window.lowInternalSend({json});else window.ipc.postMessage(JSON.stringify({json}))"))
        .unwrap();
}

fn evaluate_active(
    engine: &mut Engine,
    rx: &mpsc::Receiver<AppEvent>,
    pump: &mut impl FnMut(),
    script: &str,
) -> Value {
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
            return serde_json::from_str(&value).expect("native JSON callback");
        }
        assert!(
            Instant::now() < deadline,
            "native site evaluation timed out"
        );
    }
}

fn assert_settings_ready(
    engine: &mut Engine,
    rx: &mpsc::Receiver<AppEvent>,
    pump: &mut impl FnMut(),
    stage: &str,
) {
    // The Rust load event is necessary but does not by itself prove the
    // renderer's local settings script finished initializing.
    let ready = evaluate_active(
        engine,
        rx,
        pump,
        r#"
        ({complete:document.readyState==='complete',
          authenticated:typeof window.lowInternalSend==='function',
          css:typeof document.getElementById('lowCssFiles')?.onchange==='function',
          bookmark:!!document.getElementById('bookmarkFile'),
          datatransfer:typeof DataTransfer==='function'})
    "#,
    );
    assert_eq!(
        ready,
        json!({"complete":true,"authenticated":true,"css":true,"bookmark":true,"datatransfer":true}),
        "settings renderer not ready at {stage}"
    );
}

/// Read-only readiness probe for a particular Settings document. A WebKit
/// context can be destroyed between a native load event and JS evaluation,
/// producing an empty callback. Retry only this harmless probe, never the
/// actual action scripts or the strict evaluate_active assertions.
fn read_settings_readiness(
    engine: &mut Engine,
    rx: &mpsc::Receiver<AppEvent>,
    pump: &mut impl FnMut(),
    generation: (u64, u64),
    script: &str,
    deadline: Instant,
) -> Option<Value> {
    let (tx, result) = mpsc::channel();
    engine
        .active_view()
        .unwrap()
        .evaluate_script_with_callback(script, move |value| {
            let _ = tx.send(value);
        })
        .unwrap();
    loop {
        tick(engine, rx, pump);
        if engine.active_settings_document() != Some(generation) {
            // A newer document invalidates this read-only result.
            return None;
        }
        match result.try_recv() {
            Ok(value) if value.trim().is_empty() => return None,
            Ok(value) => {
                return Some(
                    serde_json::from_str(&value).expect("native Settings readiness JSON callback"),
                )
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                panic!("native Settings readiness callback disconnected")
            }
            Err(mpsc::TryRecvError::Empty) => (),
        }
        assert!(
            Instant::now() < deadline,
            "native Settings readiness callback timed out"
        );
    }
}

fn wait_settings_renderer_ready(
    engine: &mut Engine,
    rx: &mpsc::Receiver<AppEvent>,
    pump: &mut impl FnMut(),
    instance: u64,
    min_document: u64,
    stage: &str,
) {
    let expected = serde_json::to_string(&view_url("low://settings")).unwrap();
    let script = format!(
        r#"(() => {{
        return {{settings:location.href==={expected}||location.href==={expected}+'/',
          complete:document.readyState==='complete',
          authenticated:typeof window.lowInternalSend==='function',
          css:typeof document.getElementById('lowCssFiles')?.onchange==='function',
          bookmark:!!document.getElementById('bookmarkFile'),
          datatransfer:typeof DataTransfer==='function',
          homeMedia:!!document.getElementById('home-media-editor'),
          backgroundReset:!!document.getElementById('home-background-reset'),
          gifReset:!!document.getElementById('home-animation-reset'),
          navigation:!!document.getElementById('settingsSection')&&!!document.querySelector('[data-settings-target="import"]')&&!!document.querySelector('[data-settings-panel="import"]'),
          selection:[...document.querySelectorAll('[data-settings-target][aria-current="page"]')].length===1
        }};
    }})()"#
    );
    let expected_dom = json!({"settings":true,"complete":true,"authenticated":true,
        "css":true,"bookmark":true,"datatransfer":true,"homeMedia":true,
        "backgroundReset":true,"gifReset":true,"navigation":true,"selection":true});
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut last = Value::Null;
    eprintln!("[native bookmark/CSS] wait: Settings renderer ready after {stage}");
    loop {
        tick(engine, rx, pump);
        if let Some(generation) = engine
            .active_settings_document()
            .filter(|(id, doc)| *id == instance && *doc >= min_document)
        {
            if let Some(dom) =
                read_settings_readiness(engine, rx, pump, generation, &script, deadline)
            {
                if dom == expected_dom {
                    return;
                }
                last = dom;
            }
        }
        assert!(
            Instant::now() < deadline,
            "native Settings renderer did not become ready after {stage}: {last}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn choose_settings_section(
    engine: &mut Engine,
    rx: &mpsc::Receiver<AppEvent>,
    pump: &mut impl FnMut(),
    id: &str,
) {
    let id_json = serde_json::to_string(id).unwrap();
    let snapshot = evaluate_active(
        engine,
        rx,
        pump,
        &format!(
            r#"(() => {{
      const id={id_json}, button=document.querySelector('[data-settings-target="'+id+'"]');
      const mobile=document.getElementById('settingsSection');
      if(getComputedStyle(mobile.parentElement).display==='none') button.click();
      else {{ mobile.value=id; mobile.dispatchEvent(new Event('change',{{bubbles:true}})); }}
      const visible=[...document.querySelectorAll('[data-settings-panel]')].filter(p=>!p.hidden&&getComputedStyle(p).display!=='none');
      const current=[...document.querySelectorAll('[data-settings-target][aria-current="page"]')];
      return {{visible:visible.map(p=>p.dataset.settingsPanel),current:current.map(p=>p.dataset.settingsTarget),selected:mobile.value,overflow:document.documentElement.scrollWidth>document.documentElement.clientWidth+1}};
    }})()"#
        ),
    );
    assert_eq!(
        snapshot,
        json!({"visible":[id],"current":[id],"selected":id,"overflow":false}),
        "settings category {id}"
    );
}

fn assert_settings_layout(
    engine: &mut Engine,
    rx: &mpsc::Receiver<AppEvent>,
    pump: &mut impl FnMut(),
) {
    const SECTIONS: [&str; 10] = [
        "profiles",
        "appearance",
        "home",
        "passwords",
        "import",
        "privacy",
        "extensions",
        "energy",
        "flowseal",
        "about",
    ];
    for width in [320., 390., 760., 1440.] {
        engine.layout(width, 760.);
        drain(engine, rx, pump);
        let actual = evaluate_active(engine, rx, pump, "window.innerWidth")
            .as_f64()
            .unwrap();
        assert!(
            (actual - width).abs() <= 24.,
            "requested settings viewport {width}, actual {actual}"
        );
        for id in SECTIONS {
            choose_settings_section(engine, rx, pump, id);
        }
    }
    engine.layout(1100., 760.);
    drain(engine, rx, pump);
    choose_settings_section(engine, rx, pump, "appearance");
    let document = engine.active_tab().unwrap().document;
    // Exercise the real persistent theme mutation, which reloads trusted
    // internal pages. Navigation must stay on the selected category.
    let clicked = evaluate_active(
        engine,
        rx,
        pump,
        r#"(() => {const button=[...document.querySelectorAll('#settings-appearance button')].find(b=>b.textContent==='Светлая');button.click();return true;})()"#,
    );
    assert_eq!(clicked, Value::Bool(true));
    until(engine, rx, pump, "settings theme reload", |e| {
        e.active_settings_document()
            .is_some_and(|(_, doc)| doc > document)
            && lock_store(&e.ctx.store).settings().effective_theme() == Theme::Light
    });
    assert_settings_ready(engine, rx, pump, "settings theme reload");
    let restored = evaluate_active(
        engine,
        rx,
        pump,
        r#"({theme:document.documentElement.dataset.theme,active:document.querySelector('[data-settings-panel]:not([hidden])')?.dataset.settingsPanel})"#,
    );
    assert_eq!(
        restored,
        json!({"theme":"light","active":"appearance"}),
        "section and theme survive reload"
    );
    choose_settings_section(engine, rx, pump, "import");
}

fn bookmark_bar_native_state(
    engine: &mut Engine,
    rx: &mpsc::Receiver<AppEvent>,
    pump: &mut impl FnMut(),
) -> Value {
    let (tx, result) = mpsc::channel();
    engine.chrome.as_ref().unwrap().evaluate_script_with_callback(
        r#"({hidden:document.getElementById('bookmarkBar').hidden,links:[...document.querySelectorAll('#bookmarkLinks button')].map(b=>b.textContent),height:document.getElementById('bookmarkBar').getBoundingClientRect().height})"#,
        move |value| {let _ = tx.send(value);},
    ).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        tick(engine, rx, pump);
        if let Ok(value) = result.try_recv() {
            return serde_json::from_str(&value).expect("native bookmark bar JSON");
        }
        assert!(
            Instant::now() < deadline,
            "native bookmark bar DOM callback timed out"
        );
    }
}

fn assert_bookmark_bar(
    engine: &mut Engine,
    rx: &mpsc::Receiver<AppEvent>,
    pump: &mut impl FnMut(),
    path: &std::path::Path,
) {
    choose_settings_section(engine, rx, pump, "appearance");
    assert_eq!(
        bookmark_bar_native_state(engine, rx, pump),
        json!({"hidden":true,"links":[],"height":0})
    );
    let original_bounds = engine.page_bounds(1100., 760.);
    // Synthetic UI click still exercises the real authenticated Settings message.
    let toggle = "document.getElementById('bookmark-bar-setting').click();true";
    assert_eq!(evaluate_active(engine, rx, pump, toggle), Value::Bool(true));
    until(engine, rx, pump, "bookmark bar persisted on", |e| {
        lock_store(&e.ctx.store).settings().bookmark_bar
    });
    drain(engine, rx, pump);
    assert_eq!(
        bookmark_bar_native_state(engine, rx, pump),
        json!({"hidden":false,"links":["Original"],"height":34})
    );
    let bar_bounds = engine.page_bounds(1100., 760.);
    let before = original_bounds.position.to_logical::<f64>(1.);
    let after = bar_bounds.position.to_logical::<f64>(1.);
    assert_eq!(after.y - before.y, BOOKMARK_BAR);
    assert_eq!(engine.active_tab().unwrap().bounds, Some(bar_bounds));
    assert!(
        Store::load_path(path.to_path_buf())
            .unwrap()
            .settings()
            .bookmark_bar
    );
    use crate::ipc_policy::Source;
    for source in [
        Source::Chrome,
        Source::Untrusted,
        Source::Home,
        Source::Bookmarks,
        Source::History,
        Source::Internal,
        Source::Shortcut,
    ] {
        engine.handle_ipc(r#"{"cmd":"set-bookmark-bar","value":false}"#, source);
        assert!(lock_store(&engine.ctx.store).settings().bookmark_bar);
    }
    let original = engine.active_tab().unwrap().url.clone();
    engine.handle_ipc(
        r#"{"cmd":"open-bookmark-bar","value":"https://invalid.example/not-saved"}"#,
        Source::Chrome,
    );
    assert_eq!(engine.active_tab().unwrap().url, original);
    assert_eq!(evaluate_active(engine, rx, pump, toggle), Value::Bool(true));
    until(engine, rx, pump, "bookmark bar persisted off", |e| {
        !lock_store(&e.ctx.store).settings().bookmark_bar
    });
    drain(engine, rx, pump);
    assert_eq!(
        bookmark_bar_native_state(engine, rx, pump),
        json!({"hidden":true,"links":[],"height":0})
    );
    assert_eq!(engine.active_tab().unwrap().bounds, Some(original_bounds));
    assert!(
        !Store::load_path(path.to_path_buf())
            .unwrap()
            .settings()
            .bookmark_bar
    );
    assert_eq!(lock_store(&engine.ctx.store).bookmarks().len(), 1);
}

fn assert_home_clock(
    engine: &mut Engine,
    rx: &mpsc::Receiver<AppEvent>,
    pump: &mut impl FnMut(),
    path: &std::path::Path,
) {
    choose_settings_section(engine, rx, pump, "home");
    assert_eq!(
        evaluate_active(
            engine,
            rx,
            pump,
            "document.getElementById('home-clock-setting').checked"
        ),
        Value::Bool(false)
    );
    let toggle = "document.getElementById('home-clock-setting').click();true";
    assert_eq!(evaluate_active(engine, rx, pump, toggle), Value::Bool(true));
    until(engine, rx, pump, "home clock persisted on", |e| {
        lock_store(&e.ctx.store).settings().home_clock
    });
    assert!(
        Store::load_path(path.to_path_buf())
            .unwrap()
            .settings()
            .home_clock
    );
    use crate::ipc_policy::Source;
    for source in [
        Source::Chrome,
        Source::Untrusted,
        Source::Home,
        Source::Bookmarks,
        Source::History,
        Source::Internal,
        Source::Shortcut,
    ] {
        engine.handle_ipc(r#"{"cmd":"set-home-clock","value":false}"#, source);
        assert!(lock_store(&engine.ctx.store).settings().home_clock);
    }
    let settings_id = engine.active;
    let home = engine.spawn_tab("low://home", 1100., 760.).unwrap();
    until(engine, rx, pump, "clock home loaded", |e| {
        e.active_tab().is_some_and(|t| t.id == home && !t.loading)
    });
    drain(engine, rx, pump);
    assert_eq!(
        evaluate_active(
            engine,
            rx,
            pump,
            r#"(() => {const e=document.getElementById('home-clock');return !!e&&!e.hidden&&/^\d{2}:\d{2}$/.test(document.getElementById('home-clock-time').textContent)&&/^\d{4}-\d{2}-\d{2}$/.test(document.getElementById('home-clock-date').getAttribute('datetime'))&&typeof window.lowHomeClockPolicy==='function';})()"#
        ),
        Value::Bool(true)
    );
    // Settings is not the active source while ordinary home content is shown.
    engine.handle_ipc(
        r#"{"cmd":"set-home-clock","value":false}"#,
        Source::Settings,
    );
    assert!(lock_store(&engine.ctx.store).settings().home_clock);
    engine.switch_tab(settings_id);
    until(engine, rx, pump, "settings after clock home", |e| {
        e.active_settings_document().is_some()
    });
    choose_settings_section(engine, rx, pump, "home");
    let previous_document = engine.tabs.iter().find(|t| t.id == home).unwrap().document;
    assert_eq!(evaluate_active(engine, rx, pump, toggle), Value::Bool(true));
    until(engine, rx, pump, "home clock persisted off", |e| {
        !lock_store(&e.ctx.store).settings().home_clock
    });
    assert!(
        !Store::load_path(path.to_path_buf())
            .unwrap()
            .settings()
            .home_clock
    );
    engine.switch_tab(home);
    until(engine, rx, pump, "home after disabling clock", |e| {
        e.active_tab()
            .is_some_and(|t| t.id == home && !t.loading && t.document > previous_document)
    });
    drain(engine, rx, pump);
    assert_eq!(evaluate_active(engine,rx,pump,"!document.getElementById('home-clock') && typeof window.lowHomeClockPolicy==='undefined'"),Value::Bool(true));
    engine.close_tab(home);
    until(
        engine,
        rx,
        pump,
        "settings restored after clock test",
        |e| e.active_settings_document().is_some(),
    );
}

fn assert_home_media(
    engine: &mut Engine,
    rx: &mpsc::Receiver<AppEvent>,
    pump: &mut impl FnMut(),
    path: &std::path::Path,
) {
    // All files are generated synthetic fixtures, no actual user media.
    let ascii = lock_store(&engine.ctx.store).settings().ascii_art.clone();
    let original_power = lock_store(&engine.ctx.store).settings().power;
    let send_chrome = |engine: &Engine, msg: Value| {
        let quoted = serde_json::to_string(&msg.to_string()).unwrap();
        engine
            .chrome
            .as_ref()
            .unwrap()
            .evaluate_script(&format!("window.ipc.postMessage({quoted})"))
            .unwrap();
    };

    post(
        engine,
        json!({"cmd":"set-home-background-color","value":"#446688","confirmed":false}),
    );
    drain(engine, rx, pump);
    assert!(lock_store(&engine.ctx.store)
        .settings()
        .home_backdrop
        .is_none());
    let (instance, doc) = engine.active_settings_document().unwrap();
    wait_settings_renderer_ready(
        engine,
        rx,
        pump,
        instance,
        doc,
        "initial home media settings",
    );
    post(
        engine,
        json!({"cmd":"set-home-background-image","value":crate::home_media::synthetic_png_fixture(),"confirmed":true}),
    );
    until(engine, rx, pump, "native local background saved", |e| {
        e.active_settings_document()
            .is_some_and(|(id, new)| id == instance && new >= doc.saturating_add(2))
            && lock_store(&e.ctx.store).settings().home_backdrop.is_some()
    });
    wait_settings_renderer_ready(
        engine,
        rx,
        pump,
        instance,
        doc.saturating_add(2),
        "native local background saved",
    );
    let (instance, doc) = engine.active_settings_document().unwrap();
    post(
        engine,
        json!({"cmd":"set-home-animation","value":crate::home_media::synthetic_gif_fixture(),"confirmed":true}),
    );
    until(engine, rx, pump, "native local GIF saved", |e| {
        e.active_settings_document()
            .is_some_and(|(id, new)| id == instance && new >= doc.saturating_add(2))
            && lock_store(&e.ctx.store).settings().home_animation.is_some()
    });
    wait_settings_renderer_ready(
        engine,
        rx,
        pump,
        instance,
        doc.saturating_add(2),
        "native local GIF saved",
    );
    let persisted = Store::load_path(path.to_path_buf()).unwrap();
    assert!(persisted.settings().home_backdrop.is_some());
    assert_eq!(
        persisted
            .settings()
            .home_animation
            .as_ref()
            .unwrap()
            .frame_count(),
        4
    );
    assert_eq!(persisted.settings().ascii_art, ascii);

    // Force Normal explicitly for this isolated fixture. The native document
    // starts static until an active-home authorization is signaled.
    assert!(lock_store(&engine.ctx.store).set_power(crate::energy::Budget::default()));
    let (settings_instance, settings_document) = engine.active_settings_document().unwrap();
    post(engine, json!({"cmd":"open","value":"low://home"}));
    // navigate_url changes tab.url and can observe the new native URL before
    // WebKitGTK has replaced the settings DOM. Require the Started/Finished
    // generation pair from this same WebView, not an old document's cache.
    until(
        engine,
        rx,
        pump,
        "active native home media (new document)",
        |e| {
            e.active_tab().is_some_and(|t| {
                t.instance == settings_instance
                    && t.document >= settings_document.saturating_add(2)
                    && !t.loading
                    && t.url == "low://home"
                    && t.home_motion == Some((t.document, true))
            })
        },
    );
    // The native event is not itself proof of a populated DOM. Poll the
    // exact expected renderer, including the authenticated home location
    // and installed motion handler. A persistently wrong page still fails,
    // with diagnostic booleans only (never file/image data or a full URL).
    let expected = serde_json::to_string(&view_url("low://home")).unwrap();
    let probe = format!(
        r#"(() => {{
        return {{home:location.href==={expected}||location.href==={expected}+'/',
          complete:document.readyState==='complete',
          backdrop:!!document.body?.classList.contains('home-custom-backdrop'),
          gif:!!document.getElementById('home-animated-frame'),
          ascii:!!document.querySelector('.ascii-portal'),
          motion:typeof window.lowHomeMotion==='function'}};
    }})()"#
    );
    let expected_dom =
        json!({"home":true,"complete":true,"backdrop":true,"gif":true,"ascii":false,"motion":true});
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let dom = evaluate_active(engine, rx, pump, &probe);
        if dom == expected_dom {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "native home media DOM did not become ready: {dom}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(evaluate_active(engine,rx,pump,
        "document.body.classList.contains('home-custom-backdrop') && !!document.getElementById('home-animated-frame') && !document.querySelector('.ascii-portal')"),
        Value::Bool(true));
    send_chrome(engine, json!({"cmd":"energy","action":"open"}));
    until(
        engine,
        rx,
        pump,
        "home animation paused by native overlay",
        |e| {
            e.panel
                && e.active_tab()
                    .is_some_and(|t| t.home_motion == Some((t.document, false)))
        },
    );
    send_chrome(
        engine,
        json!({"cmd":"energy","action":"configure","budget":{"mode":"potato","cpu":25,"ram":1024,"discard":false}}),
    );
    until(engine, rx, pump, "native Full Potato configured", |e| {
        lock_store(&e.ctx.store).settings().power.mode == crate::energy::Mode::Potato
    });
    send_chrome(engine, json!({"cmd":"energy","action":"close"}));
    until(
        engine,
        rx,
        pump,
        "native home remains static in Full Potato",
        |e| {
            !e.panel
                && e.active_tab()
                    .is_some_and(|t| t.home_motion == Some((t.document, false)))
        },
    );
    drain(engine, rx, pump);
    assert_eq!(evaluate_active(engine,rx,pump,
        "document.getElementById('home-animated-frame').src === 'data:image/png;base64,'+JSON.parse(document.getElementById('home-animation-data').textContent)[0][0]"),
        Value::Bool(true));

    // Restore the existing profile budget and the ASCII portal before the
    // original bookmark/CSS test continues.
    send_chrome(engine, json!({"cmd":"energy","action":"open"}));
    until(
        engine,
        rx,
        pump,
        "open power for fixture restoration",
        |e| e.panel,
    );
    send_chrome(
        engine,
        json!({"cmd":"energy","action":"configure","budget":original_power}),
    );
    until(engine, rx, pump, "restore fixture power budget", |e| {
        lock_store(&e.ctx.store).settings().power == original_power
    });
    send_chrome(engine, json!({"cmd":"energy","action":"close"}));
    until(engine, rx, pump, "close restored power panel", |e| !e.panel);
    let (home_instance, home_document) = engine
        .active_tab()
        .map(|t| (t.instance, t.document))
        .unwrap();
    post(engine, json!({"cmd":"open","value":"low://settings"}));
    until(
        engine,
        rx,
        pump,
        "return to settings after home media",
        |e| {
            e.active_settings_document().is_some_and(|(id, doc)| {
                id == home_instance && doc >= home_document.saturating_add(2)
            })
        },
    );
    wait_settings_renderer_ready(
        engine,
        rx,
        pump,
        home_instance,
        home_document.saturating_add(2),
        "return from home",
    );
    let (instance, doc) = engine.active_settings_document().unwrap();
    post(
        engine,
        json!({"cmd":"reset-home-animation","value":"","confirmed":true}),
    );
    until(engine, rx, pump, "local GIF reset", |e| {
        e.active_settings_document()
            .is_some_and(|(id, new)| id == instance && new >= doc.saturating_add(2))
            && lock_store(&e.ctx.store).settings().home_animation.is_none()
    });
    wait_settings_renderer_ready(
        engine,
        rx,
        pump,
        instance,
        doc.saturating_add(2),
        "local GIF reset",
    );
    let (instance, doc) = engine.active_settings_document().unwrap();
    post(
        engine,
        json!({"cmd":"reset-home-background","value":"","confirmed":true}),
    );
    until(engine, rx, pump, "local background reset", |e| {
        e.active_settings_document()
            .is_some_and(|(id, new)| id == instance && new >= doc.saturating_add(2))
            && lock_store(&e.ctx.store).settings().home_backdrop.is_none()
    });
    wait_settings_renderer_ready(
        engine,
        rx,
        pump,
        instance,
        doc.saturating_add(2),
        "local background reset",
    );
    assert_eq!(lock_store(&engine.ctx.store).settings().ascii_art, ascii);
    choose_settings_section(engine, rx, pump, "import");
}

fn exercise(spawner: Box<dyn ChildSpawner>, root: &std::path::Path, mut pump: impl FnMut()) {
    let fixture = Fixture::new();
    let path = root.join("state.json");
    // The published v0.0.6 schema, not a snapshot manufactured by the new
    // version. Synthetic data only: existing profile can open unchanged.
    let legacy = include_bytes!("../tools/fixtures/v0.0.6-synthetic-state.json");
    std::fs::write(&path, legacy).unwrap();
    let store = Store::load_path(path.clone()).unwrap();
    assert_eq!(std::fs::read(&path).unwrap().as_slice(), legacy);
    assert_eq!(store.settings().effective_theme(), Theme::Custom);
    assert_eq!(store.settings().search, "brave");
    assert!(!store.settings().block_ads);
    assert!(store.settings().custom_palette.is_some());
    assert!(store.settings().ascii_art.is_some());
    assert_eq!(store.bookmarks().len(), 1);
    assert_eq!(store.bookmarks()[0].title, "Original");
    let old_palette = store.settings().custom_palette.clone();
    let old_ascii = store.settings().ascii_art.clone();
    let (tx, rx) = mpsc::channel();
    let proxy = Arc::new(move |event| {
        let _ = tx.send(event);
    });
    let mut engine =
        Engine::with_store(spawner, "native import fixture".into(), proxy, store, root);
    engine.start(1100., 760.).unwrap();
    until(&mut engine, &rx, &mut pump, "initial settings load", |e| {
        e.active_settings_document().is_some()
    });
    assert_settings_ready(&mut engine, &rx, &mut pump, "initial settings");
    // Native modal API must be available. The trusted-click submit/keyboard
    // path is covered in the actual renderer; do not spawn another profile.
    choose_settings_section(&mut engine, &rx, &mut pump, "profiles");
    assert_eq!(
        evaluate_active(
            &mut engine,
            &rx,
            &mut pump,
            r#"(() => {const dialog=document.getElementById('profile-create-dialog');if(!dialog||typeof dialog.showModal!=='function')return false;dialog.showModal();const open=dialog.open;dialog.close();return open&&!dialog.open;})()"#
        ),
        Value::Bool(true),
        "native local-profile dialog support"
    );
    assert_bookmark_bar(&mut engine, &rx, &mut pump, &path);
    assert_home_clock(&mut engine, &rx, &mut pump, &path);
    assert_settings_layout(&mut engine, &rx, &mut pump);
    // The real theme change has saved v0.0.7 state but must preserve every
    // unrelated value and the pre-existing v0.0.6 bookmark.
    {
        let saved = Store::load_path(path.clone()).unwrap();
        assert_eq!(saved.settings().effective_theme(), Theme::Light);
        assert_eq!(saved.settings().custom_palette, old_palette);
        assert_eq!(saved.settings().ascii_art, old_ascii);
        assert_eq!(saved.settings().search, "brave");
        assert!(!saved.settings().block_ads);
        assert_eq!(saved.settings().homepage, "low://settings");
        assert_eq!(saved.bookmarks().len(), 1);
        assert_eq!(saved.bookmarks()[0].title, "Original");
    }
    assert_home_media(&mut engine, &rx, &mut pump, &path);
    let html = r#"<!DOCTYPE NETSCAPE-Bookmark-file-1><DL><p>
        <DT><A HREF="https://fixture.invalid/existing">Overwriting is forbidden</A>
        <DT><A HREF="https://fixture.invalid/new">New &amp; useful</A>
        <DT><A HREF="javascript:alert(1)">Unsafe</A>
        </DL><p>"#;
    let encoded = serde_json::to_string(html).unwrap();
    // Feed the actual settings file handler (a synthetic File only). The JS
    // calls its real native preview IPC; it never loads this HTML as a page.
    engine.active_view().unwrap().evaluate_script(&format!(r#"
        (()=>{{const dt=new DataTransfer();dt.items.add(new File([{encoded}],'synthetic-bookmarks.html',{{type:'text/html'}}));
        const field=document.getElementById('bookmarkFile');field.files=dt.files;field.dispatchEvent(new Event('change',{{bubbles:true}}));}})()
    "#)).unwrap();
    until(
        &mut engine,
        &rx,
        &mut pump,
        "bookmark preview received",
        |e| e.bookmark_import.is_some(),
    );
    let plan = engine.bookmark_import.as_ref().unwrap();
    assert_eq!(plan.plan.additions.len(), 1);
    assert_eq!(plan.plan.duplicates, 1);
    assert_eq!(plan.plan.skipped, 1);
    let request = plan.request;
    let token = plan.token.clone();
    assert_eq!(
        lock_store(&engine.ctx.store).bookmarks().len(),
        1,
        "preview must not write"
    );
    post(&engine, json!({"cmd":"bookmarks-import-cancel"}));
    until(&mut engine, &rx, &mut pump, "bookmark cancellation", |e| {
        e.bookmark_import.is_none()
    });
    post(
        &engine,
        json!({"cmd":"bookmarks-import-confirm","request":request,"token":token,"confirmed":true}),
    );
    drain(&mut engine, &rx, &mut pump);
    assert_eq!(
        lock_store(&engine.ctx.store).bookmarks().len(),
        1,
        "cancelled token cannot write"
    );
    // Confirm only a fresh preview through the actual native settings IPC.
    post(
        &engine,
        json!({"cmd":"bookmarks-import-preview","request":2,"value":html}),
    );
    until(
        &mut engine,
        &rx,
        &mut pump,
        "second bookmark preview",
        |e| e.bookmark_import.as_ref().is_some_and(|p| p.request == 2),
    );
    let token = engine.bookmark_import.as_ref().unwrap().token.clone();
    post(
        &engine,
        json!({"cmd":"bookmarks-import-confirm","request":2,"token":token,"confirmed":true}),
    );
    until(&mut engine, &rx, &mut pump, "bookmark commit", |e| {
        lock_store(&e.ctx.store).bookmarks().len() == 2
    });
    assert_eq!(
        Store::load_path(path.clone()).unwrap().bookmarks()[0].title,
        "Original"
    );
    assert_eq!(
        Store::load_path(path.clone()).unwrap().bookmarks()[1].title,
        "New & useful"
    );
    // Real settings IPC, using injected synthetic metadata rather than any network call.
    choose_settings_section(&mut engine, &rx, &mut pump, "flowseal");
    engine.zapret_check_fixture = Some(crate::zapret_info::fixture_release());
    // Reject unauthenticated raw messages even from a settings document.
    engine.active_view().unwrap().evaluate_script(r#"window.ipc.postMessage(JSON.stringify({cmd:'zapret-check',request:9,confirmed:true}))"#).unwrap();
    drain(&mut engine, &rx, &mut pump);
    assert!(engine.zapret_check_fixture.is_some());
    engine.active_view().unwrap().evaluate_script(
        "window.lowZapretMetadata=data=>{document.body.dataset.zapretVersion=data.release?.version||'error'};window.lowZapretVerify=data=>{document.body.dataset.zapretMatch=String(data.matches)}"
    ).unwrap();
    post(
        &engine,
        json!({"cmd":"zapret-check","request":10,"confirmed":false}),
    );
    drain(&mut engine, &rx, &mut pump);
    assert!(engine.zapret_check_fixture.is_some());
    post(
        &engine,
        json!({"cmd":"zapret-check","request":10,"confirmed":true}),
    );
    let doc = engine.active_settings_document().unwrap();
    until(
        &mut engine,
        &rx,
        &mut pump,
        "Flowseal synthetic metadata verification",
        |e| e.zapret.verify(doc, 10, "YWJj") == Ok(true),
    );
    post(
        &engine,
        json!({"cmd":"zapret-verify","request":10,"confirmed":true,"archive":"YWJj"}),
    );
    drain(&mut engine, &rx, &mut pump);
    let (result_send, result_recv) = mpsc::channel();
    engine.active_view().unwrap().evaluate_script_with_callback(
        "document.body.dataset.zapretVersion==='2.0.0' && document.body.dataset.zapretMatch==='true'",
        move |value| {let _=result_send.send(value);}
    ).unwrap();
    let matched;
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        tick(&mut engine, &rx, &mut pump);
        if let Ok(value) = result_recv.try_recv() {
            matched = serde_json::from_str::<bool>(&value).unwrap_or(false);
            break;
        }
        assert!(
            Instant::now() < deadline,
            "Zapret settings result timed out"
        );
    }
    assert!(matched, "native Zapret settings bridge failed");
    engine.zapret.fixture_reset_cooldown();
    engine.zapret_check_fixture = Some(crate::zapret_info::fixture_release());
    // A real ordinary page cannot call privileged import or vault commands,
    // even with a token previously returned to a settings document.
    engine.navigate_url(fixture.url.clone());
    until(&mut engine, &rx, &mut pump, "ordinary site load", |e| {
        e.active_tab().is_some_and(|t| !t.loading)
            && e.active_view().and_then(|v| v.url().ok()).as_deref() == Some(fixture.url.as_str())
    });
    post(
        &engine,
        json!({"cmd":"bookmarks-import-preview","request":3,"value":html}),
    );
    post(
        &engine,
        json!({"cmd":"bookmarks-import-confirm","request":2,"token":token,"confirmed":true}),
    );
    post(&engine, json!({"cmd":"vault","action":"open"}));
    let before_tabs = engine.tabs.len();
    let before_url = engine.active_view().unwrap().url().unwrap();
    let before_settings = lock_store(&engine.ctx.store).settings().clone();
    for message in [
        json!({"cmd":"clear-history"}),
        json!({"cmd":"clear-bookmarks"}),
        json!({"cmd":"clear-browsing-data"}),
        json!({"cmd":"set-homepage","value":"https://attacker.invalid/"}),
        json!({"cmd":"set-block-ads","value":false}),
        json!({"cmd":"set-search","value":"brave"}),
        json!({"cmd":"new-tab"}),
        json!({"cmd":"close-tab"}),
        json!({"cmd":"home"}),
        json!({"cmd":"open","value":"/exit"}),
        json!({"cmd":"open","value":"low://settings"}),
        json!({"cmd":"toggle-bookmark"}),
        // A forged legacy shortcut cannot impersonate an OS accelerator.
        json!({"cmd":"focus-address","shortcut":true}),
    ] {
        post(&engine, message);
    }
    engine.active_view().unwrap().evaluate_script(
        "window.dispatchEvent(new KeyboardEvent('keydown',{altKey:true,key:'w',bubbles:true}));"
    ).unwrap();
    post(
        &engine,
        json!({"cmd":"zapret-check","request":11,"confirmed":true}),
    );
    post(
        &engine,
        json!({"cmd":"zapret-verify","request":10,"confirmed":true,"archive":"YWJj"}),
    );
    drain(&mut engine, &rx, &mut pump);
    assert!(engine.bookmark_import.is_none());
    assert!(engine.vault.is_none());
    assert!(
        engine.zapret_check_fixture.is_some(),
        "ordinary site reached the network check"
    );
    assert!(
        engine.zapret.verify(doc, 10, "YWJj").is_err(),
        "navigation did not invalidate verification"
    );
    assert_eq!(Store::load_path(path.clone()).unwrap().bookmarks().len(), 2);
    assert_eq!(engine.tabs.len(), before_tabs);
    assert_eq!(engine.active_view().unwrap().url().unwrap(), before_url);
    let store = lock_store(&engine.ctx.store);
    assert_eq!(store.settings().homepage, before_settings.homepage);
    assert_eq!(store.settings().block_ads, before_settings.block_ads);
    assert_eq!(store.settings().search, before_settings.search);
    assert!(!store.history().is_empty());
    drop(store);
    // Browser-native callback path operates with a typed event, not web JSON.
    let id = engine.active_tab().unwrap().instance;
    engine.handle_event(AppEvent::Shortcut(id, crate::ipc_policy::Shortcut::NewTab));
    until(
        &mut engine,
        &rx,
        &mut pump,
        "native new-tab shortcut",
        |e| {
            e.tabs.len() == before_tabs + 1
                && e.active_tab()
                    .is_some_and(|t| t.instance != id && !t.loading && t.document >= 2)
                && e.active_view()
                    .and_then(|v| v.url().ok())
                    .is_some_and(|u| u.trim_end_matches('/') == view_url("low://home"))
        },
    );
    // Real local unpacked CSS-only extension. Exact loopback port limits
    // the style to this server; another listener on the same host is a
    // distinct origin. No arbitrary extension JS ever executes.
    assert_eq!(
        evaluate_active(
            &mut engine,
            &rx,
            &mut pump,
            r#"(() => {const greeting=document.getElementById('home-greeting'),signature=document.getElementById('home-dev-signature');return !!greeting&&greeting.textContent.startsWith('Доб')&&!!signature&&!signature.hidden&&signature.textContent.startsWith('LOW / DEV');})()"#
        ),
        Value::Bool(true),
        "native local greeting and genuine-bookmark signature"
    );
    let home_document = engine.active_tab().unwrap().document;
    engine.navigate_url("low://settings".into());
    until(&mut engine, &rx, &mut pump, "settings for CSS", |e| {
        e.active_settings_document()
            .is_some_and(|(_, doc)| doc > home_document)
    });
    assert_settings_ready(&mut engine, &rx, &mut pump, "settings for CSS");
    choose_settings_section(&mut engine, &rx, &mut pump, "extensions");
    let manifest=json!({"manifest_version":3,"name":"Native CSS fixture","version":"1.0","content_scripts":[{"matches":[format!("{}*",fixture.url)],"css":["fixture.css"]}]}).to_string();
    let css = "p{color:#090807!important;}";
    let enc_manifest = serde_json::to_string(&manifest).unwrap();
    let enc_css = serde_json::to_string(css).unwrap();
    let transferred = evaluate_active(
        &mut engine,
        &rx,
        &mut pump,
        &format!(
            r#"
        (()=>{{const dt=new DataTransfer();
        dt.items.add(new File([{enc_manifest}],'manifest.json',{{type:'application/json'}}));
        dt.items.add(new File([{enc_css}],'fixture.css',{{type:'text/css'}}));
        const field=document.getElementById('lowCssFiles');
        field.files=dt.files;const count=field.files.length;
        field.dispatchEvent(new Event('change',{{bubbles:true}}));return count;}})()
    "#
        ),
    );
    assert_eq!(transferred, json!(2), "synthetic CSS multiselect transfer");
    until(&mut engine, &rx, &mut pump, "CSS preview received", |e| {
        e.css_extension_pending.is_some()
    });
    assert!(
        lock_store(&engine.ctx.store)
            .settings()
            .css_extension
            .is_none(),
        "preview only"
    );
    let plan = engine.css_extension_pending.as_ref().unwrap();
    let token = plan.token.clone();
    let request = plan.request;
    post(
        &engine,
        json!({"cmd":"css-extension-confirm","request":request,"token":token,"confirmed":true}),
    );
    until(&mut engine, &rx, &mut pump, "CSS install commit", |e| {
        lock_store(&e.ctx.store).settings().css_extension.is_some()
    });
    assert!(Store::load_path(path.clone())
        .unwrap()
        .settings()
        .css_extension
        .is_some());
    drain(&mut engine, &rx, &mut pump);
    assert_eq!(
        evaluate_active(
            &mut engine,
            &rx,
            &mut pump,
            "document.querySelector('style[data-low-css-extension]')===null"
        ),
        Value::Bool(true)
    );
    engine.navigate_url(fixture.url.clone());
    until(&mut engine, &rx, &mut pump, "matching site load", |e| {
        e.active_tab().is_some_and(|t| !t.loading)
            && e.active_view().and_then(|v| v.url().ok()).as_deref() == Some(fixture.url.as_str())
    });
    drain(&mut engine, &rx, &mut pump);
    assert_eq!(
        evaluate_active(
            &mut engine,
            &rx,
            &mut pump,
            "getComputedStyle(document.querySelector('p')).color === 'rgb(9, 8, 7)'"
        ),
        Value::Bool(true)
    );
    // Ordinary web content cannot change extension settings.
    post(
        &engine,
        json!({"cmd":"css-extension-remove","confirmed":true}),
    );
    drain(&mut engine, &rx, &mut pump);
    assert!(lock_store(&engine.ctx.store)
        .settings()
        .css_extension
        .is_some());
    let other = Fixture::new();
    engine.navigate_url(other.url.clone());
    until(&mut engine, &rx, &mut pump, "different origin load", |e| {
        e.active_tab().is_some_and(|t| !t.loading)
            && e.active_view().and_then(|v| v.url().ok()).as_deref() == Some(other.url.as_str())
    });
    drain(&mut engine, &rx, &mut pump);
    assert_eq!(
        evaluate_active(
            &mut engine,
            &rx,
            &mut pump,
            "document.querySelector('style[data-low-css-extension]')===null"
        ),
        Value::Bool(true)
    );
    let other_document = engine.active_tab().unwrap().document;
    engine.navigate_url("low://settings".into());
    until(
        &mut engine,
        &rx,
        &mut pump,
        "settings for CSS removal",
        |e| {
            e.active_settings_document()
                .is_some_and(|(_, doc)| doc > other_document)
        },
    );
    assert_settings_ready(&mut engine, &rx, &mut pump, "settings for CSS removal");
    choose_settings_section(&mut engine, &rx, &mut pump, "extensions");
    post(
        &engine,
        json!({"cmd":"css-extension-remove","confirmed":true}),
    );
    until(&mut engine, &rx, &mut pump, "CSS remove commit", |e| {
        lock_store(&e.ctx.store).settings().css_extension.is_none()
    });
    assert!(Store::load_path(path)
        .unwrap()
        .settings()
        .css_extension
        .is_none());
    drain(&mut engine, &rx, &mut pump);
    engine.navigate_url(fixture.url.clone());
    until(
        &mut engine,
        &rx,
        &mut pump,
        "matching site after removal",
        |e| {
            e.active_tab().is_some_and(|t| !t.loading)
                && e.active_view().and_then(|v| v.url().ok()).as_deref()
                    == Some(fixture.url.as_str())
        },
    );
    drain(&mut engine, &rx, &mut pump);
    assert_eq!(
        evaluate_active(
            &mut engine,
            &rx,
            &mut pump,
            "document.querySelector('style[data-low-css-extension]')===null"
        ),
        Value::Bool(true)
    );
    #[cfg(windows)]
    let exit = engine.browser_exit();
    drop(engine);
    #[cfg(windows)]
    assert!(
        exit.wait(Duration::from_secs(30), &mut pump),
        "native fixture normal shutdown"
    );
}

#[test]
#[ignore = "requires native WebView2/WebKitGTK desktop; all data is synthetic"]
fn native_bookmark_import_ui() {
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
                    .with_title("LOW bookmark import fixture")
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
    }
}
