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
        eprintln!("Ошибка: не удалось инициализировать GTK: {error}");
        std::process::exit(1);
    }

    let event_loop = EventLoopBuilder::<AppEvent>::with_user_event().build();
    let window = match WindowBuilder::new()
        .with_title("LOW-BROWSER")
        .with_inner_size(LogicalSize::new(1280.0_f64, 800.0_f64))
        .with_min_inner_size(LogicalSize::new(760.0_f64, 480.0_f64))
        .build(&event_loop)
    {
        Ok(window) => window,
        Err(error) => {
            eprintln!("Ошибка: не удалось создать окно: {error}");
            std::process::exit(1);
        }
    };

    use tao::platform::unix::WindowExtUnix;
    let vbox = match window.default_vbox() {
        Some(vbox) => vbox,
        None => {
            eprintln!("Ошибка: tao вернул пустое окно без vbox");
            std::process::exit(1);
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

    let web_context = WebContext::new(Some(crate::store::config_dir().join("webview")));
    let spawner = GtkSpawner { fixed, web_context };
    let mut engine = Engine::new(Box::new(spawner), session, proxy_arc);
    if let Err(error) = engine.start(logical.width.max(1.0), logical.height.max(1.0)) {
        eprintln!("Ошибка: не удалось создать webview: {error}");
        std::process::exit(1);
    }

    let mut scale_factor = scale;
    let mut engine = Some(engine);
    // Окно должно жить столько же, сколько цикл: дочерние webview — его gtk-виджеты.
    let window = window;
    event_loop.run(move |event, _, control_flow| {
        let _keep_alive = &window;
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

/// Создаёт webview внутри gtk::Fixed; WebContext общий у всех вкладок.
struct GtkSpawner {
    fixed: gtk::Fixed,
    web_context: WebContext,
}

impl ChildSpawner for GtkSpawner {
    fn spawn_chrome(&mut self, ctx: &SpawnCtx, bounds: Rect) -> wry::Result<wry::WebView> {
        build_chrome_builder(ctx, bounds).build_gtk(&self.fixed)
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
        build_tab_builder(ctx, builder, tab_id, url, bounds, visible).build_gtk(&self.fixed)
    }
}
