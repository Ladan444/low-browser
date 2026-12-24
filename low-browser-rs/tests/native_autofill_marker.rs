//! Test-only native Wry isolated-world marker gate. No production code,
//! IPC bridge, vault, credentials, or persistent profile integration.
#![cfg(any(windows, target_os = "linux"))]

use serde_json::{json, Value};
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};
use wry::{WebView, WebViewBuilder};

const BOOTSTRAP: &str = include_str!("fixtures/native_autofill_marker.js");
const MARKER: &str = "LOW-SYNTHETIC-MARKER-ONLY";
type Pump<'a> = &'a mut dyn FnMut();

fn wait<T>(rx: &mpsc::Receiver<T>, pump: Pump<'_>, stage: &str) -> T {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Ok(value) = rx.try_recv() {
            return value;
        }
        assert!(
            Instant::now() < deadline,
            "native marker: {stage} timed out"
        );
        pump();
    }
}

fn nonce() -> String {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).unwrap();
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn generic_read_or_fixture_mutation(view: &WebView, script: &str, pump: Pump<'_>) -> Value {
    // All evaluations here are fixed test-only state reads or explicit fixture
    // DOM mutations. The marker transport is exclusively native isolated.
    let (tx, rx) = mpsc::channel();
    view.evaluate_script_with_callback(script, move |v| {
        let _ = tx.send(v);
    })
    .unwrap();
    serde_json::from_str(&wait(&rx, pump, "fixture read")).unwrap()
}

fn document_ready(view: &WebView, href: &str, pump: Pump<'_>) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let state = generic_read_or_fixture_mutation(
            view,
            "({href:location.href,title:document.title,ready:document.readyState,secure:isSecureContext})",
            pump,
        );
        if state
            == json!({"href":href,"title":"LOW synthetic marker fixture","ready":"complete","secure":true})
        {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "native marker did not load expected trusted fixture"
        );
        pump();
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Load {
    Success,
    CertificateRejected,
    OtherError,
}

#[cfg(target_os = "linux")]
mod platform {
    use super::*;
    use javascriptcore::ValueExt;
    use webkit2gtk::{
        gio, glib::prelude::ObjectExt, LoadEvent, TLSErrorsPolicy, UserContentInjectedFrames,
        UserContentManager, UserContentManagerExt, UserScript, UserScriptInjectionTime,
        WebContextExt, WebViewExt,
    };
    use wry::WebViewExtUnix;

