//! Real storage isolation probe using the supported native WebView engine.
//! This is an ignored GUI test: CI runs it explicitly in a desktop session.
use crate::profiles::{ProfileSession, Selection};
use serde_json::Value;
use std::{
    io::{Read, Write},
    net::TcpListener,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    time::{Duration, Instant},
};
use wry::{WebContext, WebView, WebViewBuilder};

// TCP is a byte stream, not a message. Wait for the complete HTTP header
// block so fragmented/repeated Cookie headers cannot create false negatives.
fn read_headers(reader: &mut impl Read) -> Option<String> {
    let mut buffer = Vec::with_capacity(4096);
    let mut chunk = [0u8; 1024];
    loop {
        let n = reader.read(&mut chunk).ok()?;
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
fn http_cookie(headers: &str) -> Option<&str> {
    headers
        .lines()
        .filter_map(|line| line.split_once(':'))
        .filter(|(name, _)| name.eq_ignore_ascii_case("Cookie"))
        .flat_map(|(_, values)| values.split(';').map(str::trim))
        .find_map(|value| value.strip_prefix("low_http="))
}
#[test]
fn fixture_waits_for_fragmented_cookie_headers() {
    struct Fragments<'a>(&'a [u8]);
    impl Read for Fragments<'_> {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            let count = buffer.len().min(self.0.len()).min(5);
            buffer[..count].copy_from_slice(&self.0[..count]);
            self.0 = &self.0[count..];
            Ok(count)
        }
    }
    let raw=b"GET / HTTP/1.1\r\nHost: fixture.invalid\r\nCookie: low_probe=profile-1\r\ncookie: other=value; low_http=profile-1\r\n\r\n";
    let header = read_headers(&mut Fragments(raw)).unwrap();
    assert_eq!(http_cookie(&header), Some("profile-1"));
    assert!(read_headers(&mut Fragments(
        b"GET / HTTP/1.1\r\nCookie: low_http=profile-1"
    ))
    .is_none());
}
struct Fixture {
    url: String,
    stop: Arc<AtomicBool>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl Fixture {
    fn new() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        listener.set_nonblocking(true).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let worker = std::thread::spawn(move || {
            while !flag.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                        let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
                        let Some(request) = read_headers(&mut stream) else {
                            continue;
                        };
                        let valid = |v: &str| {
                            ["profile-0", "profile-1", "profile-2", "profile-3"].contains(&v)
                        };
                        let set = request
                            .lines()
                            .next()
                            .and_then(|line| line.split_whitespace().nth(1))
                            .and_then(|target| target.strip_prefix("/?set="))
                            .filter(|v| valid(v));
                        let sent = http_cookie(&request)
                            .filter(|v| valid(v))
                            .unwrap_or_default();
                        let body = format!("<!doctype html><meta charset=utf-8><title>LOW profile isolation fixture</title><p id='http-cookie' data-marker='{sent}'>Local test origin</p>");
                        let set_cookie = set.map(|v| format!("Set-Cookie: low_http={v}; Max-Age=86400; Path=/; HttpOnly; SameSite=Lax\r\n")).unwrap_or_default();
                        let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nCache-Control: no-store\r\nContent-Length: {}\r\n{}Connection: close\r\n\r\n{}", body.len(), set_cookie, body);
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5))
                    }
                    Err(e) => panic!("fixture: {e}"),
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

fn await_value<T>(receiver: &mpsc::Receiver<T>, pump: &mut impl FnMut()) -> T {
    let deadline = Instant::now() + Duration::from_secs(25);
    loop {
        if let Ok(value) = receiver.try_recv() {
            return value;
        }
        assert!(
            Instant::now() < deadline,
            "native WebView callback timed out"
        );
        pump();
    }
}

fn evaluate(view: &WebView, script: &str, pump: &mut impl FnMut()) -> Value {
    let (tx, rx) = mpsc::channel();
    view.evaluate_script_with_callback(script, move |result| {
        let _ = tx.send(result);
    })
    .unwrap();
    let result = await_value(&rx, pump);
    serde_json::from_str(&result)
        .unwrap_or_else(|_| panic!("native callback was not JSON: {result:?}"))
}

fn await_document(view: &WebView, url: &str, pump: &mut impl FnMut()) {
    // WebView2 can emit completion for its initial about:blank before the
    // requested navigation settles. Never run a storage assertion there.
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let state = evaluate(
            view,
            "({url:location.href,title:document.title,ready:document.readyState})",
            pump,
        );
        if state["url"].as_str() == Some(url)
            && state["title"].as_str() == Some("LOW profile isolation fixture")
            && state["ready"].as_str() == Some("complete")
        {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "fixture did not reach expected HTTP origin {url}; actual {state}"
        );
        pump();
    }
}

