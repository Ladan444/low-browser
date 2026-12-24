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
    let display = std::env::var("LOW_DISPLAY").unwrap_or_else(|_| "hidden".into());
    let visible = benchmark && display == "visible";
    let window = events
        .create_window(
            Window::default_attributes()
                .with_title("LOW performance fixture")
                .with_inner_size(winit::dpi::LogicalSize::new(1100., 720.))
                .with_visible(false),
        )
        .unwrap();
    // Position before showing so the test never flashes on the main display.
    let primary = window.primary_monitor();
    let target = if std::env::var("LOW_MONITOR").as_deref() == Ok("primary") {
        primary
    } else {
        window
            .available_monitors()
            .filter(|m| Some(m) != primary.as_ref())
            .max_by_key(|m| {
                let size = m.size();
                (
                    size.width == 1920 && size.height == 1080,
                    m.refresh_rate_millihertz()
                        .is_some_and(|hz| (59000..=61000).contains(&hz)),
                )
            })
            .or(primary)
    };
    if let Some(monitor) = target {
        let origin = monitor.position();
        let size = monitor.size();
        let outer = window.outer_size();
        window.set_outer_position(winit::dpi::PhysicalPosition::new(
            origin.x + (size.width.saturating_sub(outer.width) / 2) as i32,
            origin.y + (size.height.saturating_sub(outer.height) / 2) as i32,
        ));
        assert_eq!(window.current_monitor().as_ref(), Some(&monitor));
    }
    if visible || (benchmark && display == "minimized") {
        window.set_visible(true);
    }
    let scale = window.scale_factor();
    let refresh = window
        .current_monitor()
        .and_then(|m| m.refresh_rate_millihertz());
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
    let chrome_ready = std::cell::Cell::new(false);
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
                    if matches!(&event, AppEvent::Chrome(body) if body.contains("chrome-ready")) { chrome_ready.set(true); }
                    if let AppEvent::Meter(_, Some(reading)) = event {
                        measured |= reading.cpu.is_some() && reading.mib > 0.;
                        samples.push(reading);
                    }
                    engine.handle_event(event);
                }
            }
        }};
    }
    if benchmark && std::env::var_os("LOW_STARTUP").is_some() {
        // Best case for deferred creation: the shell alone, without duplicating
        // home in the privileged renderer. This is a cost probe, not a UI mode.
        let deferred = std::env::var("LOW_STARTUP").unwrap() == "deferred";
        let launch = Instant::now();
        if deferred {
            engine.chrome = Some(
                engine
                    .spawner
                    .spawn_chrome(&engine.ctx, rect(0., 0., 1100., 720.))
                    .unwrap(),
            );
            engine.last_size = (1100., 720.);
            engine.sync_chrome();
        } else {
            engine.start(1100., 720.).unwrap();
            until!(!engine.tabs[0].loading);
        }
        until!(chrome_ready.get());
        let start_ms = launch.elapsed().as_millis();
        let settle = Instant::now();
        until!(settle.elapsed() >= Duration::from_secs(1));
        let (mib, meter50_us, meter95_us) = crate::meter::benchmark();
        let nav = Instant::now();
        engine.navigate_url(format!("{url}?work&red"));
        until!(!engine.tabs[0].loading && engine.tabs[0].title == "Fixture");
        assert!(!measured, "startup probe must keep the meter disabled");
        let nav_ms = nav.elapsed().as_millis();
        let result = json!({"deferred":deferred,"start_ms":start_ms,"nav_ms":nav_ms,
            "mib":mib,"meter50_us":meter50_us,"meter95_us":meter95_us});
        println!("RESULT {result}");
        drop(stop);
        worker.join().unwrap();
        return;
    }
    if benchmark {
        let count: usize = std::env::var("LOW_COUNT").unwrap().parse().unwrap();
        assert!(matches!(count, 1 | 5 | 20));
        let mode = std::env::var("LOW_MODE").unwrap();
        let seconds: u64 = std::env::var("LOW_SECONDS").unwrap().parse().unwrap();
        let auto = std::env::var("LOW_AUTO").unwrap() == "1";
        let profile = std::env::var("LOW_PROFILE").unwrap_or_else(|_| "stress".into());
        let (cpu_limit, ram_limit) = match profile.as_str() {
            "default" => (25, 1024),
            "cpu" | "active" => (1, 65536),
            _ => (5, 384),
        };
        let page = |role: &str, i: usize| {
            let marker = if i == 0 { "red" } else { "blue" };
            let load = match profile.as_str() {
                "active" if i + 1 < count => "idle",
                "active" | "cpu" => "busy",
                _ => "",
            };
            format!("{url}?{role}&{marker}&{load}")
        };
        lock_store(&engine.ctx.store).set_homepage(&page("work", 0));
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
            engine.spawn_tab(&page(role, i), 1100., 720.).unwrap();
            until!(!engine.tabs[i].loading && engine.tabs[i].title == "Fixture");
        }
        let command = json!({"cmd":"energy","action":"configure","budget":{"mode":mode,"cpu":cpu_limit,"ram":ram_limit,"discard":auto}});
        engine.energy_command(&json!({"action":"open"}));
        engine.handle_event(AppEvent::Chrome(command.to_string()));
        engine.energy_command(&json!({"action":"close"}));
        if display == "minimized" {
            engine.spawner.window_action("minimize");
        }
        let external = mode == "normal" && profile == "default";
        if external {
            assert!(engine.meter.is_none());
            println!("ROOT {}", std::process::id());
        } else if engine.meter.is_none() {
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
        let last = samples.last().copied();
        let cpu: Vec<_> = samples
            .iter()
            .rev()
            .take(10)
            .filter_map(|s| s.cpu)
            .collect();
        assert!(external || (!cpu.is_empty() && last.is_some_and(|s| !s.partial)));
        let cpu = (!cpu.is_empty()).then(|| cpu.iter().sum::<f64>() / cpu.len() as f64);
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
        let mut animation = Value::Null;
        let mut transfer = Value::Null;
        let mut switch_us = Vec::new();
        let mut visible_us = Vec::new();
        let mut restored_us = Vec::new();
        let mut resize_us = Vec::new();
        let mut read_us = Vec::new();
        if visible && count > 1 {
            use windows::Win32::{
                Foundation::POINT,
                Graphics::Gdi::{ClientToScreen, GetDC, GetPixel, ReleaseDC},
            };
            use wry::WebViewExtWindows;
            let hwnd = engine.chrome.as_ref().unwrap().hwnd();
            // Read only the fixture marker, never store desktop images.
            let mut marker = |red: bool| {
                let mut pt = POINT {
                    x: (550. * scale) as i32,
                    y: (360. * scale) as i32,
                };
                let start = Instant::now();
                // SAFETY: hwnd belongs to this loop. Each DC is released synchronously.
                let pixel = unsafe {
                    assert!(ClientToScreen(hwnd, &mut pt).as_bool());
                    let dc = GetDC(None);
                    let color = GetPixel(dc, pt.x, pt.y).0;
                    ReleaseDC(None, dc);
                    color
                };
                read_us.push(start.elapsed().as_micros() as u64);
                let r = pixel & 255;
                let b = (pixel >> 16) & 255;
                if red {
                    r > 200 && b < 50
                } else {
                    b > 200 && r < 50
                }
            };
            until!(marker(true));
            macro_rules! chrome_value {
                ($script:expr) => {{
                    let (send, recv) = mpsc::channel();
                    engine
                        .chrome
                        .as_ref()
                        .unwrap()
                        .evaluate_script_with_callback($script, move |s| {
                            let _ = send.send(s);
                        })
                        .unwrap();
                    let mut answer;
                    until!({
                        answer = recv.try_recv().ok();
                        answer.is_some()
                    });
                    serde_json::from_str::<Value>(&answer.unwrap()).unwrap()
                }};
            }
            // Sample one payload outside the timed loop.
            chrome_value!(
                r#"(() => {
                const ui=window.__low, original=ui.selectTab;
                window.fullBytes=new TextEncoder().encode(JSON.stringify(ui.state)).length;
                ui.selectTab=function(change){
                    window.changeBytes=new TextEncoder().encode(JSON.stringify(change)).length;
                    ui.selectTab=original;
                    original.call(this,change);
                };
                return true;
            })()"#
            );
            engine.switch_tab(count as u64);
            until!(marker(false));
            transfer = chrome_value!("[window.fullBytes,window.changeBytes]");
            engine.switch_tab(1);
            until!(marker(true));
            for i in 0..100 {
                let red = i % 2 == 1;
                let now = Instant::now();
                engine.switch_tab(if red { 1 } else { count as u64 });
                switch_us.push(now.elapsed().as_micros() as u64);
                while !marker(red) {
                    assert!(now.elapsed() < Duration::from_secs(3), "fixture obscured");
                    events.pump_events(Some(Duration::ZERO), |_, _| {});
                    for event in rx.try_iter() {
                        engine.handle_event(event);
                    }
                }
                visible_us.push(now.elapsed().as_micros() as u64);
            }
            chrome_value!(
                r#"(() => {
                const times=window.frameTimes=[];
                window.tracking=true;
                requestAnimationFrame(function tick(t){
                    if(window.tracking){times.push(t);requestAnimationFrame(tick)}
                });
                return true;
            })()"#
            );
            for i in 0..100 {
                let now = Instant::now();
                engine.layout(1100. - (i % 2) as f64, 720.);
                resize_us.push(now.elapsed().as_micros() as u64);
                events.pump_events(Some(Duration::ZERO), |_, _| {});
            }
            engine.layout(1100., 720.);
            animation = chrome_value!(
                r#"(() => {
                window.tracking=false;
                const dt=frameTimes.slice(1).map((t,i)=>t-frameTimes[i]).sort((a,b)=>a-b);
                return [dt.length,dt[Math.ceil(dt.length*.95)-1],dt];
            })()"#
            );
        }
        if std::env::var("LOW_RESTORE").as_deref() == Ok("1") {
            assert_eq!(mode, "normal");
            assert!(count > 1);
            for _ in 0..100 {
                engine.switch_tab(count as u64);
                engine.energy_command(&json!({"action":"open"}));
                let document = engine.tabs[0].document;
                engine.energy_command(
                    &json!({"action":"discard","id":1,"confirmed":true,"document":document}),
                );
                until!(engine.pending.is_none());
                assert!(engine.tabs[0].view.is_none(), "fixture was not discarded");
                engine.energy_command(&json!({"action":"close"}));
                let now = Instant::now();
                engine.switch_tab(1);
                until!(!engine.tabs[0].loading);
                evaluate!(
                    0,
                    "document.title==='Fixture' && document.readyState==='complete'"
                );
                restored_us.push(now.elapsed().as_micros() as u64);
                assert_eq!(
                    engine.tabs.iter().filter(|t| t.view.is_some()).count(),
                    count
                );
            }
            evaluate!(1, "document.querySelector('textarea').value==='draft'");
            evaluate!(2,"!document.querySelector('video').paused && document.querySelector('video').currentTime>0");
        }
        let late_frames = refresh.filter(|hz| *hz > 0).and_then(|hz| {
            let threshold = 1_500_000. / f64::from(hz);
            Some(
                animation
                    .get(2)?
                    .as_array()?
                    .iter()
                    .filter(|v| v.as_f64().is_some_and(|ms| ms > threshold))
                    .count(),
            )
        });
        let percentiles = |v: &mut Vec<u64>| {
            v.sort_unstable();
            [50, 95].map(|p| {
                v.get((v.len() * p).div_ceil(100).saturating_sub(1))
                    .copied()
            })
        };
        let [switch50, switch95] = percentiles(&mut switch_us);
        let [frame50, frame95] = percentiles(&mut visible_us);
        let [resize50, resize95] = percentiles(&mut resize_us);
        let [restore50, restore95] = percentiles(&mut restored_us);
        let [read50, read95] = percentiles(&mut read_us);
        let result = json!({
            "restore_js50_us":restore50,"restore_js95_us":restore95,
            "full_bytes":transfer[0],"selection_bytes":transfer[1],
            "raf_count":animation[0],"raf95_ms":animation[1],"raf_late":late_frames,
            "switch50_us":switch50,"switch95_us":switch95,
            "frame50_us":frame50,"frame95_us":frame95,
            "resize50_us":resize50,"resize95_us":resize95,
            "read50_us":read50,"read95_us":read95,
            "profile":profile,"display":display,"scale":scale,"refresh_mhz":refresh,
            "mode":mode,"tabs":count,"cpu":cpu,"mib":last.map(|s|s.mib),
            "processes":last.map(|s|s.count),"discarded":asleep,"paused":paused,
            "target":was,"return_ms":return_ms,"start_ms":start_ms,"seconds":seconds,"auto":auto
        });
        println!("RESULT {result}");
        assert!(external || measured || !samples.is_empty());
        drop(stop);
        worker.join().unwrap();
        return;
    }
    engine.start(1100., 720.).unwrap();
    until!(!engine.tabs[0].loading);
    let id = engine.spawn_tab(&url, 1100., 720.).unwrap();
    until!(!engine.tabs[1].loading && engine.tabs[1].title == "Тестовая страница");
    macro_rules! chrome_check {
        ($script:expr) => {{
            let (send, recv) = mpsc::channel();
            engine
                .chrome
                .as_ref()
                .unwrap()
                .evaluate_script_with_callback($script, move |v| {
                    let _ = send.send(v);
                })
                .unwrap();
            let mut answer;
            until!({
                answer = recv.try_recv().ok();
                answer.is_some()
            });
            assert_eq!(answer.as_deref(), Some("true"), "{}", $script);
        }};
    }
    chrome_check!("(window.firstNode=document.querySelector('[data-id=\"1\"]'))!==null");
    engine.switch_tab(1);
    chrome_check!("window.firstNode===document.querySelector('.tab.active') && firstNode.getAttribute('aria-selected')==='true' && document.querySelectorAll('.tab.active').length===1 && window.__low.state.active===1");
    engine.layout(1090., 710.);
    engine.layout(1100., 720.);
    for edge in ["left", "right", "bottom", "top"] {
        engine.handle_event(AppEvent::Chrome(
            json!({"cmd":"tab-layout","value":{
                "edge":edge,"compact":true,"sidebar_width":240,"tab_width":140
            }})
            .to_string(),
        ));
        engine.invalidate_bounds();
        assert_eq!(engine.tabs[0].bounds, Some(engine.page_bounds(1100., 720.)));
        assert_eq!(engine.tabs[1].bounds, None);
    }
    chrome_check!(
        r#"(() => {
        const state=structuredClone(window.__low.state);
        state.tabs[1].paused=true;
        window.__low.update(state);
        return document.querySelectorAll('.glyph')[1].textContent==='Ⅱ';
    })()"#
    );
    engine.switch_tab(id);
    chrome_check!("document.querySelector('.active .glyph').textContent!=='Ⅱ' && document.activeElement!==firstNode");
    chrome_check!("firstNode.isConnected && firstNode.getAttribute('aria-selected')==='false' && window.__low.state.active===2");
    chrome_check!("(window.__low.state.active=0)===0");
    engine.switch_tab(1);
    // Mismatched selection must request and apply a complete snapshot.
    chrome_ready.set(false);
    until!(chrome_ready.get());
    chrome_check!("window.__low.state.active===1 && firstNode.isConnected");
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
