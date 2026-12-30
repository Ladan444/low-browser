//! Backend для Windows и macOS: winit 0.30 + дочерние webview через wry.

use std::sync::Arc;

use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy};
use winit::window::{Window, WindowId};
use wry::dpi::LogicalSize;
use wry::Rect;
use wry::WebContext;

use crate::engine::{
    build_chrome_builder, build_tab_builder, ChildSpawner, CommandOutcome, Engine, SpawnCtx,
};
use crate::model::AppEvent;

pub fn run(session: String) -> ! {
    let event_loop = EventLoop::<AppEvent>::with_user_event()
        .build()
        .expect("не удалось создать event loop");
    let proxy = event_loop.create_proxy();
    let mut app = App::new(proxy, session);
    let _ = event_loop.run_app(&mut app);
    #[cfg(all(windows, target_arch = "x86_64"))]
    if let Some(updater) = app
        .engine
        .as_mut()
        .and_then(|engine| engine.updater.as_mut())
    {
        updater.finish();
    }
    #[cfg(windows)]
    let browser_exit = app.engine.as_ref().map(|engine| engine.browser_exit());
    drop(app.engine.take());
    #[cfg(windows)]
    {
        if let Some(exit) = browser_exit {
            let normal = exit.wait(
                std::time::Duration::from_secs(12),
                crate::windows_shutdown::pump_shutdown_messages,
            );
            if !normal {
                // Leave the temporary marker for cleanup on a later launch if
                // the engine did not finish releasing its profile directories.
                crate::profiles::shutdown_deferred();
                std::process::exit(0);
            }
        }
    }
    crate::profiles::shutdown();
    std::process::exit(0);
}

/// Создаёт дочерние webview внутри окна winit; владеет окном и общим WebContext.
struct WinitSpawner {
    window: Window,
    web_context: WebContext,
    chrome_context: WebContext,
}

#[cfg(all(test, windows, target_arch = "x86_64"))]
pub(crate) fn test_spawner(window: Window, dir: std::path::PathBuf) -> Box<dyn ChildSpawner> {
    Box::new(WinitSpawner {
        window,
        web_context: WebContext::new(Some(dir.join("sites"))),
        chrome_context: WebContext::new(Some(dir.join("chrome"))),
    })
}

impl ChildSpawner for WinitSpawner {
    #[cfg(windows)]
    fn maximized(&self) -> bool {
        self.window.is_maximized()
    }
    #[cfg(windows)]
    fn window_action(&self, action: &str) {
        use winit::window::ResizeDirection::*;
        match action {
            "minimize" => self.window.set_minimized(true),
            "maximize" => self.window.set_maximized(!self.window.is_maximized()),
            "move" => {
                let _ = self.window.drag_window();
            }
            _ => {
                let dir = match action {
                    "n" => North,
                    "s" => South,
                    "e" => East,
                    "w" => West,
                    "ne" => NorthEast,
                    "nw" => NorthWest,
                    "se" => SouthEast,
                    "sw" => SouthWest,
                    _ => return,
                };
                if !self.window.is_maximized() {
                    let _ = self.window.drag_resize_window(dir);
                }
            }
        }
    }
    fn spawn_chrome(&mut self, ctx: &SpawnCtx, bounds: Rect) -> wry::Result<wry::WebView> {
        build_chrome_builder(
            ctx,
            wry::WebViewBuilder::new_with_web_context(&mut self.chrome_context),
            bounds,
        )
        .build_as_child(&self.window)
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
        let view = build_tab_builder(ctx, builder, tab_id, url, bounds, visible)
            .build_as_child(&self.window)?;
        crate::native_shortcuts::attach(&view, tab_id, Arc::clone(&ctx.proxy))?;
        Ok(view)
    }
}

struct App {
    proxy: Option<EventLoopProxy<AppEvent>>,
    session: Option<String>,
    engine: Option<Engine>,
    scale_factor: f64,
}

impl App {
    fn new(proxy: EventLoopProxy<AppEvent>, session: String) -> Self {
        Self {
            proxy: Some(proxy),
            session: Some(session),
            engine: None,
            scale_factor: 1.0,
        }
    }
}