fn probe(view: &WebView, marker: Option<&str>, pump: &mut impl FnMut()) -> Value {
    let value = serde_json::to_string(&marker).unwrap();
    let script = format!(
        r#"
      window.__lowProbe=null;
      (async()=>{{try{{
        const marker={value};
        const request=indexedDB.open('low-profile-fixture',1);
        request.onupgradeneeded=()=>request.result.createObjectStore('storage');
        const db=await new Promise((ok,fail)=>{{request.onsuccess=()=>ok(request.result);request.onerror=()=>fail(request.error);}});
        if(marker!==null){{
          document.cookie='low_probe='+marker+'; Path=/; Max-Age=3600; SameSite=Lax';
          localStorage.setItem('low_probe',marker);
          await new Promise((ok,fail)=>{{ const tx=db.transaction('storage','readwrite');tx.objectStore('storage').put(marker,'marker');tx.oncomplete=ok;tx.onerror=()=>fail(tx.error);tx.onabort=()=>fail(tx.error); }});
        }}
        const indexed=await new Promise((ok,fail)=>{{const q=db.transaction('storage').objectStore('storage').get('marker');q.onsuccess=()=>ok(q.result??null);q.onerror=()=>fail(q.error);}});
        db.close();
        window.__lowProbe={{cookie:document.cookie.split('; ').find(x=>x.startsWith('low_probe='))?.slice(10)??null,local:localStorage.getItem('low_probe'),indexed,http:document.getElementById('http-cookie')?.dataset.marker||null}};
      }}catch(error){{window.__lowProbe={{error:String(error),url:location.href,origin:location.origin}};}}}})();
      true
    "#
    );
    assert_eq!(evaluate(view, &script, pump), Value::Bool(true));
    let deadline = Instant::now() + Duration::from_secs(25);
    loop {
        let value = evaluate(view, "window.__lowProbe", pump);
        if !value.is_null() {
            assert!(value.get("error").is_none(), "storage probe error: {value}");
            return value;
        }
        assert!(Instant::now() < deadline, "IndexedDB transaction timed out");
        pump();
    }
}

fn expected(marker: Option<&str>) -> Value {
    serde_json::json!({"cookie":marker,"local":marker,"indexed":marker,"http":marker})
}

