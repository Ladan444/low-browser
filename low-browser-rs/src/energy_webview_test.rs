use super::*;
use std::{
    io::{Read, Write},
    net::TcpListener,
    sync::mpsc,
    time::{Duration, Instant},
};
use winit::{
    event_loop::EventLoop,
    platform::{pump_events::EventLoopExtPumpEvents, windows::EventLoopBuilderExtWindows},
    window::Window,
};

fn capture(view: &wry::WebView) -> mpsc::Receiver<Vec<u8>> {
    use webview2_com::{
        CapturePreviewCompletedHandler,
        Microsoft::Web::WebView2::Win32::COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG,
    };
    use windows::Win32::System::Com::{
        StructuredStorage::CreateStreamOnHGlobal, STREAM_SEEK_END, STREAM_SEEK_SET,
    };
    use wry::WebViewExtWindows;
    let (tx, rx) = mpsc::channel();
    // SAFETY: the COM stream owns its buffer, both interfaces live on this UI thread.
    unsafe {
        let stream = CreateStreamOnHGlobal(Default::default(), true).unwrap();
        let out = stream.clone();
        let cb = CapturePreviewCompletedHandler::create(Box::new(move |result| {
            result?;
            let mut size = 0;
            out.Seek(0, STREAM_SEEK_END, Some(&mut size))?;
            assert!(size < 16 * 1024 * 1024);
            out.Seek(0, STREAM_SEEK_SET, None)?;
            let mut bytes = vec![0u8; size as usize];
            let mut read = 0;
            out.Read(bytes.as_mut_ptr().cast(), size as u32, Some(&mut read))
                .ok()?;
            assert_eq!(u64::from(read), size);
            let _ = tx.send(bytes);
            Ok(())
        }));
        view.webview()
            .CapturePreview(COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG, &stream, &cb)
            .unwrap();
    }
    rx
}

#[test]
#[ignore = "uses a hidden WebView2 window and a local HTTP fixture"]
fn manual_energy_cycle() {
    exercise(false);
}

#[test]
#[ignore = "Windows only. Run with tools/measure.ps1"]
fn measure_energy() {
    exercise(true);
}

