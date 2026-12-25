//! LOW-BROWSER — тихий терминальный браузер на чистом Rust.
//! Родной брат low-cli-agent: тот же котик, тот же low:~$, та же честность.
//!
//! Рендеринг страницы выполняет системный движок ОС через wry
//! (WebView2 на Windows — Chromium; WKWebView на macOS; WebKitGTK на Linux).
//! Весь интерфейс, вкладки, история, закладки и блокировка — на Rust.

// The packaged desktop binary must not allocate a console on ordinary launch.
#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

mod appearance;
mod assets;
mod bookmark_import;
mod css_extension;
mod energy;
mod engine;
mod home_media;
mod ipc_policy;
#[cfg(target_os = "linux")]
mod linux_meter;
#[cfg(target_os = "linux")]
mod linux_runtime;
#[cfg(windows)]
mod meter;
mod model;
mod native_shortcuts;
mod pages;
mod password_generator;
mod password_import;
mod privacy;
#[cfg(all(test, any(windows, target_os = "linux")))]
mod profile_webview_test;
mod profiles;
mod resolve;
mod store;
#[cfg(all(windows, target_arch = "x86_64"))]
mod update;
mod vault;
mod vault_native;
#[cfg(windows)]
mod windows_shutdown;
mod zapret_info;

#[cfg(target_os = "linux")]
mod backend_linux;
#[cfg(not(target_os = "linux"))]
mod backend_winit;

use std::time::{SystemTime, UNIX_EPOCH};

const VERSION: &str = env!("CARGO_PKG_VERSION");

static LOW_PREVIEW: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
fn preview_enabled() -> bool {
    *LOW_PREVIEW.get_or_init(|| std::env::args_os().any(|arg| arg == "--low-preview"))
}
fn custom_frame() -> bool {
    static CUSTOM: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *CUSTOM.get_or_init(|| cfg!(windows) && !std::env::args_os().any(|arg| arg == "--native-frame"))
}

fn session_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("LW-{:06X}", (nanos % 0xFF_FFFF) as u64)
}

// A GUI-subsystem process can inherit redirected standard handles, or have
// none. Only the CLI paths attach to an existing parent console; never
// allocate a new console (including when launched by Explorer).
fn prepare_cli_output() {
    #[cfg(windows)]
    {
        use windows::Win32::System::Console::{
            AttachConsole, GetStdHandle, SetStdHandle, ATTACH_PARENT_PROCESS, STD_ERROR_HANDLE,
            STD_OUTPUT_HANDLE,
        };

        // SAFETY: this runs before any output and before the browser creates
        // threads. We borrow the process standard handles without closing them.
        unsafe {
            let stdout = GetStdHandle(STD_OUTPUT_HANDLE)
                .ok()
                .filter(|handle| !handle.is_invalid());
            let stderr = GetStdHandle(STD_ERROR_HANDLE)
                .ok()
                .filter(|handle| !handle.is_invalid());
            if stdout.is_some() && stderr.is_some() {
                return;
            }
            if AttachConsole(ATTACH_PARENT_PROCESS).is_ok() {
                // Attaching can replace the handle table. Retain the handles
                // supplied by the caller so output redirection still works.
                if let Some(handle) = stdout {
                    let _ = SetStdHandle(STD_OUTPUT_HANDLE, handle);
                }
                if let Some(handle) = stderr {
                    let _ = SetStdHandle(STD_ERROR_HANDLE, handle);
                }
            }
        }
    }
}

fn print_help() {
    println!(
        "LOW-BROWSER v{VERSION} — тихий терминальный браузер\n\n\
         Использование: low-browser [--portable] [--low-preview] [--native-frame] [--profile ИМЯ | --temporary-profile] [--help] [--version]\n\n\
         --portable   хранить данные в подпапке data/ рядом с исполняемым файлом\n\
         --low-preview   открыть доступ к демонстрации low://energy\n\
         --print-energy-preview   вывести HTML панели без запуска окна\n\
         --native-frame  системная рамка Windows\n\
         --profile ИМЯ  отдельное локальное окно профиля (default — основной)\n\
         --temporary-profile  временное изолированное окно, удаляемое при закрытии\n\
         --help       эта справка\n\
         --version    версия\n\n\
         Каталог данных: %APPDATA%\\low-browser (Windows),\n\
                         ~/Library/Application Support/low-browser (macOS),\n\
                         ~/.local/share/low-browser (Linux),\n\
                         либо LOW_BROWSER_DATA, либо data/ рядом с .exe.\n\n\
         Справка внутри браузера: введите /help в адресной строке."
    );
}

fn argument_error(message: &str) -> ! {
    prepare_cli_output();
    eprintln!("Ошибка: {message}. См. --help");
    std::process::exit(2)
}

pub(crate) fn startup_error(message: &str) -> ! {
    eprintln!("Ошибка: {message}");
    #[cfg(windows)]
    {
        use windows::core::HSTRING;
        use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
        // SAFETY: local, synchronous error dialog; no existing window is required.
        unsafe {
            MessageBoxW(
                None,
                &HSTRING::from(message),
                &HSTRING::from("LOW-BROWSER"),
                MB_OK | MB_ICONERROR,
            );
        }
    }
    #[cfg(target_os = "linux")]
    if gtk::init().is_ok() {
        use gtk::prelude::*;
        let dialog = gtk::MessageDialog::builder()
            .title("LOW-BROWSER")
            .text(message)
            .message_type(gtk::MessageType::Error)
            .buttons(gtk::ButtonsType::Ok)
            .modal(true)
            .build();
        dialog.run();
        dialog.close();
    }
    profiles::shutdown();
    std::process::exit(1)
}

fn main() {
    let mut portable = false;
    let mut selection = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--portable" => portable = true,
            "--profile" => {
                if selection.is_some() {
                    argument_error("выберите только один профиль");
                }
                let id = args
                    .next()
                    .unwrap_or_else(|| argument_error("после --profile укажите имя"));
                selection =
                    Some(profiles::Selection::from_id(&id).unwrap_or_else(|e| argument_error(&e)));
            }
            "--temporary-profile" => {
                if selection.is_some() {
                    argument_error("выберите только один профиль");
                }
                selection = Some(profiles::Selection::Temporary);
            }
            "--low-preview" | "--native-frame" => (),
            "--print-energy-preview" => {
                prepare_cli_output();
                println!("{}", energy::preview());
                return;
            }
            "--help" | "-h" => {
                prepare_cli_output();
                print_help();
                return;
            }
            #[cfg(target_os = "linux")]
            "--linux-runtime-capability" => {
                println!("{}", linux_runtime::report());
                return;
            }
            "--version" | "-V" => {
                prepare_cli_output();
                println!("low-browser {VERSION}");
                return;
            }
            other => {
                argument_error(&format!("неизвестный параметр {other}"));
            }
        }
    }
    #[cfg(target_os = "linux")]
    if !linux_runtime::can_start() {
        startup_error("Несовместимый WebKitGTK. Используйте совместимую сборку LOW; системный движок не изменён.");
    }
    if portable {
        // Переносимый режим: данные рядом с исполняемым файлом.
        // Безопасно вызывать ДО первого обращения к каталогу данных.
        std::env::set_var("LOW_BROWSER_PORTABLE", "1");
    }

    if let Err(error) = profiles::initialize(
        &store::base_config_dir(),
        selection.unwrap_or(profiles::Selection::Default),
    ) {
        startup_error(&error);
    }
    let session = session_id();

    #[cfg(target_os = "linux")]
    backend_linux::run(session);
    #[cfg(not(target_os = "linux"))]
    backend_winit::run(session);
}