fn exercise(
    mut create: impl FnMut(WebViewBuilder<'_>) -> wry::Result<WebView>,
    mut pump: impl FnMut(),
) {
    let fixture = Fixture::new();
    let root = tempfile::tempdir().unwrap();
    let selections = [
        Selection::from_id("work").unwrap(),
        Selection::from_id("personal").unwrap(),
        Selection::Temporary,
        Selection::Temporary,
    ];
    let mut contexts = Vec::new();
    let mut views = Vec::new();
    let mut profiles = Vec::new();
    let mut make = |context: &mut WebContext| {
        let (tx, rx) = mpsc::channel();
        let view = create(
            WebViewBuilder::new_with_web_context(context)
                .with_url(&fixture.url)
                .with_on_page_load_handler(move |event, _| {
                    if matches!(event, wry::PageLoadEvent::Finished) {
                        let _ = tx.send(());
                    }
                }),
        )
        .unwrap();
        (view, rx)
    };
    for (i, selection) in selections.into_iter().enumerate() {
        let profile = ProfileSession::open(root.path(), selection).unwrap();
        let mut context = WebContext::new(Some(
            crate::profiles::native_webview_path(profile.webview_dir()).unwrap(),
        ));
        let (view, ready) = make(&mut context);
        await_value(&ready, &mut pump);
        await_document(&view, &fixture.url, &mut pump);
        assert_eq!(
            probe(&view, None, &mut pump),
            expected(None),
            "fresh profile {i}"
        );
        let marker = format!("profile-{i}");
        let set_url = format!("{}?set={marker}", fixture.url);
        view.load_url(&set_url).unwrap();
        await_document(&view, &set_url, &mut pump);
        view.load_url(&fixture.url).unwrap();
        await_document(&view, &fixture.url, &mut pump);
        assert_eq!(
            probe(&view, Some(&marker), &mut pump),
            expected(Some(&marker))
        );
        #[cfg(windows)]
        {
            let actual = native_profile_path(&view);
            assert!(
                actual.starts_with(profile.webview_dir()),
                "WebView2 profile path must stay under its own UDF"
            );
            let cookies = view.cookies_for_url(&fixture.url).unwrap();
            let cookie = cookies
                .iter()
                .find(|c| c.name() == "low_probe")
                .expect("native cookie is present");
            assert!(
                cookie
                    .expires_datetime()
                    .is_some_and(|expires| expires.unix_timestamp()
                        > std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .unwrap()
                            .as_secs() as i64),
                "fixture cookie must be persistent"
            );
            let http = cookies
                .iter()
                .find(|c| c.name() == "low_http")
                .expect("server HttpOnly cookie");
            assert!(http.expires_datetime().is_some() && http.http_only() == Some(true));
        }
        contexts.push(context);
        views.push(view);
        profiles.push(profile);
    }
    for (i, (context, view)) in contexts.iter_mut().zip(&views).enumerate() {
        let marker = format!("profile-{i}");
        assert_eq!(
            probe(view, None, &mut pump),
            expected(Some(&marker)),
            "cross-profile leakage"
        );
        let (sibling, ready) = make(context);
        await_value(&ready, &mut pump);
        await_document(&sibling, &fixture.url, &mut pump);
        assert_eq!(
            probe(&sibling, None, &mut pump),
            expected(Some(&marker)),
            "same-profile tabs must share storage"
        );
        drop(sibling);
    }
    #[cfg(windows)]
    let browser_exit = crate::windows_shutdown::BrowserExit::capture(views.iter());
    drop(views);
    drop(contexts);
    #[cfg(windows)]
    assert!(
        browser_exit.wait(Duration::from_secs(30), &mut pump),
        "WebView2 did not confirm normal browser process exit"
    );
    #[cfg(target_os = "linux")]
    {
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            pump();
        }
    }
    for profile in profiles {
        #[cfg(windows)]
        if !profile.info().temporary {
            cookie_db_summary(profile.webview_dir());
        }
        let path = profile.path().to_path_buf();
        let temporary = profile.info().temporary;
        // A runtime may still hold handles after the last view closes. The production
        // close method preserves the marker and retries on later startup in that case.
        let result = profile.close();
        if temporary {
            assert!(result.is_ok(), "temporary cleanup: {result:?}");
            assert!(!path.exists(), "temporary directory was retained");
        } else {
            result.unwrap();
            assert!(path.exists());
        }
    }
    // LOW starts a separate application process per profile; restart via the
    // test binary, rather than re-initializing environments in this STA.
    let result = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "profile_webview_test::profile_webview_reopen_child",
            "--ignored",
            "--test-threads=1",
            "--nocapture",
        ])
        .env("LOW_TEST_PROFILE_ROOT", root.path())
        .env("LOW_TEST_PROFILE_URL", &fixture.url)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "fresh process profile restore: {}\n{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(
        String::from_utf8_lossy(&result.stdout).contains("1 passed"),
        "child fixture did not run"
    );
}

#[cfg(windows)]
fn native_profile_path(view: &WebView) -> std::path::PathBuf {
    use webview2_com::{take_pwstr, Microsoft::Web::WebView2::Win32::ICoreWebView2_13};
    use windows::core::{Interface, BOOL, PWSTR};
    use wry::WebViewExtWindows;
    unsafe {
        let profile = view
            .webview()
            .cast::<ICoreWebView2_13>()
            .unwrap()
            .Profile()
            .unwrap();
        let mut path = PWSTR::null();
        let mut version = PWSTR::null();
        let mut private = BOOL(0);
        profile.ProfilePath(&mut path).unwrap();
        profile.IsInPrivateModeEnabled(&mut private).unwrap();
        view.environment()
            .BrowserVersionString(&mut version)
            .unwrap();
        let path = std::path::PathBuf::from(take_pwstr(path));
        eprintln!(
            "fixture runtime={} InPrivate={} profile={:?}",
            take_pwstr(version),
            private.as_bool(),
            path.file_name()
        );
        assert!(
            !private.as_bool(),
            "persistent control must not be InPrivate"
        );
        std::fs::canonicalize(path).unwrap()
    }
}

