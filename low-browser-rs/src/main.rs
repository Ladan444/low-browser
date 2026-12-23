//! LOW-BROWSER — тихий терминальный браузер на чистом Rust.
//! Родной брат low-cli-agent: тот же котик, тот же low:~$, та же честность.
//!
//! Рендеринг страницы выполняет системный движок ОС через wry
//! (WebView2 на Windows — Chromium; WKWebView на macOS; WebKitGTK на Linux).
//! Весь интерфейс, вкладки, история, закладки и блокировка — на Rust.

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
                println!("{}", energy::preview());
                return;
            }
            "--help" | "-h" => {
                print_help();
                return;
            }
            "--version" | "-V" => {
                println!("low-browser {VERSION}");
                return;
            }
            other => {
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
