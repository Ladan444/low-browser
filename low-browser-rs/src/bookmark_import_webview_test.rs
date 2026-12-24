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
        assert!(Instant::now() < deadline, "native bookmark UI timed out");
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

fn exercise(spawner: Box<dyn ChildSpawner>, root: &std::path::Path, mut pump: impl FnMut()) {
    let fixture = Fixture::new();
    let path = root.join("state.json");
    let mut store = Store::load_path(path.clone()).unwrap();
    store.set_homepage("low://settings");
    store.toggle_bookmark("Original", "https://fixture.invalid/existing");
    let (tx, rx) = mpsc::channel();
    let proxy = Arc::new(move |event| {
        let _ = tx.send(event);
    });
    let mut engine =
        Engine::with_store(spawner, "native import fixture".into(), proxy, store, root);
    engine.start(1100., 760.).unwrap();
    until(&mut engine, &rx, &mut pump, |e| {
        e.active_settings_document().is_some()
    });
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
    until(&mut engine, &rx, &mut pump, |e| e.bookmark_import.is_some());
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
    until(&mut engine, &rx, &mut pump, |e| e.bookmark_import.is_none());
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
    until(&mut engine, &rx, &mut pump, |e| {
        e.bookmark_import.as_ref().is_some_and(|p| p.request == 2)
    });
    let token = engine.bookmark_import.as_ref().unwrap().token.clone();
    post(
        &engine,
        json!({"cmd":"bookmarks-import-confirm","request":2,"token":token,"confirmed":true}),
    );
    until(&mut engine, &rx, &mut pump, |e| {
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
    until(&mut engine, &rx, &mut pump, |e| {
        e.zapret.verify(doc, 10, "YWJj") == Ok(true)
    });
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
    until(&mut engine, &rx, &mut pump, |e| {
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
    until(&mut engine, &rx, &mut pump, |e| {
        e.tabs.len() == before_tabs + 1
    });
    // Real local unpacked CSS-only extension. Exact loopback port limits
    // the style to this server; another listener on the same host is a
    // distinct origin. No arbitrary extension JS ever executes.
    engine.navigate_url("low://settings".into());
    until(&mut engine, &rx, &mut pump, |e| {
        e.active_settings_document().is_some()
    });
    let manifest=json!({"manifest_version":3,"name":"Native CSS fixture","version":"1.0","content_scripts":[{"matches":[format!("{}*",fixture.url)],"css":["fixture.css"]}]}).to_string();
    let css = "p{color:#090807!important;}";
    let enc_manifest = serde_json::to_string(&manifest).unwrap();
    let enc_css = serde_json::to_string(css).unwrap();
    engine
        .active_view()
        .unwrap()
        .evaluate_script(&format!(
            r#"
        (()=>{{const dt=new DataTransfer();
        dt.items.add(new File([{enc_manifest}],'manifest.json',{{type:'application/json'}}));
        dt.items.add(new File([{enc_css}],'fixture.css',{{type:'text/css'}}));
        const field=document.getElementById('lowCssFiles');
        field.files=dt.files;field.dispatchEvent(new Event('change',{{bubbles:true}}));}})()
    "#
        ))
        .unwrap();
    until(&mut engine, &rx, &mut pump, |e| {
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
    until(&mut engine, &rx, &mut pump, |e| {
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
    until(&mut engine, &rx, &mut pump, |e| {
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
    until(&mut engine, &rx, &mut pump, |e| {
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
    engine.navigate_url("low://settings".into());
    until(&mut engine, &rx, &mut pump, |e| {
        e.active_settings_document().is_some()
    });
    post(
        &engine,
        json!({"cmd":"css-extension-remove","confirmed":true}),
    );
    until(&mut engine, &rx, &mut pump, |e| {
        lock_store(&e.ctx.store).settings().css_extension.is_none()
    });
    assert!(Store::load_path(path)
        .unwrap()
        .settings()
        .css_extension
        .is_none());
    drain(&mut engine, &rx, &mut pump);
    engine.navigate_url(fixture.url.clone());
    until(&mut engine, &rx, &mut pump, |e| {
        e.active_tab().is_some_and(|t| !t.loading)
            && e.active_view().and_then(|v| v.url().ok()).as_deref() == Some(fixture.url.as_str())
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
            while gtk::events_pending() {
                gtk::main_iteration_do(false);
            }
            std::thread::sleep(Duration::from_millis(5));
        });
        window.close();
    }
}
