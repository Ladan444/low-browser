//! Wait for the browser processes belonging to our WebViews to finish their
//! normal shutdown. Never terminate a process or wait on an unrelated PID.
//!
//! Microsoft documents BrowserProcessExited as the synchronization point for
//! UDF cleanup or creating a fresh environment. A process handle also confirms
//! that the exact original browser process exited (not a reused numeric PID).
use std::{
    cell::Cell,
    collections::HashSet,
    rc::Rc,
    time::{Duration, Instant},
};
use webview2_com::{
    BrowserProcessExitedEventHandler,
    Microsoft::Web::WebView2::Win32::{
        ICoreWebView2Environment5, COREWEBVIEW2_BROWSER_PROCESS_EXIT_KIND_NORMAL,
    },
};
use windows::{
    core::Interface,
    Win32::{
        Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0},
        System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE},
        UI::WindowsAndMessaging::{
            DispatchMessageW, PeekMessageW, TranslateMessage, MSG, PM_REMOVE, WM_QUIT,
        },
    },
};
use wry::{WebView, WebViewExtWindows};

struct Process {
    handle: HANDLE,
    subscription: Option<(ICoreWebView2Environment5, i64, Rc<Cell<Option<bool>>>)>,
}

impl Drop for Process {
    fn drop(&mut self) {
        unsafe {
            if let Some((environment, token, _)) = &self.subscription {
                let _ = environment.remove_BrowserProcessExited(*token);
            }
            let _ = CloseHandle(self.handle);
        }
    }
}

pub struct BrowserExit {
    processes: Vec<Process>,
    incomplete: bool,
}

impl BrowserExit {
    pub fn capture<'a>(views: impl Iterator<Item = &'a WebView>) -> Self {
        let mut ids = HashSet::new();
        let mut this = Self {
            processes: Vec::new(),
            incomplete: false,
        };
        for view in views {
            let mut pid = 0;
            if unsafe { view.webview().BrowserProcessId(&mut pid) }.is_err() || pid == 0 {
                this.incomplete = true;
                continue;
            }
            if !ids.insert(pid) {
                continue;
            }
            let handle = match unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) } {
                Ok(handle) => handle,
                Err(_) => {
                    this.incomplete = true;
                    continue;
                }
            };
            let subscription = view
                .environment()
                .cast::<ICoreWebView2Environment5>()
                .ok()
                .and_then(|environment| {
                    let event = Rc::new(Cell::new(None));
                    let signal = event.clone();
                    let callback =
                        BrowserProcessExitedEventHandler::create(Box::new(move |_, args| {
                            let mut kind = Default::default();
                            let normal = args.is_some_and(|a| {
                                unsafe { a.BrowserProcessExitKind(&mut kind) }.is_ok()
                                    && kind == COREWEBVIEW2_BROWSER_PROCESS_EXIT_KIND_NORMAL
                            });
                            signal.set(Some(normal));
                            Ok(())
                        }));
                    let mut token = 0;
                    if unsafe { environment.add_BrowserProcessExited(&callback, &mut token) }
                        .is_ok()
                    {
                        Some((environment, token, event))
                    } else {
                        None
                    }
                });
            this.processes.push(Process {
                handle,
                subscription,
            });
        }
        this
    }

    pub fn wait(self, timeout: Duration, mut pump: impl FnMut()) -> bool {
        let deadline = Instant::now() + timeout;
        loop {
            let complete = self.processes.iter().all(|p| {
                let exited = unsafe { WaitForSingleObject(p.handle, 0) } == WAIT_OBJECT_0;
                let event_normal = p
                    .subscription
                    .as_ref()
                    .map_or(true, |(_, _, signal)| signal.get() == Some(true));
                exited && event_normal
            });
            if complete {
                return !self.incomplete;
            }
            if Instant::now() >= deadline {
                return false;
            }
            pump();
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

// WebView2's COM event callback is delivered to the creating STA; after winit
// exits, the regular UI pump is gone. Keep this final bounded drain on that
// same thread so the BrowserProcessExited notification can be delivered.
pub fn pump_shutdown_messages() {
    unsafe {
        let mut message = MSG::default();
        for _ in 0..100 {
            if !PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                break;
            }
            if message.message != WM_QUIT {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }
}
