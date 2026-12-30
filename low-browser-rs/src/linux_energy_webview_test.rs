//! Native acceptance for Linux energy. The measurement is real; pressure
//! samples used to exercise policy are deliberately synthetic, so the test
//! never has to consume excessive memory or modify OS process priorities.
use super::*;
use crate::energy::Mode;
use crate::ipc_policy::Source;
use crate::linux_meter::Reading;
use gtk::prelude::*;
use std::{
    io::{Read, Write},
    net::TcpListener,
    sync::{atomic::AtomicUsize, mpsc},
    time::{Duration, Instant},
};
use wry::WebViewExtUnix;

// Read complete headers rather than treating one TCP read as one request.
// A total deadline and size bound prevent an idle/fragmented connection from
// blocking the fixture or its worker join indefinitely.
fn read_headers(
    mut read: impl FnMut(&mut [u8], Duration) -> std::io::Result<usize>,
) -> Option<String> {
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut buffer = Vec::with_capacity(4096);
    let mut chunk = [0u8; 1024];
    loop {
        let remaining = deadline.checked_duration_since(Instant::now())?;
        if remaining.is_zero() {
            return None;
        }
        let n = read(&mut chunk, remaining).ok()?;
        if n == 0 {
            return None;
        }
        buffer.extend_from_slice(&chunk[..n]);
        if buffer.len() > 16 * 1024 {
            return None;
        }
        if let Some(end) = buffer.windows(4).position(|w| w == b"\r\n\r\n") {
            return String::from_utf8(buffer[..end].to_vec()).ok();
        }
    }
}

#[test]
fn energy_fixture_waits_for_complete_fragmented_headers() {
    let mut bytes = &b"GET /form HTTP/1.1\r\nHost: fixture\r\n\r\n"[..];
    let headers = read_headers(|buf, _| bytes.read(&mut buf[..3])).unwrap();
    assert!(headers.starts_with("GET /form HTTP/1.1\r\n"));
    let mut incomplete = &b"GET /form HTTP/1.1\r\n"[..];
    assert!(read_headers(|buf, _| incomplete.read(buf)).is_none());
    let oversized = vec![b'x'; 16 * 1024 + 1];
    let mut bytes = oversized.as_slice();
    assert!(read_headers(|buf, _| bytes.read(buf)).is_none());
}

struct Fixture {
    root: String,
    stop: Arc<AtomicBool>,
    accepted: Arc<AtomicUsize>,
    worker: Option<std::thread::JoinHandle<()>>,
}
impl Fixture {
    fn new() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let root = format!("http://{}", listener.local_addr().unwrap());
        listener.set_nonblocking(true).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let accepted = Arc::new(AtomicUsize::new(0));
        let accepted_in_worker = accepted.clone();
        let worker = std::thread::spawn(move || {
            while !flag.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        accepted_in_worker.fetch_add(1, Ordering::Relaxed);
                        if stream
                            .set_write_timeout(Some(Duration::from_secs(2)))
                            .is_err()
                        {
                            continue;
                        }
                        let Some(request) = read_headers(|buf, remaining| {
                            stream.set_read_timeout(Some(remaining))?;
                            stream.read(buf)
                        }) else {
                            continue;
                        };
                        let path = request
                            .lines()
                            .next()
                            .and_then(|line| line.split_whitespace().nth(1))
                            .unwrap_or("/");
                        let content = match path {
                            "/form" => "<form><input value='fixture'></form>",
                            "/frame" => "<iframe src='about:blank'></iframe>",
                            "/media" => "<video></video>",
                            "/script" => "<p>Dynamic fixture</p><script>void 0</script>",
                            "/handler" => "<p onclick='void 0'>Handler fixture</p>",
                            _ => "<p>Plain synthetic article</p>",
                        };
                        let body=format!("<!doctype html><meta charset=utf-8><title>Energy fixture</title>{content}");
                        let _=write!(stream,"HTTP/1.1 200 OK\r\nCache-Control: no-store\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",body.len(),body);
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5))
                    }
                    Err(_) => return,
                }
            }
        });
        Self {
            root,
            stop,
            accepted,
            worker: Some(worker),
        }
    }
    fn url(&self, path: &str) -> String {
        format!("{}{}", self.root, path)
    }

    fn shutdown(&mut self) -> Result<(), &'static str> {
        self.stop.store(true, Ordering::Release);
        let Some(worker) = self.worker.take() else {
            return Ok(());
        };
        let deadline = Instant::now() + Duration::from_secs(5);
        while !worker.is_finished() {
            if Instant::now() >= deadline {
                // The caller must fail the test, not wait indefinitely in a
                // destructor or treat a detached worker as successful cleanup.
                return Err("loopback worker failed to finish before shutdown deadline");
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        worker.join().map_err(|_| "loopback worker panicked")
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        // Explicit shutdown is required in the success path. Only provide
        // bounded cleanup during early failures, without panicking twice.
        if let Err(error) = self.shutdown() {
            if std::thread::panicking() {
                eprintln!("energy fixture: shutdown during failure: {error}");
            } else {
                panic!("energy fixture: {error}");
            }
        }
    }
}