#[cfg(windows)]
fn cookie_db_summary(dir: &std::path::Path) {
    // Read only synthetic fixture metadata after confirmed browser shutdown;
    // never print cookie values or an encryption key.
    let state = dir.join("EBWebView/Local State");
    eprintln!("fixture Local State exists={}", state.is_file());
    fn walk(path: &std::path::Path, depth: usize, out: &mut Vec<std::path::PathBuf>) {
        if depth == 0 {
            return;
        }
        if let Ok(entries) = std::fs::read_dir(path) {
            for entry in entries.flatten() {
                if let Ok(kind) = entry.file_type() {
                    if kind.is_dir() && !kind.is_symlink() {
                        walk(&entry.path(), depth - 1, out);
                    } else if kind.is_file()
                        && entry
                            .file_name()
                            .to_string_lossy()
                            .eq_ignore_ascii_case("Cookies")
                    {
                        out.push(entry.path());
                    }
                }
            }
        }
    }
    let mut databases = Vec::new();
    walk(dir, 7, &mut databases);
    eprintln!("fixture actual cookie database count={}", databases.len());
    for db in databases {
        eprintln!(
            "fixture relative DB path {:?} size={}",
            db.strip_prefix(dir).unwrap_or(&db),
            db.metadata().map_or(0, |m| m.len())
        );
        if let Ok(result)=std::process::Command::new("python").args(["-c", r#"
import sqlite3,sys,pathlib
p=pathlib.Path(sys.argv[1])
if p.is_file():
  uri=p.as_uri()+'?mode=ro'
  con=sqlite3.connect(uri, uri=True)
  print('fixture cookie DB metadata:', con.execute("select name,is_persistent,length(encrypted_value),length(value) from cookies where name in ('low_http','low_probe')").fetchall())
"#]).arg(&db).output(){
            eprintln!("{}",String::from_utf8_lossy(&result.stdout));
        }
    }
}

fn reopen_profiles(
    root: &std::path::Path,
    url: &str,
    mut create: impl FnMut(WebViewBuilder<'_>) -> wry::Result<WebView>,
    mut pump: impl FnMut(),
) {
    for (i, id) in ["work", "personal"].into_iter().enumerate() {
        let profile = ProfileSession::open(root, Selection::from_id(id).unwrap()).unwrap();
        let mut context = WebContext::new(Some(
            crate::profiles::native_webview_path(profile.webview_dir()).unwrap(),
        ));
        let (ready_tx, ready_rx) = mpsc::channel();
        let view = create(
            WebViewBuilder::new_with_web_context(&mut context)
                .with_url(url)
                .with_on_page_load_handler(move |event, _| {
                    if matches!(event, wry::PageLoadEvent::Finished) {
                        let _ = ready_tx.send(());
                    }
                }),
        )
        .unwrap();
        await_value(&ready_rx, &mut pump);
        await_document(&view, url, &mut pump);
        let marker = format!("profile-{i}");
        #[cfg(windows)]
        {
            let cookies = view.cookies_for_url(url).unwrap();
            let names: Vec<_> = cookies
                .iter()
                .map(|c| (c.name().to_owned(), c.expires_datetime().is_some()))
                .collect();
            assert!(
                cookies.iter().any(|c| c.name() == "low_http"
                    && c.value() == marker
                    && c.http_only() == Some(true)
                    && c.expires_datetime().is_some()),
                "native persisted HttpOnly cookie missing or incorrect"
            );

            eprintln!("reopened synthetic CookieManager: {names:?}");
        }
        assert_eq!(
            probe(&view, None, &mut pump),
            expected(Some(&marker)),
            "persistent profile re-open in new application process"
        );
        #[cfg(windows)]
        let exit = crate::windows_shutdown::BrowserExit::capture(std::iter::once(&view));
        drop(view);
        drop(context);
        #[cfg(windows)]
        assert!(
            exit.wait(Duration::from_secs(30), &mut pump),
            "child normal shutdown"
        );
        profile.close().unwrap();
    }
}

#[test]
#[ignore = "child of profile_webview_isolation; native desktop and synthetic fixture only"]
fn profile_webview_reopen_child() {
    let root = std::env::var_os("LOW_TEST_PROFILE_ROOT")
        .map(std::path::PathBuf::from)
        .expect("parent fixture root");
    let url = std::env::var("LOW_TEST_PROFILE_URL").expect("parent fixture url");
    assert!(url.starts_with("http://127.0.0.1:"));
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
                    .with_title("LOW reopen fixture")
                    .with_visible(false),
            )
            .unwrap();
        reopen_profiles(
            &root,
            &url,
            |builder| builder.build_as_child(&window),
            || {
                let _ = events.pump_events(Some(Duration::from_millis(10)), |_, _| {});
            },
        );
    }
    #[cfg(target_os = "linux")]
    {
        use gtk::prelude::*;
        use wry::WebViewBuilderExtUnix;
        gtk::init().unwrap();
        let window = gtk::Window::new(gtk::WindowType::Toplevel);
        let fixed = gtk::Fixed::new();
        window.add(&fixed);
        window.show_all();
        reopen_profiles(
            &root,
            &url,
            |builder| builder.build_gtk(&fixed),
            || {
                while gtk::events_pending() {
                    gtk::main_iteration_do(false);
                }
                std::thread::sleep(Duration::from_millis(5));
            },
        );
        window.close();
    }
}

