//! Backend для Linux: tao + gtk (Fixed-контейнер) + дочерние webview через wry.
//!
//! Особенности платформы:
//!   - X11 поддерживается; под Wayland дочерние webview работают нестабильно —
//!     рекомендуется запускать через XWayland;
//!   - перед построением gtk-виджетов нужен gtk::init();
//!   - события GTK прокачиваются в цикле tao (MainEventsCleared).

use std::sync::Arc;

use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::WindowBuilder;

use gtk::prelude::*;
use wry::dpi::LogicalSize;
use wry::Rect;
use wry::{WebContext, WebViewBuilderExtUnix};

use crate::engine::{
    build_chrome_builder, build_tab_builder, ChildSpawner, CommandOutcome, Engine, SpawnCtx,
};
use crate::model::AppEvent;

pub fn run(session: String) -> ! {
    if let Err(error) = gtk::init() {
        crate::startup_error(&format!("Не удалось инициализировать GTK: {error}"));
    }

    let event_loop = EventLoopBuilder::<AppEvent>::with_user_event().build();
    let window = match WindowBuilder::new()
        .with_title(format!(
            "LOW-BROWSER — {}",
            crate::profiles::active_info().label
        ))
        .with_inner_size(LogicalSize::new(1280.0_f64, 800.0_f64))
        .with_min_inner_size(LogicalSize::new(760.0_f64, 480.0_f64))
        .build(&event_loop)
    {
        Ok(window) => window,
        Err(error) => {
            crate::startup_error(&format!("Не удалось создать окно: {error}"));
        }
    };

    use tao::platform::unix::WindowExtUnix;
    if let Err(error) = set_window_icon(window.gtk_window()) {
        // Missing theme/decoder integration must not block a Linux session.
        eprintln!("Не удалось установить иконку окна: {error}");
    }
    let vbox = match window.default_vbox() {
        Some(vbox) => vbox,
        None => {
            crate::startup_error("tao вернул пустое окно без vbox");
        }
    };
    let fixed = gtk::Fixed::new();
    vbox.pack_start(&fixed, true, true, 0);
    fixed.show_all();

    let scale = window.scale_factor();
    let size = window.inner_size();
    let logical = size.to_logical::<f64>(scale);

    let proxy = event_loop.create_proxy();
    let proxy_arc: Arc<dyn Fn(AppEvent) + Send + Sync> = Arc::new(move |event| {
        let _ = proxy.send_event(event);
    });

    let dir = crate::profiles::active_webview_dir()
        .unwrap_or_else(|| crate::startup_error("Профиль недоступен."));
    let web_context = WebContext::new(Some(dir));
    let chrome_dir = crate::profiles::active_chrome_dir()
        .unwrap_or_else(|| crate::startup_error("Профиль оболочки недоступен."));
    let spawner = GtkSpawner {
        fixed,
        web_context,
        chrome_context: WebContext::new(Some(chrome_dir)),
    };
    let mut engine = Engine::new(Box::new(spawner), session, proxy_arc)
        .unwrap_or_else(|error| crate::startup_error(&error));
    if let Err(error) = engine.start(logical.width.max(1.0), logical.height.max(1.0)) {
        drop(engine);
        crate::startup_error(&format!("Не удалось создать webview: {error}"));
    }

    let mut scale_factor = scale;
    let mut engine = Some(engine);
    // Окно должно жить столько же, сколько цикл: дочерние webview — его gtk-виджеты.
    let window = window;
    event_loop.run(move |event, _, control_flow| {
        let _keep_alive = &window;
        if matches!(event, Event::LoopDestroyed) {
            drop(engine.take());
            crate::profiles::shutdown();
            return;
        }
        *control_flow = ControlFlow::Wait;
        let Some(engine) = engine.as_mut() else {
            *control_flow = ControlFlow::Exit;
            return;
        };

        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                *control_flow = ControlFlow::Exit;
            }
            Event::WindowEvent {
                event: WindowEvent::Resized(size),
                ..
            } => {
                let logical = size.to_logical::<f64>(scale_factor);
                engine.layout(logical.width.max(1.0), logical.height.max(1.0));
            }
            Event::WindowEvent {
                event:
                    WindowEvent::ScaleFactorChanged {
                        scale_factor: new_scale,
                        ..
                    },
                ..
            } => {
                scale_factor = new_scale;
            }
            Event::UserEvent(user_event) => {
                if let CommandOutcome::Exit = engine.handle_event(user_event) {
                    *control_flow = ControlFlow::Exit;
                }
            }
            // Прокачиваем очередь GTK, чтобы webview реагировали.
            Event::MainEventsCleared => {
                while gtk::events_pending() {
                    gtk::main_iteration_do(false);
                }
            }
            _ => {}
        }
    });
}

fn set_window_icon(window: &impl IsA<gtk::Window>) -> Result<(), gtk::glib::Error> {
    let image = gtk::gdk_pixbuf::Pixbuf::from_read(std::io::Cursor::new(include_bytes!(
        "../assets/low-browser-icon.png"
    )))?;
    window.set_icon(Some(&image));
    Ok(())
}

#[cfg(test)]
#[test]
#[ignore = "requires native GTK display"]
fn native_linux_window_icon() {
    gtk::init().unwrap();
    let window = gtk::Window::new(gtk::WindowType::Toplevel);
    set_window_icon(&window).unwrap();
    let icon = window.icon().expect("native GtkWindow icon");
    assert_eq!((icon.width(), icon.height()), (256, 256));
    assert!(icon.has_alpha());
    window.close();
}

/// Создаёт webview внутри gtk::Fixed; WebContext общий у всех вкладок.
struct GtkSpawner {
    fixed: gtk::Fixed,
    web_context: WebContext,
    chrome_context: WebContext,
}

#[cfg(test)]
pub(crate) fn test_spawner(fixed: gtk::Fixed, dir: std::path::PathBuf) -> Box<dyn ChildSpawner> {
    std::fs::create_dir_all(dir.join("sites")).unwrap();
    std::fs::create_dir_all(dir.join("chrome")).unwrap();
    Box::new(GtkSpawner {
        fixed,
        web_context: WebContext::new(Some(dir.join("sites"))),
        chrome_context: WebContext::new(Some(dir.join("chrome"))),
    })
}

impl ChildSpawner for GtkSpawner {
    fn spawn_chrome(&mut self, ctx: &SpawnCtx, bounds: Rect) -> wry::Result<wry::WebView> {
        build_chrome_builder(
            ctx,
            wry::WebViewBuilder::new_with_web_context(&mut self.chrome_context),
            bounds,
        )
        .build_gtk(&self.fixed)
    }

    fn spawn_tab(
        &mut self,
        ctx: &SpawnCtx,
        tab_id: u64,
        url: &str,
        bounds: Rect,
        visible: bool,
    ) -> wry::Result<wry::WebView> {
        let builder = wry::WebViewBuilder::new_with_web_context(&mut self.web_context);
        let view =
            build_tab_builder(ctx, builder, tab_id, url, bounds, visible).build_gtk(&self.fixed)?;
        crate::native_shortcuts::attach(&view, tab_id, Arc::clone(&ctx.proxy))?;
        Ok(view)
    }
}