#[test]
fn energy_fixture_shutdown_joins_worker_with_incomplete_request() {
    let mut fixture = Fixture::new();
    let mut stream =
        std::net::TcpStream::connect(fixture.root.trim_start_matches("http://")).unwrap();
    stream
        .write_all(b"GET /form HTTP/1.1\r\nHost: fixture\r\n")
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    while fixture.accepted.load(Ordering::Relaxed) == 0 {
        assert!(
            Instant::now() < deadline,
            "loopback worker never accepted fixture connection"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    // Leave the actual request incomplete and the connection open. Read
    // timeout releases the worker; shutdown must successfully join it.
    let started = Instant::now();
    fixture.shutdown().unwrap();
    assert!(started.elapsed() < Duration::from_secs(5));
    fixture.shutdown().unwrap();
    drop(stream);
}

fn pump_native_shutdown(duration: Duration) {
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

// Diagnostics only: direct children of our test process, with no names or
// command lines. Missing/racing proc entries mean "unknown", not zero.
fn direct_child_count() -> Option<usize> {
    let mut children = std::collections::HashSet::new();
    for (i, task) in std::fs::read_dir("/proc/self/task").ok()?.enumerate() {
        if i >= 4096 {
            return None;
        }
        let raw = std::fs::read_to_string(task.ok()?.path().join("children")).ok()?;
        for pid in raw.split_whitespace() {
            children.insert(pid.parse::<u32>().ok()?);
        }
    }
    Some(children.len())
}
fn tick(engine: &mut Engine, rx: &mpsc::Receiver<AppEvent>) {
    // Continuous GTK/WebKit events or channel traffic must not starve the
    // outer deadline checks. Leave queued events for the next tick.
    for _ in 0..64 {
        if !gtk::events_pending() {
            break;
        }
        gtk::main_iteration_do(false);
    }
    for event in rx.try_iter().take(128) {
        let _ = engine.handle_event(event);
    }
    std::thread::sleep(Duration::from_millis(5));
}
fn until(
    engine: &mut Engine,
    rx: &mpsc::Receiver<AppEvent>,
    phase: &str,
    condition: impl Fn(&Engine) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(25);
    loop {
        tick(engine, rx);
        if condition(engine) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "native Linux energy fixture timed out: {phase}"
        );
    }
}
fn tab(engine: &Engine, id: u64) -> &TabView {
    engine.tabs.iter().find(|t| t.id == id).unwrap()
}
fn spawn(engine: &mut Engine, rx: &mpsc::Receiver<AppEvent>, url: String) -> u64 {
    eprintln!("energy fixture: spawn {url}");
    let id = engine.spawn_tab(&url, 1000., 700.).unwrap();
    until(engine, rx, &url, |e| {
        let t = tab(e, id);
        !t.loading
            && t.url == url
            && t.view.as_ref().and_then(|v| v.url().ok()).as_deref() == Some(url.as_str())
    });
    eprintln!("energy fixture: loaded tab {id}");
    id
}
fn permit(engine: &mut Engine, id: u64) {
    // Use the actual privileged command handler for a synthetic explicit consent.
    let doc = tab(engine, id).document;
    engine.handle_ipc(
        &json!({"cmd":"energy","action":"permit-linux","id":id,"document":doc,"confirmed":true})
            .to_string(),
        Source::Chrome,
    );
    assert_eq!(
        tab(engine, id).linux_background.permitted_document,
        Some(doc)
    );
}
fn pause_meter(engine: &mut Engine) {
    engine.linux_meter = None;
    engine.linux_epoch = engine.linux_epoch.wrapping_add(1);
}
fn synthetic_pressure() -> Reading {
    Reading {
        cpu: Some(1.),
        mib: 4096.,
        count: 4,
        partial: false,
    }
}
#[test]
#[ignore = "native WebKitGTK desktop test; loopback synthetic fixture only"]
fn native_linux_energy() {
    eprintln!("energy fixture: GTK init");
    gtk::init().unwrap();
    eprintln!("energy fixture: GTK initialized, constructing native engine");
    let mut fixture = Fixture::new();
    let root = tempfile::tempdir().unwrap();
    let window = gtk::Window::new(gtk::WindowType::Toplevel);
    let fixed = gtk::Fixed::new();
    window.add(&fixed);
    window.show_all();
    let spawner = crate::backend_linux::test_spawner(fixed, root.path().join("native"));
    let (tx, rx) = mpsc::channel();
    let proxy = Arc::new(move |event| {
        let _ = tx.send(event);
    });
    let mut store = Store::in_memory();
    store.set_homepage(&fixture.url("/plain"));
    let mut engine =
        Engine::with_store(spawner, "energy fixture".into(), proxy, store, root.path());
    eprintln!("energy fixture: start native engine");
    engine.start(1000., 700.).unwrap();
    until(&mut engine, &rx, "initial page load", |e| {
        e.active_tab().is_some_and(|t| !t.loading)
    });
    eprintln!("energy fixture: initial page loaded");
    let plain = engine.active;
    let form = spawn(&mut engine, &rx, fixture.url("/form"));
    let frame = spawn(&mut engine, &rx, fixture.url("/frame"));
    let media = spawn(&mut engine, &rx, fixture.url("/media"));
    let script = spawn(&mut engine, &rx, fixture.url("/script"));
    let handler = spawn(&mut engine, &rx, fixture.url("/handler"));
    let design = spawn(&mut engine, &rx, fixture.url("/design"));
    tab(&engine, design)
        .view
        .as_ref()
        .unwrap()
        .evaluate_script("document.designMode='on'")
        .unwrap();
    // Complete actual script execution before the later native probe.
    let (design_tx, design_rx) = mpsc::channel();
    tab(&engine, design)
        .view
        .as_ref()
        .unwrap()
        .evaluate_script_with_callback("document.designMode", move |value| {
            let _ = design_tx.send(value);
        })
        .unwrap();
    eprintln!("energy fixture: await designMode script");
    let design_deadline = Instant::now() + Duration::from_secs(5);
    loop {
        tick(&mut engine, &rx);
        if let Ok(value) = design_rx.try_recv() {
            assert_eq!(serde_json::from_str::<String>(&value).unwrap(), "on");
            break;
        }
        assert!(
            Instant::now() < design_deadline,
            "designMode callback timed out"
        );
    }

    let protected = spawn(&mut engine, &rx, fixture.url("/protected"));
    let unknown = spawn(&mut engine, &rx, fixture.url("/unknown"));
    let foreground = spawn(&mut engine, &rx, fixture.url("/foreground"));
    // The live meter at least sees its own RSS/CPU; browser children may have
    // transient races and report partial. No hard caps or process manipulation.
    let (meter_tx, meter_rx) = mpsc::channel();
    let meter = crate::linux_meter::start(
        Arc::new(move |e| {
            let _ = meter_tx.send(e);
        }),
        99,
    );
    eprintln!("energy fixture: await live process measurement");
    let mut measured = None;
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        tick(&mut engine, &rx);
        for event in meter_rx.try_iter().take(128) {
            if let AppEvent::LinuxMeter(99, Some(r)) = event {
                if r.mib > 0. && r.count > 1 && r.cpu.is_some() {
                    measured = Some(r);
                    break;
                }
            }
        }
        if measured.is_some() {
            break;
        }
    }
    let measured = measured.expect("real CPU/RSS sample");
    eprintln!(
        "synthetic browser fixture measured CPU {:?}% RSS {:.1} MiB across {} visible descendants",
        measured.cpu, measured.mib, measured.count
    );
    // Actual ordinary WebKit content cannot open the energy panel or change
    // the policy by forging a raw Wry IPC payload.
    eprintln!("energy fixture: reject forged IPC");
    let forged =
        serde_json::to_string(&json!({"cmd":"energy","action":"open"}).to_string()).unwrap();
    engine
        .active_view()
        .unwrap()
        .evaluate_script(&format!("window.ipc.postMessage({forged})"))
        .unwrap();
    let deadline = Instant::now() + Duration::from_millis(750);
    while Instant::now() < deadline {
        tick(&mut engine, &rx);
    }
    assert!(
        !engine.panel,
        "ordinary WebKit content must not open privileged energy panel"
    );
    // Global mode + per-document permission; a protected or unapproved
    // document cannot be selected. Always keep the active tab alive.
    eprintln!("energy fixture: permission and source guards");
    engine.handle_ipc(r#"{"cmd":"energy","action":"open"}"#, Source::Chrome);
    // Ordinary content, authenticated internal pages, and native shortcuts
    // must not acquire shell-only energy powers under the deny-by-default gate.
    for source in [
        Source::Untrusted,
        Source::Home,
        Source::Settings,
        Source::Bookmarks,
        Source::History,
        Source::Internal,
        Source::Shortcut,
    ] {
        engine.handle_ipc(r#"{"cmd":"energy","action":"configure","budget":{"mode":"potato","cpu":25,"ram":256,"discard":true}}"#,source);
        assert_eq!(
            lock_store(&engine.ctx.store).settings().power.mode,
            Mode::Normal
        );
        let doc = tab(&engine, plain).document;
        engine.handle_ipc(&json!({"cmd":"energy","action":"permit-linux","id":plain,"document":doc,"confirmed":true}).to_string(),source);
        assert!(tab(&engine, plain)
            .linux_background
            .permitted_document
            .is_none());
    }

    engine.handle_ipc(r#"{"cmd":"energy","action":"configure","budget":{"mode":"potato","cpu":25,"ram":256,"discard":true}}"#,Source::Chrome);
    assert_eq!(
        lock_store(&engine.ctx.store).settings().power.mode,
        Mode::Potato
    );
    for id in [
        plain, form, frame, media, script, handler, protected, foreground,
    ] {
        permit(&mut engine, id);
    }
    engine.handle_ipc(
        &json!({"cmd":"energy","action":"pin","id":protected}).to_string(),
        Source::Chrome,
    );
    engine.handle_ipc(r#"{"cmd":"energy","action":"close"}"#, Source::Chrome);
    pause_meter(&mut engine);
    eprintln!("energy fixture: hidden view dwell");
    // Allow hidden-view visibility notifications and the conservative dwell.
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        tick(&mut engine, &rx);
    }
    eprintln!("energy fixture: verify partial measurement and discard");
    // Incomplete data never grants automation.
    engine.linux_on_sample(Some(Reading {
        partial: true,
        ..synthetic_pressure()
    }));
    assert!(tab(&engine, plain).view.is_some());
    let destroyed = Arc::new(AtomicBool::new(false));
    let signal = destroyed.clone();
    tab(&engine, plain)
        .view
        .as_ref()
        .unwrap()
        .webview()
        .connect_destroy(move |_| {
            signal.store(true, Ordering::Relaxed);
        });
    engine.linux_on_sample(Some(synthetic_pressure()));
    engine.linux_on_sample(Some(synthetic_pressure()));
    until(&mut engine, &rx, "actual native view discard", |e| {
        tab(e, plain).view.is_none()
    });
    assert!(
        destroyed.load(Ordering::Relaxed),
        "native WebKit widget was not destroyed"
    );
    // The test observes the real RSS after destruction, but does not require
    // a specific decrease: WebKit can reuse shared renderer/network processes.
    let after_deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < after_deadline {
        tick(&mut engine, &rx);
        if let Ok(AppEvent::LinuxMeter(99, Some(r))) = meter_rx.try_recv() {
            eprintln!("after native view destruction approximate RSS {:.1} MiB across {} visible descendants",r.mib,r.count);
            break;
        }
    }
    for id in [
        form, frame, media, script, handler, design, protected, unknown, foreground,
    ] {
        assert!(tab(&engine, id).view.is_some());
    }
    // Reload only the opted-in plain tab; opt-in is cleared on new document.
    eprintln!("energy fixture: restore discarded article");
    engine.switch_tab(plain);
    until(&mut engine, &rx, "native view restoration", |e| {
        tab(e, plain).view.is_some()
            && !tab(e, plain).loading
            && tab(e, plain)
                .view
                .as_ref()
                .and_then(|v| v.url().ok())
                .as_deref()
                == Some(fixture.url("/plain").as_str())
    });
    assert!(tab(&engine, plain)
        .linux_background
        .permitted_document
        .is_none());
    // Direct native isolated-world probes verify that form/frame/media/script/handler/designMode
    // documents are rejected, independently of pressure order and cooldown.
    for id in [form, frame, media, script, handler, design] {
        eprintln!("energy fixture: native unsafe-document probe for tab {id}");
        let t = tab(&engine, id);
        assert!(t.view.is_some());
        // Use the exact native asynchronous callback shared by production
        // automatic policy. No synthetic document proof.
        let (proof_tx, proof_rx) = mpsc::channel();
        linux_adaptive::check_document(tab(&engine, id).view.as_ref().unwrap(), move |safe| {
            let _ = proof_tx.send(safe);
        });
        let deadline = Instant::now() + Duration::from_secs(5);
        let safe = loop {
            tick(&mut engine, &rx);
            if let Ok(result) = proof_rx.try_recv() {
                break result;
            }
            assert!(Instant::now() < deadline, "native document proof timed out");
        };
        assert!(
            !safe,
            "unsafe document was accepted by actual isolated-world check"
        );
        assert!(tab(&engine, id).view.is_some());
    }
    // Every native acceptance assertion above remains mandatory. Give GTK
    // time to dispatch WebKit's asynchronous process-exit/finalizer events
    // after dropping the views/contexts, as the profile fixture already does.
    eprintln!("energy fixture: stop standalone meter");
    drop(meter);
    eprintln!(
        "energy fixture: native engine teardown; direct children {:?}",
        direct_child_count()
    );
    drop(engine);
    eprintln!("energy fixture: native engine dropped; stop loopback worker");
    fixture.shutdown().expect("native energy loopback shutdown");
    eprintln!("energy fixture: loopback worker joined; pump native teardown");
    pump_native_shutdown(Duration::from_secs(2));
    eprintln!(
        "energy fixture: native teardown pump complete; direct children {:?}",
        direct_child_count()
    );
    eprintln!("energy fixture: close GTK window");
    window.close();
    pump_native_shutdown(Duration::from_millis(500));
    eprintln!("energy fixture: drop GTK window wrapper");
    drop(window);
    pump_native_shutdown(Duration::from_millis(500));
    eprintln!(
        "energy fixture: GTK wrapper dropped; direct children {:?}",
        direct_child_count()
    );
    drop(rx);
    drop(meter_rx);
    drop(fixture);
    eprintln!("energy fixture: remove disposable native profile directory");
    root.close()
        .expect("native energy temporary profile cleanup");
    eprintln!("energy fixture: all explicit teardown complete");
}