#[test]
#[ignore = "requires a native WebView2 or WebKitGTK desktop"]
fn profile_webview_isolation() {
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
                    .with_title("LOW local profile fixture")
                    .with_visible(false),
            )
            .unwrap();
        exercise(
            |builder| builder.build_as_child(&window),
            || {
                let _ = events.pump_events(Some(Duration::from_millis(10)), |_, _| {});
            },
        );
    }
    #[cfg(target_os = "linux")]
    {
        use gtk::prelude::*;
        use wry::WebViewBuilderExtUnix;
        gtk::init().unwrap();
        let window = gtk::Window::new(gtk::WindowType::Toplevel);
        let fixed = gtk::Fixed::new();
        window.add(&fixed);
        window.show_all();
        exercise(
            |builder| builder.build_gtk(&fixed),
            || {
                while gtk::events_pending() {
                    gtk::main_iteration_do(false);
                }
                std::thread::sleep(Duration::from_millis(5));
            },
        );
        window.close();
    }
}

#[cfg(windows)]
#[test]
#[ignore = "pristine WebView2/Wry default and legacy UDF controls in copied disposable executables"]
fn profile_webview_cookie_controls() {
    let fixture = Fixture::new();
    let root = tempfile::tempdir().unwrap();
    let mut failures = Vec::new();
    let executable = std::env::current_exe().unwrap();
    for mode in ["default", "legacy"] {
        let folder = root.path().join(mode);
        std::fs::create_dir(&folder).unwrap();
        let copy = folder.join("low-browser-control.exe");
        std::fs::copy(&executable, &copy).unwrap();
        for phase in ["set", "read"] {
            let result = std::process::Command::new(&copy)
                .args([
                    "--exact",
                    "profile_webview_test::profile_webview_control_child",
                    "--ignored",
                    "--test-threads=1",
                    "--nocapture",
                ])
                .env("LOW_TEST_CONTROL_MODE", mode)
                .env("LOW_TEST_CONTROL_PHASE", phase)
                .env("LOW_TEST_CONTROL_ROOT", &folder)
                .env("LOW_TEST_PROFILE_URL", &fixture.url)
                .current_dir(&folder)
                .output()
                .unwrap();
            eprintln!(
                "control {mode}/{phase}: {}\n{}",
                String::from_utf8_lossy(&result.stdout),
                String::from_utf8_lossy(&result.stderr)
            );
            cookie_db_summary(&folder);
            if !result.status.success()
                || !String::from_utf8_lossy(&result.stdout).contains("1 passed")
            {
                failures.push(format!("{mode}/{phase}"));
                if phase == "set" {
                    break;
                }
            }
        }
        cookie_db_summary(&folder);
    }
    assert!(
        failures.is_empty(),
        "pristine controls failed: {failures:?}"
    );
}