    pub struct Native<'a> {
        pub view: &'a WebView,
        manager: UserContentManager,
        world_name: String,
        verification_world_name: String,
        scripts: [UserScript; 2],
    }
    impl<'a> Native<'a> {
        pub fn new(view: &'a WebView, _: Pump<'_>) -> Self {
            let native = view.webview();
            assert_eq!(
                native.context().unwrap().tls_errors_policy(),
                TLSErrorsPolicy::Fail
            );
            // The one-off named eval didn't retain its global in the native
            // runtime. Register the named worlds with WebKit's content manager
            // before loading the fixture, using its document-start API.
            // These are synthetic origins only; no secrets or DOM state are
            // exported, and the marker bootstrap cannot run in an iframe.
            let manager = native
                .user_content_manager()
                .expect("native content manager");
            let world_name = format!("low-test-marker-{}", nonce());
            let verification_world_name = format!("low-test-verify-{}", nonce());
            let origins = json!([
                fixture_origin("LOW_NATIVE_MARKER_A"),
                fixture_origin("LOW_NATIVE_MARKER_B")
            ]);
            let source = format!(
                "if(window===window.top && {origins}.includes(location.origin)){{ {BOOTSTRAP} }}"
            );
            let make = |name| {
                UserScript::for_world(
                    &source,
                    UserContentInjectedFrames::TopFrame,
                    UserScriptInjectionTime::Start,
                    name,
                    &[],
                    &[],
                )
            };
            let scripts = [
                make(world_name.as_str()),
                make(verification_world_name.as_str()),
            ];
            for script in &scripts {
                manager.add_script(script);
            }
            Self {
                view,
                manager,
                world_name,
                verification_world_name,
                scripts,
            }
        }

        pub fn load(&self, href: &str, pump: Pump<'_>) -> Load {
            let native = self.view.webview();
            let (tx, rx) = mpsc::channel();
            let expected = href.to_owned();
            let finish = tx.clone();
            let completed = native.connect_load_changed(move |web, event| {
                if event == LoadEvent::Finished && web.uri().as_deref() == Some(expected.as_str()) {
                    let valid = web.tls_info().is_some_and(|(_, flags)| flags.is_empty());
                    let _ = finish.send(if valid {
                        Load::Success
                    } else {
                        Load::OtherError
                    });
                }
            });
            let expected = href.to_owned();
            let rejected = tx.clone();
            let tls = native.connect_load_failed_with_tls_errors(move |_, uri, _, flags| {
                if uri == expected && !flags.is_empty() {
                    let _ = rejected.send(Load::CertificateRejected);
                }
                false // never grant an exception
            });
            let expected = href.to_owned();
            let failed = native.connect_load_failed(move |_, _, uri, _| {
                if uri == expected {
                    let _ = tx.send(Load::OtherError);
                }
                false
            });
            self.view.load_url(href).unwrap();
            let result = wait(&rx, pump, "WebKitGTK HTTPS load");
            native.disconnect(completed);
            native.disconnect(tls);
            native.disconnect(failed);
            if result == Load::Success {
                assert_eq!(
                    native.context().unwrap().tls_errors_policy(),
                    TLSErrorsPolicy::Fail
                );
                assert!(native.tls_info().is_some_and(|(_, flags)| flags.is_empty()));
                document_ready(self.view, href, pump);
            }
            result
        }

        fn registered_world(&self, name: &str, pump: Pump<'_>) -> String {
            // Distinguish a missing document-start script from mismatched
            // global/Window wrappers in the named evaluation context.
            let presence = self
                .evaluate(
                    name,
                    r#"({
                globalProbe:typeof globalThis.lowMarkerProbe==='function',
                globalConfirm:typeof globalThis.lowMarkerConfirm==='function',
                globalDiagnostics:typeof globalThis.lowMarkerDiagnostics==='function',
                windowProbe:typeof window.lowMarkerProbe==='function',
                windowDiagnostics:typeof window.lowMarkerDiagnostics==='function',
                sameGlobal:globalThis===window
            })"#,
                    pump,
                )
                .expect("WebKitGTK named-world document-start presence");
            eprintln!("[native synthetic marker] registered named-world presence: {presence}");
            assert!(
                presence["globalProbe"] == true
                    && presence["globalConfirm"] == true
                    && presence["globalDiagnostics"] == true,
                "WebKitGTK registered document-start world not accessible via named eval"
            );
            name.to_owned()
        }

        pub fn world(&self, pump: Pump<'_>) -> String {
            self.registered_world(&self.world_name, pump)
        }

        pub fn verification_world(&self, pump: Pump<'_>) -> String {
            self.registered_world(&self.verification_world_name, pump)
        }

        pub fn evaluate(&self, world: &str, script: &str, pump: Pump<'_>) -> Result<Value, String> {
            let (tx, rx) = mpsc::channel();
            self.view.webview().run_javascript_in_world(
                script,
                world,
                None::<&gio::Cancellable>,
                move |response| {
                    let result = response
                        .map_err(|error| error.to_string())
                        .and_then(|value| {
                            value
                                .js_value()
                                .and_then(|v| v.to_json(0))
                                .ok_or_else(|| "missing named-world JSON".to_owned())
                        })
                        .and_then(|value| serde_json::from_str(&value).map_err(|e| e.to_string()));
                    let _ = tx.send(result);
                },
            );
            wait(&rx, pump, "WebKitGTK named-world result")
        }
    }

    impl Drop for Native<'_> {
        fn drop(&mut self) {
            for script in &self.scripts {
                self.manager.remove_script(script);
            }
        }
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use webview2_com::{
        take_pwstr, CallDevToolsProtocolMethodCompletedHandler,
        DevToolsProtocolEventReceivedEventHandler,
        Microsoft::Web::WebView2::Win32::{
            ICoreWebView2DevToolsProtocolEventReceiver, COREWEBVIEW2_WEB_ERROR_STATUS,
            COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_COMMON_NAME_IS_INCORRECT,
            COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_EXPIRED,
            COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_IS_INVALID,
            COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_REVOKED,
        },
        NavigationCompletedEventHandler, NavigationStartingEventHandler,
    };
    use windows::core::{BOOL, HSTRING, PWSTR};
    use wry::WebViewExtWindows;

    pub struct Native<'a> {
        pub view: &'a WebView,
        events: mpsc::Receiver<Value>,
        subscription: ICoreWebView2DevToolsProtocolEventReceiver,
        subscription_token: i64,
    }
    impl<'a> Native<'a> {
        pub fn new(view: &'a WebView, pump: Pump<'_>) -> Self {
            let core = view.webview();
            let (tx, events) = mpsc::channel();
            let subscription = unsafe {
                core.GetDevToolsProtocolEventReceiver(&HSTRING::from(
                    "Runtime.executionContextCreated",
                ))
                .unwrap()
            };
            let handler =
                DevToolsProtocolEventReceivedEventHandler::create(Box::new(move |_, args| {
                    if let Some(args) = args {
                        let mut data = PWSTR::null();
                        unsafe { args.ParameterObjectAsJson(&mut data)? };
                        if let Ok(value) = serde_json::from_str(&take_pwstr(data)) {
                            let _ = tx.send(value);
                        }
                    }
                    Ok(())
                }));
            let mut subscription_token = 0;
            unsafe {
                subscription
                    .add_DevToolsProtocolEventReceived(&handler, &mut subscription_token)
                    .unwrap()
            };
            let this = Self {
                view,
                events,
                subscription,
                subscription_token,
            };
            this.cdp("Runtime.enable", json!({}), pump).unwrap();
            this.cdp("Page.enable", json!({}), pump).unwrap();
            this
        }

        fn cdp(&self, method: &str, params: Value, pump: Pump<'_>) -> Result<Value, String> {
            // Fixed test-only protocol methods. No remote debug port, arbitrary
            // web-content commands, or production command bridge.
            assert!(matches!(
                method,
                "Runtime.enable"
                    | "Page.enable"
                    | "Page.getFrameTree"
                    | "Page.createIsolatedWorld"
                    | "Runtime.evaluate"
            ));
            let (tx, rx) = mpsc::channel();
            let handler = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(
                move |status, data| {
                    let result = status
                        .map_err(|e| format!("CDP native error: {e}"))
                        .and_then(|_| serde_json::from_str(&data).map_err(|e| e.to_string()));
                    let _ = tx.send(result);
                    Ok(())
                },
            ));
            unsafe {
                self.view.webview().CallDevToolsProtocolMethod(
                    &HSTRING::from(method),
                    &HSTRING::from(params.to_string()),
                    &handler,
                )
            }
            .map_err(|e| format!("CDP dispatch error: {e}"))?;
            wait(&rx, pump, "WebView2 CDP")
        }

        pub fn load(&self, href: &str, pump: Pump<'_>) -> Load {
            // Bind successful top-level completion to the native NavigationId
            // of the exact requested URL; an old about:blank completion cannot
            // satisfy this gate.
            let core = self.view.webview();
            let (start_tx, start_rx) = mpsc::channel();
            let expected = href.to_owned();
            let starting = NavigationStartingEventHandler::create(Box::new(move |_, args| {
                if let Some(args) = args {
                    let mut uri = PWSTR::null();
                    let mut id = 0;
                    unsafe {
                        args.Uri(&mut uri)?;
                        args.NavigationId(&mut id)?;
                    }
                    if take_pwstr(uri) == expected {
                        let _ = start_tx.send(id);
                    }
                }
                Ok(())
            }));
            let (done_tx, done_rx) = mpsc::channel();
            let completed = NavigationCompletedEventHandler::create(Box::new(move |_, args| {
                if let Some(args) = args {
                    let mut id = 0;
                    let mut ok = BOOL(0);
                    let mut error = COREWEBVIEW2_WEB_ERROR_STATUS::default();
                    unsafe {
                        args.NavigationId(&mut id)?;
                        args.IsSuccess(&mut ok)?;
                        args.WebErrorStatus(&mut error)?;
                    }
                    let result = if ok.as_bool() {
                        Load::Success
                    } else if matches!(
                        error,
                        COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_COMMON_NAME_IS_INCORRECT
                            | COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_EXPIRED
                            | COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_IS_INVALID
                            | COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_REVOKED
                    ) {
                        Load::CertificateRejected
                    } else {
                        Load::OtherError
                    };
                    let _ = done_tx.send((id, result));
                }
                Ok(())
            }));
            let (mut t1, mut t2) = (0, 0);
            unsafe {
                core.add_NavigationStarting(&starting, &mut t1).unwrap();
                core.add_NavigationCompleted(&completed, &mut t2).unwrap();
            }
            self.view.load_url(href).unwrap();
            let id = wait(&start_rx, pump, "WebView2 matching navigation start");
            let result = loop {
                let (done, result) =
                    wait(&done_rx, pump, "WebView2 matching navigation completion");
                if done == id {
                    break result;
                }
            };
            unsafe {
                core.remove_NavigationStarting(t1).unwrap();
                core.remove_NavigationCompleted(t2).unwrap();
            }
            if result == Load::Success {
                document_ready(self.view, href, pump);
            }
            result
        }

        pub fn world(&self, pump: Pump<'_>) -> String {
            let top = self.cdp("Page.getFrameTree", json!({}), pump).unwrap();
            let frame = top["frameTree"]["frame"]["id"]
                .as_str()
                .expect("native main frame id");
            let name = format!("low-test-marker-{}", nonce());
            let created = self
                .cdp(
                    "Page.createIsolatedWorld",
                    json!({
                        "frameId":frame,"worldName":name,"grantUniveralAccess":false
                    }),
                    pump,
                )
                .unwrap();
            let local = created["executionContextId"]
                .as_i64()
                .expect("native isolated context id");
            let deadline = Instant::now() + Duration::from_secs(20);
            let unique = loop {
                if let Ok(event) = self.events.try_recv() {
                    let context = &event["context"];
                    if context["id"].as_i64() == Some(local)
                        && context["name"].as_str() == Some(&name)
                        && context["auxData"]["frameId"].as_str() == Some(frame)
                        && context["auxData"]["isDefault"] == false
                    {
                        break context["uniqueId"]
                            .as_str()
                            .expect("native unique context id required")
                            .to_owned();
                    }
                }
                assert!(
                    Instant::now() < deadline,
                    "WebView2 isolated unique context correlation failed"
                );
                pump();
            };
            assert_eq!(
                self.evaluate(&unique, &format!("{BOOTSTRAP}\ntrue"), pump)
                    .unwrap(),
                json!(true)
            );
            unique
        }

        pub fn verification_world(&self, pump: Pump<'_>) -> String {
            self.world(pump)
        }

        pub fn evaluate(&self, world: &str, script: &str, pump: Pump<'_>) -> Result<Value, String> {
            let result = self.cdp(
                "Runtime.evaluate",
                json!({
                    "expression":script,"uniqueContextId":world,"silent":true,"returnByValue":true
                }),
                pump,
            )?;
            if result.get("exceptionDetails").is_some() || result.get("result").is_none() {
                return Err("isolated context result absent or exception".into());
            }
            result["result"]
                .get("value")
                .cloned()
                .ok_or_else(|| "isolated context returned no JSON value".into())
        }
    }
    impl Drop for Native<'_> {
        fn drop(&mut self) {
            let _ = unsafe {
                self.subscription
                    .remove_DevToolsProtocolEventReceived(self.subscription_token)
            };
        }
    }
}

