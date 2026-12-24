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
                        let mut request = [0; 4096];
                        let _ = stream.read(&mut request);
                        let body = "<!doctype html><meta charset=utf-8><title>LOW profile isolation fixture</title><p>Local test origin</p>";
                        let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body);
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
        window.__lowProbe={{cookie:document.cookie.split('; ').find(x=>x.startsWith('low_probe='))?.slice(10)??null,local:localStorage.getItem('low_probe'),indexed}};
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
    serde_json::json!({"cookie":marker,"local":marker,"indexed":marker})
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
        let mut context = WebContext::new(Some(profile.webview_dir().to_path_buf()));
        let (view, ready) = make(&mut context);
        await_value(&ready, &mut pump);
        await_document(&view, &fixture.url, &mut pump);
        assert_eq!(
            probe(&view, None, &mut pump),
            expected(None),
            "fresh profile {i}"
        );
        let marker = format!("profile-{i}");
        assert_eq!(
            probe(&view, Some(&marker), &mut pump),
            expected(Some(&marker))
        );
        #[cfg(windows)]
        {
            let cookies = view.cookies_for_url(&fixture.url).unwrap();
            let cookie = cookies
                .iter()
                .find(|c| c.name() == "low_probe")
                .expect("native cookie is present");
            assert!(
                cookie.expires_datetime().is_some(),
                "fixture cookie must be persistent"
            );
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
    // A real re-open with a fresh context must restore ordinary persistent storage.
    for (i, id) in ["work", "personal"].into_iter().enumerate() {
        let profile = ProfileSession::open(root.path(), Selection::from_id(id).unwrap()).unwrap();
        let mut context = WebContext::new(Some(profile.webview_dir().to_path_buf()));
        let (view, ready) = make(&mut context);
        await_value(&ready, &mut pump);
        await_document(&view, &fixture.url, &mut pump);
        let marker = format!("profile-{i}");
        assert_eq!(
            probe(&view, None, &mut pump),
            expected(Some(&marker)),
            "persistent profile re-open"
        );
        drop(view);
        drop(context);
        profile.close().unwrap();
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