#[cfg(windows)]
#[test]
#[ignore = "child launched only against a fresh copied executable and synthetic loopback fixture"]
fn profile_webview_control_child() {
    use winit::{
        event_loop::EventLoop,
        platform::{pump_events::EventLoopExtPumpEvents, windows::EventLoopBuilderExtWindows},
        window::Window,
    };
    let folder = std::env::var_os("LOW_TEST_CONTROL_ROOT")
        .map(std::path::PathBuf::from)
        .expect("fixture root");
    let folder = std::fs::canonicalize(folder).unwrap();
    let mode = std::env::var("LOW_TEST_CONTROL_MODE").expect("control mode");
    let phase = std::env::var("LOW_TEST_CONTROL_PHASE").expect("control phase");
    let url = std::env::var("LOW_TEST_PROFILE_URL").expect("fixture URL");
    assert!(url.starts_with("http://127.0.0.1:"));
    assert!(
        matches!(mode.as_str(), "default" | "legacy") && matches!(phase.as_str(), "set" | "read")
    );
    let mut events = EventLoop::builder().with_any_thread(true).build().unwrap();
    #[allow(deprecated)]
    let window = events
        .create_window(
            Window::default_attributes()
                .with_title("LOW pristine persistence control")
                .with_visible(true),
        )
        .unwrap();
    let legacy_dir = folder.join("webview");
    std::fs::create_dir_all(&legacy_dir).unwrap();
    let normal =
        crate::profiles::native_webview_path(&std::fs::canonicalize(&legacy_dir).unwrap()).unwrap();
    let mut context = WebContext::new(Some(normal)); // ordinary Win32 path, as in v0.0.5 config_dir.

    let builder = if mode == "default" {
        WebViewBuilder::new()
    } else {
        WebViewBuilder::new_with_web_context(&mut context)
    };
    let (tx, rx) = mpsc::channel();
    let view = builder
        .with_url(&url)
        .with_on_page_load_handler(move |event, _| {
            if matches!(event, wry::PageLoadEvent::Finished) {
                let _ = tx.send(());
            }
        })
        .build_as_child(&window)
        .unwrap();
    let actual = native_profile_path(&view);
    assert!(
        actual.starts_with(&folder),
        "control must never use a real or pre-existing browser profile"
    );
    let mut pump = || {
        let _ = events.pump_events(Some(Duration::from_millis(10)), |_, _| {});
    };
    await_value(&rx, &mut pump);
    await_document(&view, &url, &mut pump);
    if phase == "set" {
        assert_eq!(
            probe(&view, None, &mut pump),
            expected(None),
            "fresh control"
        );
        let set_url = format!("{url}?set=profile-0");
        view.load_url(&set_url).unwrap();
        await_document(&view, &set_url, &mut pump);
        view.load_url(&url).unwrap();
        await_document(&view, &url, &mut pump);
        assert_eq!(
            probe(&view, Some("profile-0"), &mut pump),
            expected(Some("profile-0"))
        );
    } else {
        let cookies = view.cookies_for_url(&url).unwrap();
        let names: Vec<_> = cookies.iter().map(|c| c.name().to_owned()).collect();
        assert!(
            cookies.iter().any(|c| c.name() == "low_http"
                && c.value() == "profile-0"
                && c.http_only() == Some(true)
                && c.expires_datetime().is_some()),
            "control persisted HttpOnly cookie missing or incorrect"
        );

        eprintln!("control CookieManager retrieved names {names:?}");
        assert_eq!(
            probe(&view, None, &mut pump),
            expected(Some("profile-0")),
            "pristine control cookie and storage restore"
        );
    }
    let exit = crate::windows_shutdown::BrowserExit::capture(std::iter::once(&view));
    drop(view);
    drop(context);
    assert!(
        exit.wait(Duration::from_secs(30), &mut pump),
        "control normal WebView2 shutdown"
    );
}
