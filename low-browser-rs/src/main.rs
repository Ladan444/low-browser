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
mod energy;
mod engine;
#[cfg(windows)]
mod meter;
mod model;
mod pages;
mod privacy;
mod resolve;
mod store;
#[cfg(all(windows, target_arch = "x86_64"))]
mod update;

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
         Использование: low-browser [--portable] [--low-preview] [--native-frame] [--help] [--version]\n\n\
         --portable   хранить данные в подпапке data/ рядом с исполняемым файлом\n\
         --low-preview   открыть доступ к демонстрации low://energy\n\
         --print-energy-preview   вывести HTML панели без запуска окна\n\
         --native-frame  системная рамка Windows\n\
         --help       эта справка\n\
         --version    версия\n\n\
         Каталог данных: %APPDATA%\\low-browser (Windows),\n\
                         ~/Library/Application Support/low-browser (macOS),\n\
                         ~/.local/share/low-browser (Linux),\n\
                         либо LOW_BROWSER_DATA, либо data/ рядом с .exe.\n\n\
         Справка внутри браузера: введите /help в адресной строке."
    );
}

fn main() {
    let mut portable = false;
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "--portable" => portable = true,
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
            "--version" | "-V" => {
                prepare_cli_output();
                println!("low-browser {VERSION}");
                return;
            }
            other => {
                prepare_cli_output();
                eprintln!("Ошибка: неизвестный параметр {other}. См. --help");
                std::process::exit(2);
            }
        }
    }
    if portable {
        // Переносимый режим: данные рядом с исполняемым файлом.
        // Безопасно вызывать ДО первого обращения к каталогу данных.
        std::env::set_var("LOW_BROWSER_PORTABLE", "1");
    }

    let session = session_id();

    #[cfg(target_os = "linux")]
    backend_linux::run(session);
    #[cfg(not(target_os = "linux"))]
    backend_winit::run(session);
}