use platform::Native;

fn marker_call(
    driver: &Native<'_>,
    world: &str,
    method: &str,
    origin: &str,
    href: &str,
    n: &str,
    pump: Pump<'_>,
) -> Result<Value, String> {
    assert!(matches!(method, "lowMarkerProbe" | "lowMarkerConfirm"));
    let args = [origin, href, n]
        .map(|s| serde_json::to_string(s).unwrap())
        .join(",");
    driver.evaluate(
        world,
        &format!("globalThis.{method}?.({args})===true"),
        pump,
    )
}

fn blank(view: &WebView, pump: Pump<'_>) {
    assert_eq!(
        generic_read_or_fixture_mutation(
            view,
            "Array.from(document.querySelectorAll('input[name=u],input[name=p]')).map(e=>e.value)",
            pump
        ),
        json!(["", ""])
    );
}

fn fixture_origin(key: &str) -> String {
    let raw = std::env::var(key).expect("run through hosted runner fixture script");
    let parsed = url::Url::parse(&raw).unwrap();
    assert_eq!(parsed.scheme(), "https");
    assert_eq!(parsed.host_str(), Some("127.0.0.1"));
    assert!(
        parsed.port().is_some()
            && parsed.path() == "/"
            && parsed.username().is_empty()
            && parsed.password().is_none()
            && parsed.query().is_none()
            && parsed.fragment().is_none()
    );
    assert_eq!(raw, parsed.origin().ascii_serialization());
    raw
}

