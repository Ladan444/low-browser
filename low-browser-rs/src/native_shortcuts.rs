use crate::{ipc_policy::Shortcut, model::AppEvent};
use std::sync::Arc;

#[cfg(windows)]
pub fn attach(
    view: &wry::WebView,
    tab_id: u64,
    proxy: Arc<dyn Fn(AppEvent) + Send + Sync>,
) -> wry::Result<()> {
    use webview2_com::{
        AcceleratorKeyPressedEventHandler,
        Microsoft::Web::WebView2::Win32::{
            COREWEBVIEW2_KEY_EVENT_KIND, COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN,
            COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN, COREWEBVIEW2_PHYSICAL_KEY_STATUS,
        },
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_LWIN, VK_RWIN};
    use wry::WebViewExtWindows;
    let handler = AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else { return Ok(()) };
        let mut kind = COREWEBVIEW2_KEY_EVENT_KIND::default();
        let mut key = 0;
        let mut status = COREWEBVIEW2_PHYSICAL_KEY_STATUS::default();
        unsafe {
            args.KeyEventKind(&mut kind)?;
            if kind != COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN
                && kind != COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN
            {
                return Ok(());
            }
            args.VirtualKey(&mut key)?;
            args.PhysicalKeyStatus(&mut status)?;
            if !status.IsMenuKeyDown.as_bool()
                || GetKeyState(VK_CONTROL.0 as i32) < 0
                || GetKeyState(VK_LWIN.0 as i32) < 0
                || GetKeyState(VK_RWIN.0 as i32) < 0
            {
                return Ok(());
            }
            let Some(shortcut) = Shortcut::from_key(key) else {
                return Ok(());
            };
            args.SetHandled(true)?;
            if !status.WasKeyDown.as_bool() {
                proxy(AppEvent::Shortcut(tab_id, shortcut));
            }
        }
        Ok(())
    }));
    let mut token = 0;
    // Controller owns the event handler for its lifetime. Do not call UI
    // methods inside the synchronous accelerator callback: queue the event.
    unsafe {
        view.controller()
            .add_AcceleratorKeyPressed(&handler, &mut token)
    }
    .map_err(|error| wry::Error::WebView2Error(webview2_com::Error::WindowsError(error)))
}

#[cfg(target_os = "linux")]
pub fn attach(
    view: &wry::WebView,
    tab_id: u64,
    proxy: Arc<dyn Fn(AppEvent) + Send + Sync>,
) -> wry::Result<()> {
    use gtk::{
        gdk::{keys::constants, ModifierType},
        glib::Propagation,
        prelude::*,
    };
    use wry::WebViewExtUnix;
    view.webview().connect_key_press_event(move |_, event| {
        let flags = event.state();
        if !flags.contains(ModifierType::MOD1_MASK)
            || flags.intersects(
                ModifierType::CONTROL_MASK | ModifierType::META_MASK | ModifierType::SUPER_MASK,
            )
        {
            return Propagation::Proceed;
        }
        let key = match event.keyval().to_lower() {
            constants::t => 0x54,
            constants::w => 0x57,
            constants::d => 0x44,
            constants::b => 0x42,
            constants::Left => 0x25,
            constants::Right => 0x27,
            constants::Home => 0x24,
            _ => return Propagation::Proceed,
        };
        if let Some(shortcut) = Shortcut::from_key(key) {
            proxy(AppEvent::Shortcut(tab_id, shortcut));
            return Propagation::Stop;
        }
        Propagation::Proceed
    });
    Ok(())
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn attach(_: &wry::WebView, _: u64, _: Arc<dyn Fn(AppEvent) + Send + Sync>) -> wry::Result<()> {
    Ok(())
}