#[allow(deprecated)]
fn exercise(benchmark: bool) {
    let temp = tempfile::tempdir().unwrap();
    let mut events = EventLoop::builder().with_any_thread(true).build().unwrap();
    let window = events
        .create_window(Window::default_attributes().with_visible(false))
        .unwrap();
    let spawner = crate::backend_winit::test_spawner(window, temp.path().join("profile"));
    let (tx, rx) = mpsc::channel();
    let mut engine = Engine::with_store(
        spawner,
        "test".into(),
        Arc::new(move |event| {
            let _ = tx.send(event);
        }),
        Store::in_memory(),
        temp.path(),
    );
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/page", server.local_addr().unwrap());
    let (stop, done) = mpsc::channel::<()>();
    server.set_nonblocking(true).unwrap();
    let worker = std::thread::spawn(move || {
        while matches!(done.try_recv(), Err(mpsc::TryRecvError::Empty)) {
            if let Ok((mut stream, _)) = server.accept() {
                stream
                    .set_read_timeout(Some(Duration::from_secs(1)))
                    .unwrap();
                let mut buf = [0; 2048];
                let _ = stream.read(&mut buf);
                let body = if benchmark {
                    include_str!("../fixtures/energy.html")
                } else if buf.starts_with(b"GET /plain ") {
                    "<title>Plain page</title><p>Local page</p>"
                } else {
                    "<meta charset=utf-8><title>Тестовая страница</title><textarea>draft</textarea>"
                };
                let _=write!(stream,"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",body.len(),body);
            } else {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    });
    let mut measured = false;
    let mut samples = Vec::new();
    macro_rules! until {
        ($condition:expr) => {{
            let start = Instant::now();
            while !($condition) {
                assert!(
                    start.elapsed() < Duration::from_secs(15),
                    "timeout: {}",
                    stringify!($condition)
                );
                events.pump_events(Some(Duration::from_millis(10)), |_, _| {});
                for event in rx.try_iter() {
                    if let AppEvent::Meter(_, Some(reading)) = event {
                        measured |= reading.cpu.is_some() && reading.mib > 0.;
                        samples.push(reading);
                    }
                    engine.handle_event(event);
                }
            }
        }};
    }
    if benchmark {
        let count: usize = std::env::var("LOW_COUNT").unwrap().parse().unwrap();
        assert!(matches!(count, 1 | 5 | 20));
        let mode = std::env::var("LOW_MODE").unwrap();
        let seconds: u64 = std::env::var("LOW_SECONDS").unwrap().parse().unwrap();
        let auto = std::env::var("LOW_AUTO").unwrap() == "1";
        lock_store(&engine.ctx.store).set_homepage(&format!("{url}?work"));
        let launch = Instant::now();
        engine.start(1100., 720.).unwrap();
        until!(!engine.tabs[0].loading && engine.tabs[0].title == "Fixture");
        let start_ms = launch.elapsed().as_millis();
        for i in 1..count {
            let role = match i {
                1 => "draft",
                2 => "video",
                _ => "work",
            };
            engine
                .spawn_tab(&format!("{url}?{role}"), 1100., 720.)
                .unwrap();
            until!(!engine.tabs[i].loading && engine.tabs[i].title == "Fixture");
        }
        let command = json!({"cmd":"energy","action":"configure","budget":{"mode":mode,"cpu":5,"ram":384,"discard":auto}});
        engine.energy_command(&json!({"action":"open"}));
        engine.handle_event(AppEvent::Chrome(command.to_string()));
        engine.energy_command(&json!({"action":"close"}));
        if engine.meter.is_none() {
            engine.meter = Some(crate::meter::start(engine.ctx.proxy.clone(), engine.epoch));
        }
        samples.clear();
        let begin = Instant::now();
        while begin.elapsed().as_secs() < seconds {
            events.pump_events(Some(Duration::from_millis(10)), |_, _| {});
            for event in rx.try_iter() {
                if let AppEvent::Meter(epoch, Some(reading)) = event {
                    if epoch == engine.epoch {
                        samples.push(reading);
                    }
                }
                engine.handle_event(event);
            }
        }
        engine.meter = None;
        engine.epoch += 1;
        let last = *samples.last().unwrap();
        let cpu: Vec<_> = samples
            .iter()
            .rev()
            .take(10)
            .filter_map(|s| s.cpu)
            .collect();
        assert!(!cpu.is_empty() && !last.partial);
        let cpu = cpu.iter().sum::<f64>() / cpu.len() as f64;
        let asleep = engine.tabs.iter().filter(|t| t.view.is_none()).count();
        let paused = engine.tabs.iter().filter(|t| t.background.paused).count();
        assert!(engine.active_view().is_some() && engine.active == count as u64);
        macro_rules! evaluate {
            ($index:expr,$script:expr) => {{
                let (send, recv) = mpsc::channel();
                engine.tabs[$index]
                    .view
                    .as_ref()
                    .unwrap()
                    .evaluate_script_with_callback($script, move |value| {
                        let _ = send.send(value);
                    })
                    .unwrap();
                until!(recv.try_recv().is_ok_and(|v| v == "true"));
            }};
        }
        if count > 1 {
            assert!(!engine.tabs[1].background.paused && !engine.tabs[2].background.paused);
            evaluate!(1, "document.querySelector('textarea').value==='draft'");
            evaluate!(2,"!document.querySelector('video').paused && document.querySelector('video').currentTime>0");
        }
        let was = if engine.tabs[0].view.is_none() {
            "discard"
        } else if engine.tabs[0].background.paused {
            "pause"
        } else {
            "live"
        };
        let start = Instant::now();
        engine.switch_tab(1);
        until!(!engine.tabs[0].loading);
        evaluate!(
            0,
            "document.title==='Fixture' && document.readyState==='complete'"
        );
        let return_ms = start.elapsed().as_micros() as f64 / 1000.;
        let result = json!({"mode":mode,"tabs":count,"cpu":cpu,"mib":last.mib,"processes":last.count,"discarded":asleep,"paused":paused,"target":was,"return_ms":return_ms,"start_ms":start_ms,"seconds":seconds,"auto":auto});
        println!("RESULT {result}");
        assert!(measured || !samples.is_empty());
        drop(stop);
        worker.join().unwrap();
        return;
    }
    engine.start(1100., 720.).unwrap();
    until!(!engine.tabs[0].loading);
    let id = engine.spawn_tab(&url, 1100., 720.).unwrap();
    until!(!engine.tabs[1].loading && engine.tabs[1].title == "Тестовая страница");
    engine.switch_tab(1);
    let chrome = engine.chrome.as_ref().unwrap();
    chrome
        .evaluate_script("document.getElementById('energy').click()")
        .unwrap();
    until!(engine.panel && measured);
    let (send, recv) = mpsc::channel();
    engine.chrome.as_ref().unwrap().evaluate_script_with_callback("document.getElementById('power').open && document.querySelectorAll('.powerRow').length===2",move|v|send.send(v).unwrap()).unwrap();
    until!(recv.try_recv().is_ok_and(|v| v == "true"));
    let chrome = engine.chrome.as_ref().unwrap();
    chrome.evaluate_script("window.f=document.querySelector('#budgets'); f.elements.mode.value='adaptive';f.dispatchEvent(new Event('change')); f.elements.cpu.value='7';f.elements.ram.value='768';f.requestSubmit()").unwrap();
    until!(lock_store(&engine.ctx.store).settings().power.cpu == 7);
    assert_eq!(
        lock_store(&engine.ctx.store).settings().power.mode,
        crate::energy::Mode::Adaptive
    );
    if std::env::var_os("LOW_TEST_CAPTURE").is_some() {
        let n = samples.len();
        until!(samples.len() > n + 1);
        let rx_image = capture(engine.chrome.as_ref().unwrap());
        let mut png;
        until!({
            png = rx_image.try_recv().ok();
            png.is_some()
        });
        std::fs::write("target/power-panel.png", png.unwrap()).unwrap();
    }
    engine
        .chrome
        .as_ref()
        .unwrap()
        .evaluate_script("f.elements.mode.value='normal';f.requestSubmit()")
        .unwrap();
    until!(lock_store(&engine.ctx.store).settings().power.mode == crate::energy::Mode::Normal);
    let doc = engine.tabs[1].document;
    let discard =
        json!({"cmd":"energy","id":id,"document":doc,"action":"discard","confirmed":true})
            .to_string();
    let pin = json!({"cmd":"energy","id":id,"action":"pin"}).to_string();
    engine.handle_event(AppEvent::Chrome(pin.clone()));
    engine.handle_event(AppEvent::Chrome(discard.clone()));
    assert!(engine.pending.is_none() && engine.tabs[1].pinned);
    engine.handle_event(AppEvent::Chrome(pin));
    engine.handle_event(AppEvent::Download(id, true));
    engine.handle_event(AppEvent::Chrome(discard.clone()));
    assert!(engine.pending.is_none());
    engine.handle_event(AppEvent::Download(id, false));
    engine.handle_event(AppEvent::Ipc(1, discard.clone()));
    assert!(engine.pending.is_none(), "untrusted page cannot discard");
    engine.handle_event(AppEvent::Chrome(
        json!({"cmd":"energy","id":id,"document":doc,"action":"discard"}).to_string(),
    ));
    assert!(engine.pending.is_none(), "must confirm first");
    engine.handle_event(AppEvent::Chrome(discard.clone()));
    assert!(engine.pending.is_some());
    until!(engine.pending.is_none());
    assert!(engine.tabs[1].view.is_some(), "form must stay alive");
    engine.tabs[1].view.as_ref().unwrap().evaluate_script(
        "document.querySelector('textarea').value='';const v=document.createElement('video');v.srcObject=document.createElement('canvas').captureStream(1);document.body.append(v);"
    ).unwrap();
    engine.handle_event(AppEvent::Chrome(discard.clone()));
    until!(engine.pending.is_none());
    assert!(engine.tabs[1].view.is_some(), "live media must stay alive");
    engine.tabs[1]
        .view
        .as_ref()
        .unwrap()
        .evaluate_script("document.querySelector('video').remove()")
        .unwrap();
    engine.handle_event(AppEvent::Chrome(discard));
    until!(engine.tabs[1].view.is_none());
    assert_eq!(engine.active, 1);
    engine.handle_event(AppEvent::Chrome(
        json!({"cmd":"energy","action":"restore","id":id}).to_string(),
    ));
    until!(!engine.tabs[1].loading);
    assert_eq!(engine.active, id);
    assert_eq!(engine.tabs[1].url, url);
    assert!(engine.tabs[1].view.is_some() && engine.tabs[1].instance != id);
    engine.handle_event(AppEvent::Title(id, "stale".into()));
    assert_ne!(engine.tabs[1].title, "stale");
    assert!(engine.meter.is_none());
    // An ordinary new tab starts on low://home before the first typed address.
    engine.switch_tab(1);
    engine.navigate_url(url.replace("/page", "/plain"));
    until!(!engine.tabs[0].loading && engine.tabs[0].title == "Plain page");
    assert_eq!(engine.tabs[0].document, engine.tabs[0].reloadable_document);
    engine.switch_tab(id);
    engine.energy_command(&json!({"action":"open"}));
    engine.energy_command(
        &json!({"action":"configure","budget":{"mode":"potato","cpu":1,"ram":256,"discard":true}}),
    );
    engine.energy_command(&json!({"action":"close"}));
    until!(engine.tabs[0].view.is_none());
    engine.close_tab(id);
    until!(engine.tabs.len() == 1 && !engine.tabs[0].loading);
    assert_eq!(engine.active, 1);
    assert!(engine.active_view().is_some());
    assert!(measured);
    drop(stop);
    worker.join().unwrap();
}