fn marker_diagnostics(
    driver: &Native<'_>,
    world: &str,
    origin: &str,
    href: &str,
    stage: &str,
    pump: Pump<'_>,
) -> Value {
    let args = [origin, href]
        .map(|s| serde_json::to_string(s).unwrap())
        .join(",");
    let result = driver
        .evaluate(
            world,
            &format!("globalThis.lowMarkerDiagnostics({args})"),
            pump,
        )
        .expect("native isolated diagnostics callback");
    eprintln!("[native synthetic marker] {stage}: {result}");
    result
}

fn exercise(view: &WebView, pump: Pump<'_>) {
    let a = fixture_origin("LOW_NATIVE_MARKER_A");
    let b = fixture_origin("LOW_NATIVE_MARKER_B");
    let bad = fixture_origin("LOW_NATIVE_MARKER_BAD_CERT");
    assert!(a != b && b != bad && a != bad);
    let href = format!("{a}/");
    let driver = Native::new(view, pump);
    assert_eq!(driver.load(&href, pump), Load::Success);
    let world = driver.world(pump);
    assert_eq!(
        generic_read_or_fixture_mutation(view, "typeof globalThis.lowMarkerProbe==='undefined' && typeof window.lowMarkerProbe==='undefined' && typeof window.lowMarkerDiagnostics==='undefined'", pump),
        json!(true)
    );
    let before = marker_diagnostics(
        &driver,
        &world,
        &a,
        &href,
        "before ordinary-world mutation",
        pump,
    );
    assert_eq!(
        before["eligible"],
        json!(true),
        "baseline synthetic form was rejected"
    );
    assert_eq!(generic_read_or_fixture_mutation(view,
        "(()=>{const malicious=()=>{throw Error('ordinary setter')};window.lowMarkerConfirm=()=>{throw Error('ordinary world')};Object.defineProperty(HTMLInputElement.prototype,'value',{set:malicious,configurable:true});return Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value').set===malicious})()",
        pump), json!(true), "fixture main-world setter was not changed");
    let after = marker_diagnostics(
        &driver,
        &world,
        &a,
        &href,
        "after ordinary-world mutation",
        pump,
    );
    assert_eq!(
        after["eligible"],
        json!(true),
        "ordinary-world mutation affected isolated candidate"
    );
    let token = nonce();
    assert_eq!(
        marker_call(&driver, &world, "lowMarkerProbe", &a, &href, &token, pump).unwrap(),
        json!(true)
    );
    assert_eq!(
        marker_call(&driver, &world, "lowMarkerConfirm", &a, &href, &token, pump).unwrap(),
        json!(true)
    );
    let independent_world = driver.verification_world(pump);
    assert_ne!(
        independent_world, world,
        "verification world must be independent"
    );
    assert_eq!(
        driver
            .evaluate(
                &independent_world,
                "Array.from(document.querySelectorAll('input')).map(e=>e.value)",
                pump
            )
            .unwrap(),
        json!([MARKER, MARKER])
    );
    assert_eq!(
        marker_call(&driver, &world, "lowMarkerConfirm", &a, &href, &token, pump).unwrap(),
        json!(false)
    );

    for next in [&a, &b] {
        assert_eq!(driver.load(&href, pump), Load::Success);
        let world = driver.world(pump);
        let token = nonce();
        assert_eq!(
            marker_call(&driver, &world, "lowMarkerProbe", &a, &href, &token, pump).unwrap(),
            json!(true)
        );
        assert_eq!(driver.load(&format!("{next}/"), pump), Load::Success);
        // Old unique context (Windows) must be rejected; old named world
        // (Linux) may exist empty in the new document, but cannot fill.
        let stale = marker_call(&driver, &world, "lowMarkerConfirm", &a, &href, &token, pump);
        assert!(
            matches!(stale, Ok(Value::Bool(false)) | Err(_)),
            "stale document accepted marker"
        );
        blank(view, pump);
    }

    for mutation in [
        "document.querySelector('form').outerHTML=document.querySelector('form').outerHTML",
        "history.pushState({},'', '/other')",
        "document.querySelector('form').action='https://127.0.0.1:1/'",
    ] {
        assert_eq!(driver.load(&href, pump), Load::Success);
        let world = driver.world(pump);
        let token = nonce();
        assert_eq!(
            marker_call(&driver, &world, "lowMarkerProbe", &a, &href, &token, pump).unwrap(),
            json!(true)
        );
        generic_read_or_fixture_mutation(view, &format!("{mutation};true"), pump);
        assert_eq!(
            marker_call(&driver, &world, "lowMarkerConfirm", &a, &href, &token, pump).unwrap(),
            json!(false)
        );
        blank(view, pump);
    }

    for path in ["/ambiguous", "/hidden", "/new-password", "/wrong-action"] {
        let page = format!("{a}{path}");
        assert_eq!(driver.load(&page, pump), Load::Success);
        let world = driver.world(pump);
        let token = nonce();
        assert_eq!(
            marker_call(&driver, &world, "lowMarkerProbe", &a, &page, &token, pump).unwrap(),
            json!(false)
        );
        assert_eq!(
            marker_call(&driver, &world, "lowMarkerConfirm", &a, &page, &token, pump).unwrap(),
            json!(false)
        );
        blank(view, pump);
    }
    let page = format!("{b}/");
    assert_eq!(driver.load(&page, pump), Load::Success);
    let world = driver.world(pump);
    let token = nonce();
    assert_eq!(
        marker_call(&driver, &world, "lowMarkerProbe", &a, &page, &token, pump).unwrap(),
        json!(false)
    );
    blank(view, pump);

    // A wrong nonce consumes the attempt, and same-origin child forms cannot
    // be used as if they were the top-level document's form.
    assert_eq!(driver.load(&href, pump), Load::Success);
    let world = driver.world(pump);
    let token = nonce();
    assert_eq!(
        marker_call(&driver, &world, "lowMarkerProbe", &a, &href, &token, pump).unwrap(),
        json!(true)
    );
    assert_eq!(
        marker_call(
            &driver,
            &world,
            "lowMarkerConfirm",
            &a,
            &href,
            &nonce(),
            pump
        )
        .unwrap(),
        json!(false)
    );
    assert_eq!(
        marker_call(&driver, &world, "lowMarkerConfirm", &a, &href, &token, pump).unwrap(),
        json!(false)
    );
    blank(view, pump);
    let child_only = format!("{a}/iframe-only");
    assert_eq!(driver.load(&child_only, pump), Load::Success);
    let world = driver.world(pump);
    let token = nonce();
    assert_eq!(
        marker_call(
            &driver,
            &world,
            "lowMarkerProbe",
            &a,
            &child_only,
            &token,
            pump
        )
        .unwrap(),
        json!(false)
    );
    assert_eq!(
        marker_call(
            &driver,
            &world,
            "lowMarkerConfirm",
            &a,
            &child_only,
            &token,
            pump
        )
        .unwrap(),
        json!(false)
    );
    assert_eq!(generic_read_or_fixture_mutation(view, "Array.from(document.querySelector('iframe').contentDocument.querySelectorAll('input')).map(e=>e.value)", pump), json!(["",""]));

    // Certificate failures are a mandatory negative native gate, not a generic
    // page error that might accidentally conceal an unsupported TLS fixture.
    assert_eq!(
        driver.load(&format!("{bad}/"), pump),
        Load::CertificateRejected
    );
}