impl ApplicationHandler<AppEvent> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.engine.is_some() {
            return; // resumed может вызываться повторно
        }
        let attributes = Window::default_attributes()
            .with_title(format!(
                "LOW-BROWSER — {}",
                crate::profiles::active_info().label
            ))
            .with_inner_size(LogicalSize::new(1280.0, 800.0))
            .with_min_inner_size(LogicalSize::new(760.0, 480.0));
        #[cfg(windows)]
        let attributes = {
            use winit::platform::windows::{IconExtWindows, WindowAttributesExtWindows};
            use winit::window::Icon;
            use wry::dpi::PhysicalSize;

            // Use the same embedded multi-resolution icon as Explorer. Winit
            // owns both HICONs for the lifetime of the window (ICON_SMALL/BIG).
            let small = Icon::from_resource(1, Some(PhysicalSize::new(32, 32)))
                .expect("LOW Browser's embedded window icon");
            let big = Icon::from_resource(1, Some(PhysicalSize::new(256, 256)))
                .expect("LOW Browser's embedded taskbar icon");
            let attributes = attributes
                .with_window_icon(Some(small))
                .with_taskbar_icon(Some(big));
            if crate::custom_frame() {
                attributes
                    .with_decorations(false)
                    .with_undecorated_shadow(true)
            } else {
                attributes
            }
        };
        let window = event_loop
            .create_window(attributes)
            .expect("не удалось создать окно");

        self.scale_factor = window.scale_factor();
        let size = window.inner_size();
        let logical = size.to_logical::<f64>(self.scale_factor);

        let proxy = self.proxy.take().expect("proxy уже использован");
        #[cfg(all(windows, target_arch = "x86_64"))]
        let mut updater = crate::update::Updater::new(proxy.clone());
        let session = self.session.take().expect("session уже использован");
        let proxy_arc: Arc<dyn Fn(AppEvent) + Send + Sync> = Arc::new(move |event| {
            let _ = proxy.send_event(event);
        });

        let dir = crate::profiles::active_webview_dir()
            .unwrap_or_else(|| crate::startup_error("Профиль недоступен."));
        let dir = crate::profiles::native_webview_path(&dir)
            .unwrap_or_else(|error| crate::startup_error(&error));
        let web_context = WebContext::new(Some(dir));
        let chrome_dir = crate::profiles::active_chrome_dir()
            .unwrap_or_else(|| crate::startup_error("Профиль оболочки недоступен."));
        let chrome_dir = crate::profiles::native_webview_path(&chrome_dir)
            .unwrap_or_else(|error| crate::startup_error(&error));
        let spawner = WinitSpawner {
            window,
            web_context,
            chrome_context: WebContext::new(Some(chrome_dir)),
        };
        let mut engine = Engine::new(Box::new(spawner), session, proxy_arc)
            .unwrap_or_else(|error| crate::startup_error(&error));

        if let Err(error) = engine.start(logical.width.max(1.0), logical.height.max(1.0)) {
            drop(engine);
            crate::startup_error(&format!("Не удалось создать webview: {error}"));
        }
        #[cfg(all(windows, target_arch = "x86_64"))]
        {
            // The updater replaces the one shared executable. Only the default
            // profile owns its controls; temporary windows never query releases.
            if crate::profiles::active_info().id == "default" {
                updater.start_check();
                engine.updater = Some(updater);
            }
        }
        self.engine = Some(engine);
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => {
                event_loop.exit();
            }
            WindowEvent::Resized(size) => {
                if let Some(engine) = &mut self.engine {
                    let logical = size.to_logical::<f64>(self.scale_factor);
                    engine.layout(logical.width.max(1.0), logical.height.max(1.0));
                }
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                self.scale_factor = scale_factor;
                if let Some(engine) = &mut self.engine {
                    engine.invalidate_bounds();
                }
            }
            // Сочетания клавиш обрабатываются внутри webview (см. privacy.rs и chrome.html).
            _ => {}
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: AppEvent) {
        if let Some(engine) = &mut self.engine {
            if let CommandOutcome::Exit = engine.handle_event(event) {
                event_loop.exit();
            }
        }
    }
}
