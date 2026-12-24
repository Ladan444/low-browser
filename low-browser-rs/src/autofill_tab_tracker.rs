//! Test-only revocation observer. An epoch witness is NOT proof of TLS,
//! committed top-frame, context identity, or authorization. No Vault users.
use std::{cell::Cell, rc::Rc};

#[derive(Clone)]
struct Epoch(Rc<Cell<Option<u64>>>);
impl Epoch {
    fn new() -> Self {
        Self(Rc::new(Cell::new(Some(0))))
    }
    fn revoke(&self) {
        self.0.set(self.0.get().and_then(|n| n.checked_add(1)));
    }
    fn witness(&self) -> Witness {
        Witness {
            epoch: self.clone(),
            generation: self.0.get(),
        }
    }
    fn poison(&self) {
        self.0.set(None);
    }
}
pub(crate) struct Witness {
    epoch: Epoch,
    generation: Option<u64>,
}
impl Witness {
    pub(crate) fn unchanged(&self) -> bool {
        self.generation.is_some() && self.epoch.0.get() == self.generation
    }
}
pub(crate) struct Tracker {
    epoch: Epoch,
    // Clone of native view handle, not a borrow of the enclosing TabView.
    _native: platform::Observer,
}
impl Tracker {
    pub(crate) fn attach(view: &wry::WebView) -> Option<Self> {
        let epoch = Epoch::new();
        let native = platform::Observer::attach(view, epoch.clone())?;
        Some(Self {
            epoch,
            _native: native,
        })
    }
    pub(crate) fn witness(&self) -> Witness {
        self.epoch.witness()
    }
    pub(crate) fn revoke(&self) {
        self.epoch.revoke();
    }
}
impl Drop for Tracker {
    fn drop(&mut self) {
        // Any outstanding witness stays revoked after native callbacks detach.
        self.epoch.poison();
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use super::*;
    use webkit2gtk::{
        glib::{self, prelude::ObjectExt},
        WebViewExt,
    };
    use wry::WebViewExtUnix;
    pub(super) struct Observer {
        web: webkit2gtk::WebView,
        handlers: Vec<glib::SignalHandlerId>,
    }
    impl Observer {
        pub(super) fn attach(view: &wry::WebView, epoch: Epoch) -> Option<Self> {
            let web = view.webview();
            let e = epoch.clone();
            let a = web.connect_load_changed(move |_, _| e.revoke());
            let e = epoch.clone();
            let b = web.connect_uri_notify(move |_| e.revoke());
            let e = epoch.clone();
            let c = web.connect_load_failed(move |_, _, _, _| {
                e.revoke();
                false
            });
            let e = epoch.clone();
            let d = web.connect_load_failed_with_tls_errors(move |_, _, _, _| {
                e.revoke();
                false
            });
            let f = web.connect_web_process_terminated(move |_, _| epoch.revoke());
            Some(Self {
                web,
                handlers: vec![a, b, c, d, f],
            })
        }
    }
    impl Drop for Observer {
        fn drop(&mut self) {
            for id in self.handlers.drain(..) {
                self.web.disconnect(id);
            }
        }
    }
}
#[cfg(windows)]
mod platform {
    use super::*;
    use webview2_com::ServerCertificateErrorDetectedEventHandler;
    use webview2_com::{
        ContentLoadingEventHandler,
        Microsoft::Web::WebView2::Win32::{ICoreWebView2, ICoreWebView2_14},
        NavigationCompletedEventHandler, NavigationStartingEventHandler, ProcessFailedEventHandler,
        SourceChangedEventHandler,
    };
    use windows::core::Interface;
    use wry::WebViewExtWindows;
    pub(super) struct Observer {
        core: ICoreWebView2,
        tokens: [Option<i64>; 5],
        certificate: Option<(ICoreWebView2_14, i64)>,
    }
    impl Observer {
        pub(super) fn attach(view: &wry::WebView, epoch: Epoch) -> Option<Self> {
            let mut observer = Self {
                core: view.webview(),
                tokens: [None; 5],
                certificate: None,
            };
            macro_rules! watch {
                ($slot:expr, $handler:ident, $add:ident) => {{
                    let e = epoch.clone();
                    let callback = $handler::create(Box::new(move |_, _| {
                        e.revoke();
                        Ok(())
                    }));
                    let mut token = 0;
                    unsafe { observer.core.$add(&callback, &mut token) }.ok()?;
                    observer.tokens[$slot] = Some(token);
                }};
            }
            watch!(0, NavigationStartingEventHandler, add_NavigationStarting);
            watch!(1, NavigationCompletedEventHandler, add_NavigationCompleted);
            watch!(2, SourceChangedEventHandler, add_SourceChanged);
            watch!(3, ProcessFailedEventHandler, add_ProcessFailed);
            watch!(4, ContentLoadingEventHandler, add_ContentLoading);
            let certificate: ICoreWebView2_14 = observer.core.cast().ok()?;
            let callback =
                ServerCertificateErrorDetectedEventHandler::create(Box::new(move |_, _| {
                    epoch.revoke();
                    // Observe only; never override native certificate policy.
                    Ok(())
                }));
            let mut token = 0;
            unsafe { certificate.add_ServerCertificateErrorDetected(&callback, &mut token) }
                .ok()?;
            observer.certificate = Some((certificate, token));
            Some(observer)
        }
    }
    impl Drop for Observer {
        fn drop(&mut self) {
            macro_rules! unwatch {
                ($slot:expr, $remove:ident) => {
                    if let Some(token) = self.tokens[$slot].take() {
                        let _ = unsafe { self.core.$remove(token) };
                    }
                };
            }
            unwatch!(0, remove_NavigationStarting);
            unwatch!(1, remove_NavigationCompleted);
            unwatch!(2, remove_SourceChanged);
            unwatch!(3, remove_ProcessFailed);
            unwatch!(4, remove_ContentLoading);
            if let Some((certificate, token)) = self.certificate.take() {
                let _ = unsafe { certificate.remove_ServerCertificateErrorDetected(token) };
            }
        }
    }
}
#[test]
fn revoked_even_if_epoch_exhausted_or_owner_replaced() {
    let epoch = Epoch::new();
    let first = epoch.witness();
    assert!(first.unchanged());
    epoch.revoke();
    assert!(!first.unchanged());
    let last = epoch.witness();
    epoch.poison();
    epoch.revoke();
    assert!(!last.unchanged());
    assert!(!epoch.witness().unchanged());
    epoch.0.set(Some(u64::MAX));
    let last = epoch.witness();
    epoch.revoke();
    assert!(!last.unchanged());
    assert!(!epoch.witness().unchanged());
}