#[test]
#[ignore = "synthetic native GUI and locally trusted disposable hosted-runner HTTPS fixture only"]
fn native_autofill_marker_gate() {
    #[cfg(target_os = "linux")]
    gtk::init().unwrap();
    let root = tempfile::tempdir().unwrap();
    let mut context = wry::WebContext::new(Some(root.path().join("synthetic-profile")));
    let builder = WebViewBuilder::new_with_web_context(&mut context)
        .with_devtools(false)
        .with_visible(true)
        .with_bounds(wry::Rect {
            position: wry::dpi::LogicalPosition::new(0, 0).into(),
            size: wry::dpi::LogicalSize::new(800, 600).into(),
        })
        .with_url("about:blank");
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
                    .with_title("LOW synthetic marker gate")
                    .with_inner_size(winit::dpi::LogicalSize::new(800, 600)),
            )
            .unwrap();
        let view = builder.build_as_child(&window).unwrap();
        exercise(&view, &mut || {
            let _ = events.pump_events(Some(Duration::from_millis(10)), |_, _| {});
        });
        drop(view);
    }
    #[cfg(target_os = "linux")]
    {
        use gtk::prelude::*;
        use wry::WebViewBuilderExtUnix;
        let window = gtk::Window::new(gtk::WindowType::Toplevel);
        window.set_default_size(800, 600);
        let fixed = gtk::Fixed::new();
        window.add(&fixed);
        window.show_all();
        let view = builder.build_gtk(&fixed).unwrap();
        use wry::WebViewExtUnix;
        window.show_all();
        view.set_visible(true).unwrap();
        let native = view.webview();
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            while gtk::events_pending() {
                gtk::main_iteration_do(false);
            }
            let allocation = native.allocation();
            let ready = native.is_visible()
                && native.is_mapped()
                && allocation.width() > 0
                && allocation.height() > 0;
            if ready || Instant::now() >= deadline {
                eprintln!("[native synthetic marker] GTK mapped={}, visible={}, positive_width={}, positive_height={}",
                    native.is_mapped(), native.is_visible(), allocation.width() > 0, allocation.height() > 0);
                assert!(ready, "GTK test widget did not reach actual visible layout");
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        exercise(&view, &mut || {
            while gtk::events_pending() {
                gtk::main_iteration_do(false);
            }
            std::thread::sleep(Duration::from_millis(5));
        });
        drop(view);
        window.close();
    }
}
