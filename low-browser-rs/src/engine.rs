//! Ядро браузера: вкладки, оболочка, навигация, команды.
//! Ничего не знает про winit/tao — только про webview и состояние.

use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use wry::dpi::{LogicalPosition, LogicalSize};
use wry::Rect;

use crate::model::AppEvent;
use crate::pages::{self, PageCtx};
use crate::privacy::{page_init_script, Blocklist};
use crate::resolve::{normalize_internal, resolve_input, Resolved, SearchEngine};
use crate::store::{config_dir, Edge, Store, TabLayout};

const NAV: f64 = 52.;
const STRIP: f64 = 44.;
const RAIL: f64 = 56.;

/// Контекст, общий для всех webview.
#[derive(Clone)]
pub struct SpawnCtx {
    pub proxy: Arc<dyn Fn(AppEvent)>,
    pub store: Arc<Mutex<Store>>,
    pub blocklist: Arc<Blocklist>,
    pub blocked: Arc<AtomicU64>,
    pub session: Arc<String>,
    pub tab_count: Arc<std::sync::atomic::AtomicUsize>,
    pub blocklist_size: usize,
    /// true, если custom-протокол low уже зарегистрирован в общем контексте.
    pub protocol_registered: Arc<AtomicBool>,
}

/// Создание дочерних webview реализуется платформой (build_as_child / build_gtk).
pub trait ChildSpawner {
    #[cfg(windows)]
    fn window_action(&self, action: &str);
    #[cfg(windows)]
    fn maximized(&self) -> bool;
    fn spawn_chrome(&mut self, ctx: &SpawnCtx, bounds: Rect) -> wry::Result<wry::WebView>;
    fn spawn_tab(
        &mut self,
        ctx: &SpawnCtx,
        tab_id: u64,
        url: &str,
        bounds: Rect,
        visible: bool,
    ) -> wry::Result<wry::WebView>;
}

pub enum CommandOutcome {
    Done,
    Exit,
}

struct TabView {
    id: u64,
    url: String,
    title: String,
    view: wry::WebView,
}

pub struct Engine {
    #[cfg(all(windows, target_arch = "x86_64"))]
    pub updater: Option<crate::update::Updater>,
    ctx: SpawnCtx,
    spawner: Box<dyn ChildSpawner>,
    expanded: bool,
    chrome: Option<wry::WebView>,
    tabs: Vec<TabView>,
    active: u64,
    next_tab_id: u64,
    pub status: Option<String>,
    last_size: (f64, f64),
}

fn lock_store(store: &Mutex<Store>) -> MutexGuard<'_, Store> {
    store
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect {
    Rect {
        position: LogicalPosition::new(x, y).into(),
        size: LogicalSize::new(w.max(1.), h.max(1.)).into(),
    }
}

// Reserve the outer four logical pixels for native resize gestures.
#[cfg(windows)]
fn inset_frame(bounds: Rect, edge: Edge) -> Rect {
    let p = bounds.position.to_logical::<f64>(1.);
    let s = bounds.size.to_logical::<f64>(1.);
    let l = if edge == Edge::Left { 0. } else { 4. };
    let r = if edge == Edge::Right { 0. } else { 4. };
    let b = if edge == Edge::Bottom { 0. } else { 4. };
    rect(p.x + l, p.y, s.width - l - r, s.height - b)
}

fn content_bounds(w: f64, h: f64, layout: TabLayout, expanded: bool) -> Rect {
    match layout.edge {
        Edge::Left | Edge::Right => {
            let width = if layout.compact && !expanded {
                RAIL
            } else {
                f64::from(layout.sidebar_width)
            };
            rect(
                if layout.edge == Edge::Left { width } else { 0. },
                NAV,
                w - width,
                h - NAV,
            )
        }
        Edge::Top => rect(0., NAV + STRIP, w, h - NAV - STRIP),
        Edge::Bottom => rect(0., NAV, w, h - NAV - STRIP),
    }
}

// WebView2 maps the initial custom URL, but load_url passes through unchanged.
fn view_url(url: &str) -> String {
    if cfg!(windows) && url.starts_with("low://") {
        url.replacen("low://", "http://low.", 1)
    } else {
        url.into()
    }
}

/// Общий конструктор для вкладочных (не chrome) webview.
/// Базовый builder передаётся платформой (с общим WebContext).
pub fn build_tab_builder<'a>(
    ctx: &SpawnCtx,
    builder: wry::WebViewBuilder<'a>,
    tab_id: u64,
    url: &str,
    bounds: Rect,
    visible: bool,
) -> wry::WebViewBuilder<'a> {
    let proxy = Arc::clone(&ctx.proxy);
    let title_proxy = Arc::clone(&ctx.proxy);
    let nav_blocklist = Arc::clone(&ctx.blocklist);
    let nav_blocked = Arc::clone(&ctx.blocked);
    let nav_store = Arc::clone(&ctx.store);
    let ipc_proxy = Arc::clone(&ctx.proxy);
    let protocol_store = Arc::clone(&ctx.store);
    let protocol_blocked = Arc::clone(&ctx.blocked);
    let protocol_session = Arc::clone(&ctx.session);
    let protocol_tabs = Arc::clone(&ctx.tab_count);
    let protocol_blocklist_size = ctx.blocklist_size;

    let builder = builder
        .with_url(url)
        .with_bounds(bounds)
        .with_visible(visible)
        .with_autoplay(true) // YouTube и другие плееры: без принудительного пауза
        .with_clipboard(true)
        .with_initialization_script(page_init_script())
        .with_ipc_handler(move |req: http::Request<String>| {
            let event = if req.uri().to_string().trim_end_matches('/') == view_url("low://settings")
            {
                AppEvent::Settings(tab_id, req.into_body())
            } else {
                AppEvent::Ipc(req.into_body())
            };
            (ipc_proxy)(event);
        })
        .with_navigation_handler(move |target: String| -> bool {
            if target.starts_with("low://") {
                return true;
            }
            let enabled = nav_store
                .lock()
                .map(|s| s.settings().block_ads)
                .unwrap_or(true);
            if !enabled {
                return true;
            }
            if nav_blocklist.is_blocked_url(&target) {
                nav_blocked.fetch_add(1, Ordering::Relaxed);
                return false; // навигация отклонена тихо, как low-cli-agent с опасным инструментом
            }
            true
        })
        .with_document_title_changed_handler(move |title: String| {
            (title_proxy)(AppEvent::Title(tab_id, title));
        })
        .with_new_window_req_handler(move |target, _features| {
            if target.starts_with("http://") || target.starts_with("https://") {
                (proxy)(AppEvent::NewTab(target));
            }
            wry::NewWindowResponse::Deny
        });
    // WebKitGTK registers protocols per context, WebView2 per view.
    if !cfg!(target_os = "linux") || !ctx.protocol_registered.swap(true, Ordering::SeqCst) {
        return builder.with_asynchronous_custom_protocol(
            "low".into(),
            move |_id, req, responder| {
                let url = req.uri().to_string();
                let store = protocol_store.lock().unwrap_or_else(|p| p.into_inner());
                let ctx = PageCtx {
                    session: (*protocol_session).clone(),
                    tab_count: protocol_tabs.load(Ordering::Relaxed),
                    blocked: protocol_blocked.load(Ordering::Relaxed),
                    blocklist_size: protocol_blocklist_size,
                    settings: store.settings().clone(),
                    bookmarks: store.bookmarks().to_vec(),
                    history: store.history().to_vec(),
                };
                let body = pages::render(&url, &ctx).into_bytes();
                let response = http::Response::builder()
                    .status(200)
                    .header("content-type", "text/html; charset=utf-8")
                    .header("cache-control", "no-store")
                    .body(body)
                    .unwrap_or_else(|_| {
                        http::Response::builder()
                            .status(500)
                            .body(Vec::new())
                            .expect("valid fallback response")
                    });
                responder.respond(response);
            },
        );
    }
    builder
}

/// Общий конструктор оболочки (адресной строки и вкладок).
pub fn build_chrome_builder<'a>(ctx: &SpawnCtx, bounds: Rect) -> wry::WebViewBuilder<'a> {
    let ipc_proxy = Arc::clone(&ctx.proxy);
    wry::WebViewBuilder::new()
        .with_html(crate::assets::CHROME_HTML)
        .with_bounds(bounds)
        .with_visible(true)
        .with_clipboard(true)
        .with_navigation_handler(|target: String| {
            target == "about:blank" || target.starts_with("data:text/html")
        })
        .with_ipc_handler(move |req: http::Request<String>| {
            (ipc_proxy)(AppEvent::Chrome(req.into_body()));
        })
}

impl Engine {
    pub fn new(
        spawner: Box<dyn ChildSpawner>,
        session: String,
        proxy: Arc<dyn Fn(AppEvent)>,
    ) -> Self {
        let store = Arc::new(Mutex::new(Store::load()));
        let blocked = Arc::new(AtomicU64::new(0));
        let blocklist = Blocklist::with_user_file(
            crate::assets::BLOCKLIST,
            &config_dir().join("blocklist.txt"),
        );
        let blocklist_size = blocklist.len();
        Engine {
            ctx: SpawnCtx {
                proxy,
                store,
                blocklist: Arc::new(blocklist),
                blocked,
                session: Arc::new(session),
                tab_count: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
                blocklist_size,
                protocol_registered: Arc::new(AtomicBool::new(false)),
            },
            spawner,
            #[cfg(all(windows, target_arch = "x86_64"))]
            updater: None,
            chrome: None,
            expanded: false,
            tabs: Vec::new(),
            active: 0,
            next_tab_id: 1,
            status: None,
            last_size: (1280.0, 800.0),
        }
    }

    /// Создаёт оболочку и первую вкладку; вызывается один раз перед циклом событий.
    pub fn start(&mut self, width: f64, height: f64) -> wry::Result<()> {
        if self.chrome.is_some() {
            return Ok(());
        }
        let chrome = self
            .spawner
            .spawn_chrome(&self.ctx, rect(0., 0., width, height))?;
        self.chrome = Some(chrome);
        let home = lock_store(&self.ctx.store).settings().homepage.clone();
        self.spawn_tab(&home, width, height)?;
        self.layout(width, height);
        self.sync_chrome();
        Ok(())
    }

    fn spawn_tab(&mut self, url: &str, width: f64, height: f64) -> wry::Result<u64> {
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        let bounds = self.page_bounds(width, height);
        let url = if url.starts_with("low://") {
            normalize_internal(url)
        } else {
            url.to_string()
        };
        let view = self.spawner.spawn_tab(&self.ctx, id, &url, bounds, true)?;
        #[cfg(windows)]
        if self.expanded {
            self.clip_rail(&view, bounds);
        }
        for tab in &self.tabs {
            let _ = tab.view.set_visible(false);
        }
        self.tabs.push(TabView {
            id,
            url: url.clone(),
            title: crate::pages::page_title(&url).unwrap_or_else(|| title_fallback(&url)),
            view,
        });
        self.active = id;
        self.ctx.tab_count.store(self.tabs.len(), Ordering::Relaxed);
        let title = self
            .active_tab()
            .map(|t| t.title.clone())
            .unwrap_or_default();
        lock_store(&self.ctx.store).push_history(&title, &url);
        Ok(id)
    }

    fn active_index(&self) -> Option<usize> {
        self.tabs.iter().position(|t| t.id == self.active)
    }

    fn active_tab(&self) -> Option<&TabView> {
        self.active_index().map(|i| &self.tabs[i])
    }

    fn tab_layout(&self) -> TabLayout {
        lock_store(&self.ctx.store).settings().layout.normalized()
    }
    fn page_bounds(&self, w: f64, h: f64) -> Rect {
        let layout = self.tab_layout();
        let result = content_bounds(w, h, layout, self.expanded && !cfg!(windows));
        #[cfg(windows)]
        if crate::custom_frame() && !self.spawner.maximized() {
            return inset_frame(result, layout.edge);
        }
        result
    }
    // Clip only the part behind the overlay. The document keeps its viewport.
    #[cfg(windows)]
    fn clip_rail(&self, view: &wry::WebView, bounds: Rect) {
        use windows::Win32::{
            Graphics::Gdi::{CreateRectRgn, DeleteObject, SetWindowRgn},
            UI::HiDpi::GetDpiForWindow,
        };
        use wry::WebViewExtWindows;
        let hwnd = view.hwnd();
        let layout = self.tab_layout();
        // SAFETY: this live WebView owns the child HWND on the current UI thread.
        // On success Windows owns the region. On failure we must release it.
        unsafe {
            if !self.expanded || !layout.compact || !matches!(layout.edge, Edge::Left | Edge::Right)
            {
                SetWindowRgn(hwnd, None, true);
                return;
            }
            let scale = GetDpiForWindow(hwnd) as f64 / 96.;
            if scale <= 0. {
                return;
            }
            let size = bounds.size.to_physical::<i32>(scale);
            let inset = ((f64::from(layout.sidebar_width) - RAIL) * scale).round() as i32;
            let x = if layout.edge == Edge::Left { inset } else { 0 };
            let region = CreateRectRgn(x, 0, (x + size.width - inset).max(x + 1), size.height);
            if !region.is_invalid() && SetWindowRgn(hwnd, Some(region), true) == 0 {
                let _ = DeleteObject(region.into());
            }
        }
    }

    fn position_view(&self, view: &wry::WebView, bounds: Rect) {
        let _ = view.set_bounds(bounds);
        #[cfg(windows)]
        self.clip_rail(view, bounds);
    }

    fn refresh_layout_controls(&self) {
        let layout = serde_json::to_string(&self.tab_layout()).unwrap();
        for tab in self.tabs.iter().filter(|t| t.url == "low://settings") {
            let _ = tab
                .view
                .evaluate_script(&format!("window.lowLayout?.({layout})"));
        }
    }

    fn resize_active(&self) {
        let (w, h) = self.last_size;
        if let Some(tab) = self.active_tab() {
            self.position_view(&tab.view, self.page_bounds(w, h));
        }
    }

    /// Перекомпоновка после изменения размера окна.
    pub fn layout(&mut self, width: f64, height: f64) {
        self.last_size = (width, height);
        if let Some(chrome) = &self.chrome {
            let _ = chrome.set_bounds(rect(0., 0., width, height));
            #[cfg(windows)]
            let _ = chrome.evaluate_script(&format!(
                "document.body?.classList.toggle('maximized',{})",
                self.spawner.maximized()
            ));
        }
        let bounds = self.page_bounds(width, height);
        for tab in &self.tabs {
            let visible = tab.id == self.active;
            if visible {
                self.position_view(&tab.view, bounds);
            }
            let _ = tab.view.set_visible(visible);
        }
    }

    fn switch_tab(&mut self, id: u64) {
        if !self.tabs.iter().any(|t| t.id == id) {
            return;
        }
        let (w, h) = self.last_size;
        let bounds = self.page_bounds(w, h);
        for tab in &self.tabs {
            let visible = tab.id == id;
            let _ = tab.view.set_visible(visible);
            if visible {
                // Дёргаем границы после показа: на Windows дочерним webview
                // иногда нужен толчок, чтобы не показывать старый кадр.
                self.position_view(&tab.view, bounds);
                // И двойной requestAnimationFrame через JS — второй уровень
                // «переинвалидации» для WebView2.
                let _ = tab
                    .view
                    .evaluate_script("requestAnimationFrame(()=>requestAnimationFrame(()=>window.dispatchEvent(new Event('resize'))))");
            }
        }
        self.active = id;
        if let Some(tab) = self.tabs.iter().find(|t| t.id == id) {
            let _ = tab.view.focus();
        }
        self.sync_chrome();
    }

    fn close_tab(&mut self, id: u64) {
        let Some(index) = self.tabs.iter().position(|t| t.id == id) else {
            return;
        };
        self.tabs.remove(index);
        self.ctx.tab_count.store(self.tabs.len(), Ordering::Relaxed);
        let (w, h) = self.last_size;
        if self.tabs.is_empty() {
            let home = lock_store(&self.ctx.store).settings().homepage.clone();
            let _ = self.spawn_tab(&home, w, h);
        } else if self.active == id {
            let next = self.tabs.len().saturating_sub(1);
            self.active = self.tabs[next].id;
        }
        self.layout(w, h);
        self.sync_chrome();
    }

    /// Главная точка входа для событий из бэкенда.
    pub fn handle_event(&mut self, event: AppEvent) -> CommandOutcome {
        match event {
            #[cfg(all(windows, target_arch = "x86_64"))]
            AppEvent::Update(state) => {
                if let Some(ref mut updater) = self.updater {
                    updater.state = state;
                }
                self.sync_update();
                CommandOutcome::Done
            }
            AppEvent::Ipc(body) => self.handle_ipc(&body, false, false),
            AppEvent::Chrome(body) => self.handle_ipc(&body, true, false),
            AppEvent::Settings(id, body) => self.handle_ipc(&body, false, id == self.active),
            AppEvent::Title(id, title) => {
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) {
                    tab.title = if title.trim().is_empty() {
                        title_fallback(&tab.url)
                    } else {
                        title.trim().to_string()
                    };
                    let url = tab.url.clone();
                    let title = tab.title.clone();
                    lock_store(&self.ctx.store).retitle_history(&url, &title);
                }
                self.sync_chrome();
                CommandOutcome::Done
            }
            AppEvent::NewTab(url) => {
                let (w, h) = self.last_size;
                let _ = self.spawn_tab(&url, w, h);
                self.sync_chrome();
                CommandOutcome::Done
            }
        }
    }

    fn handle_ipc(&mut self, body: &str, chrome: bool, settings: bool) -> CommandOutcome {
        let Ok(message) = serde_json::from_str::<Value>(body) else {
            return CommandOutcome::Done;
        };
        let cmd = message.get("cmd").and_then(Value::as_str).unwrap_or("");
        let value = message
            .get("value")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        match cmd {
            #[cfg(windows)]
            "window" if chrome => {
                if value == "close" {
                    return CommandOutcome::Exit;
                }
                self.spawner.window_action(&value);
                CommandOutcome::Done
            }
            "rail-preview" if chrome => {
                if let Some(width) = message["value"]
                    .as_u64()
                    .and_then(|v| u16::try_from(v).ok())
                {
                    let mut store = lock_store(&self.ctx.store);
                    store.preview_width(width);
                    drop(store);
                    self.resize_active();
                }
                CommandOutcome::Done
            }
            "tab-layout" if chrome || settings => {
                if let Ok(layout) = serde_json::from_value::<TabLayout>(message["value"].clone()) {
                    lock_store(&self.ctx.store).set_layout(layout);
                    if !chrome || message["drag"] != true {
                        self.expanded = false;
                    }
                    self.resize_active();
                    self.sync_chrome();
                    self.refresh_layout_controls();
                }
                CommandOutcome::Done
            }
            "rail-hover" if chrome => {
                let layout = self.tab_layout();
                let expanded = matches!(layout.edge, Edge::Left | Edge::Right)
                    && layout.compact
                    && message["value"] == true;
                if expanded != self.expanded {
                    self.expanded = expanded;
                    #[cfg(windows)]
                    if let Some(tab) = self.active_tab() {
                        let (w, h) = self.last_size;
                        self.clip_rail(&tab.view, self.page_bounds(w, h));
                    }
                    #[cfg(not(windows))]
                    self.resize_active();
                }
                CommandOutcome::Done
            }
            "open" => self.navigate_raw(&value),
            "energy-preview" if chrome && crate::preview_enabled() => {
                let (w, h) = self.last_size;
                if self.spawn_tab("low://energy", w, h).is_err() {
                    self.set_status("Не удалось открыть панель энергии".into());
                }
                self.sync_chrome();
                CommandOutcome::Done
            }
            "new-tab" => {
                let (w, h) = self.last_size;
                let _ = self.spawn_tab("low://home", w, h);
                self.sync_chrome();
                CommandOutcome::Done
            }
            "close-tab" => {
                let target = if value.is_empty() {
                    self.active
                } else {
                    value.parse::<u64>().unwrap_or(self.active)
                };
                self.close_tab(target);
                CommandOutcome::Done
            }
            "switch-tab" => {
                if let Ok(id) = value.parse::<u64>() {
                    self.switch_tab(id);
                }
                CommandOutcome::Done
            }
            "back" => {
                if let Some(tab) = self.active_tab() {
                    let _ = tab.view.go_back();
                }
                CommandOutcome::Done
            }
            "forward" => {
                if let Some(tab) = self.active_tab() {
                    let _ = tab.view.go_forward();
                }
                CommandOutcome::Done
            }
            "reload" => {
                if let Some(tab) = self.active_tab() {
                    let _ = tab.view.reload();
                }
                CommandOutcome::Done
            }
            "focus-address" => {
                if let Some(chrome) = &self.chrome {
                    let _ = chrome.focus();
                    let _ = chrome.evaluate_script("window.__low && window.__low.focusAddress()");
                }
                CommandOutcome::Done
            }
            "home" => {
                let home = lock_store(&self.ctx.store).settings().homepage.clone();
                self.navigate_url(home);
                CommandOutcome::Done
            }
            #[cfg(all(windows, target_arch = "x86_64"))]
            "check-update" | "install-update" if chrome => {
                if let Some(ref mut updater) = self.updater {
                    if cmd == "check-update" {
                        updater.start_check()
                    } else {
                        updater.start_install()
                    }
                }
                self.sync_update();
                CommandOutcome::Done
            }
            "chrome-ready" => {
                #[cfg(all(windows, target_arch = "x86_64"))]
                self.sync_update();
                self.sync_chrome();
                CommandOutcome::Done
            }
            "toggle-bookmark" => {
                self.toggle_active_bookmark();
                CommandOutcome::Done
            }
            "set-search" => {
                {
                    let mut store = lock_store(&self.ctx.store);
                    store.set_search(&value);
                }
                self.set_status(format!("[ ok ] поиск: {value}"));
                self.reload_internal_if_active();
                CommandOutcome::Done
            }
            "set-homepage" => {
                {
                    let mut store = lock_store(&self.ctx.store);
                    store.set_homepage(&value);
                }
                self.set_status("[ ok ] домашняя страница сохранена".into());
                self.reload_internal_if_active();
                CommandOutcome::Done
            }
            "set-block-ads" => {
                let enabled = match message.get("value") {
                    Some(Value::Bool(b)) => *b,
                    Some(Value::String(s)) => s == "true",
                    _ => value == "true",
                };
                lock_store(&self.ctx.store).set_block_ads(enabled);
                self.set_status(format!(
                    "[ ok ] блокировка: {}",
                    if enabled { "вкл" } else { "выкл" }
                ));
                self.reload_internal_if_active();
                CommandOutcome::Done
            }
            "clear-history" => {
                lock_store(&self.ctx.store).clear_history();
                self.set_status("[ ok ] история сеанса очищена".into());
                self.reload_internal_if_active();
                CommandOutcome::Done
            }
            "clear-bookmarks" => {
                lock_store(&self.ctx.store).clear_bookmarks();
                self.set_status("[ ok ] закладки удалены".into());
                self.reload_internal_if_active();
                CommandOutcome::Done
            }
            "clear-browsing-data" => {
                if let Some(tab) = self.active_tab() {
                    let _ = tab.view.clear_all_browsing_data();
                }
                self.set_status("[ ok ] куки и кэш движка удалены".into());
                CommandOutcome::Done
            }
            "bookmark-remove" => {
                lock_store(&self.ctx.store).remove_bookmark(&value);
                self.set_status("[ ok ] закладка удалена".into());
                self.reload_internal_if_active();
                CommandOutcome::Done
            }
            "exit" => CommandOutcome::Exit,
            _ => CommandOutcome::Done,
        }
    }

    fn reload_internal_if_active(&mut self) {
        if let Some(tab) = self.active_tab() {
            if tab.url.starts_with("low://") {
                let url = tab.url.clone();
                let _ = tab.view.load_url(&view_url(&url));
            }
        }
        self.sync_chrome();
    }

    fn toggle_active_bookmark(&mut self) {
        let Some(tab) = self.active_tab() else { return };
        let (url, title) = (tab.url.clone(), tab.title.clone());
        let added = lock_store(&self.ctx.store).toggle_bookmark(&title, &url);
        self.set_status(if added {
            format!("[ ok ] сохранено локально: {title}")
        } else {
            format!("[ ok ] убрано из закладок: {title}")
        });
        self.sync_chrome();
    }

    pub fn navigate_raw(&mut self, input: &str) -> CommandOutcome {
        let (engine, homepage) = {
            let store = lock_store(&self.ctx.store);
            (
                SearchEngine::from_id(&store.settings().search),
                store.settings().homepage.clone(),
            )
        };
        match resolve_input(input, &engine, &homepage) {
            Some(Resolved::Url(url)) => {
                self.navigate_url(url);
                CommandOutcome::Done
            }
            Some(Resolved::Command(cmd)) => self.run_command(&cmd),
            None => CommandOutcome::Done,
        }
    }

    pub fn navigate_url(&mut self, url: String) {
        let url = if url.starts_with("low://") {
            normalize_internal(&url)
        } else {
            url
        };
        if self.tabs.is_empty() {
            let (w, h) = self.last_size;
            let _ = self.spawn_tab(&url, w, h);
            self.sync_chrome();
            return;
        }
        let title = crate::pages::page_title(&url).unwrap_or_else(|| title_fallback(&url));
        lock_store(&self.ctx.store).push_history(&title, &url);
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == self.active) {
            tab.url = url.clone();
            tab.title = title;
            let _ = tab.view.load_url(&view_url(&url));
        }
        self.sync_chrome();
    }

    /// Выполняет /команду (без ведущего слэша). Возвращает Exit для /exit.
    pub fn run_command(&mut self, line: &str) -> CommandOutcome {
        let mut parts = line.splitn(2, char::is_whitespace);
        let cmd = parts.next().unwrap_or("").trim().to_ascii_lowercase();
        let arg = parts.next().unwrap_or("").trim().to_string();
        match cmd.as_str() {
            "home" | "about" | "help" | "keys" | "settings" | "bookmarks" | "history" => {
                self.navigate_url(format!("low://{cmd}"));
            }
            "save" => self.toggle_active_bookmark(),
            "close" => {
                let id = self.active;
                self.close_tab(id);
            }
            "exit" | "quit" => return CommandOutcome::Exit,
            "clear" => {
                lock_store(&self.ctx.store).clear_history();
                self.set_status("[ ok ] история сеанса очищена".into());
                self.reload_internal_if_active();
            }
            "open" => {
                if arg.is_empty() {
                    self.set_status("[ ! ] использование: /open <адрес>".into());
                } else if let CommandOutcome::Exit = self.navigate_raw(&arg) {
                    return CommandOutcome::Exit;
                }
            }
            "search" => {
                if arg.is_empty() {
                    self.set_status("[ ! ] использование: /search <запрос>".into());
                } else {
                    let engine =
                        SearchEngine::from_id(&lock_store(&self.ctx.store).settings().search);
                    self.navigate_url(engine.query_url(&arg));
                }
            }
            other => {
                self.set_status(format!("[ ! ] неизвестная команда /{other}. См. /help"));
            }
        }
        self.sync_chrome();
        CommandOutcome::Done
    }

    fn set_status(&mut self, message: String) {
        self.status = Some(message);
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    fn sync_update(&self) {
        if let (Some(chrome), Some(updater)) = (&self.chrome, &self.updater) {
            let state = updater.state.display();
            let _ = chrome.evaluate_script(&format!("window.lowUpdate?.({state})"));
        }
    }

    fn sync_chrome(&mut self) {
        let tabs: Vec<Value> = self
            .tabs
            .iter()
            .map(|tab| {
                json!({
                    "id": tab.id,
                    "title": tab.title.strip_suffix(" — LOW-BROWSER").unwrap_or(&tab.title),
                    "url": tab.url,
                    "active": tab.id == self.active,
                })
            })
            .collect();
        let bookmarked = self
            .active_tab()
            .map(|tab| lock_store(&self.ctx.store).is_bookmarked(&tab.url))
            .unwrap_or(false);
        let (url, title, session, search) = match self.active_tab() {
            Some(tab) => (
                tab.url.clone(),
                tab.title.clone(),
                (*self.ctx.session).clone(),
                lock_store(&self.ctx.store).settings().search.clone(),
            ),
            None => (
                String::new(),
                String::new(),
                (*self.ctx.session).clone(),
                "duckduckgo".into(),
            ),
        };
        let state = json!({
        "layout": self.tab_layout(),
        "sizes": [NAV, STRIP, RAIL, self.tab_layout().sidebar_width],
        "frameless": crate::custom_frame(),
        "preview": crate::preview_enabled(),
        "tabs": tabs,
        "active": self.active,
        "url": url,
        "title": title,
        "bookmarked": bookmarked,
        "blocked": self.ctx.blocked.load(Ordering::Relaxed),
        "status": self.status.take(),
        "search": search,
        "session": session,
           });
        if let Some(chrome) = &self.chrome {
            let js = format!("window.__low && window.__low.update({state})");
            let _ = chrome.evaluate_script(&js);
        }
    }
}

pub fn title_fallback(url: &str) -> String {
    if let Some(page) = url.strip_prefix("low://") {
        return format!("low://{page}");
    }
    crate::privacy::Blocklist::host_of(url).unwrap_or_else(|| url.to_string())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn custom_sidebar_width() {
        let layout = TabLayout {
            edge: Edge::Left,
            compact: false,
            sidebar_width: 344,
            ..Default::default()
        };
        let expected = rect(344., NAV, 656., 648.);
        let actual = content_bounds(1000., 700., layout, false);
        assert_eq!(actual.position, expected.position);
        assert_eq!(actual.size, expected.size);
    }
    #[test]
    fn edge_geometry() {
        for (edge, compact, expanded, x, y, w, h) in [
            (Edge::Top, true, false, 0., 96., 1000., 604.),
            (Edge::Bottom, true, false, 0., 52., 1000., 604.),
            (Edge::Left, true, false, 56., 52., 944., 648.),
            (Edge::Right, true, false, 0., 52., 944., 648.),
            (Edge::Left, true, true, 236., 52., 764., 648.),
            (Edge::Right, false, false, 0., 52., 764., 648.),
        ] {
            let bounds = content_bounds(
                1000.,
                700.,
                TabLayout {
                    edge,
                    compact,
                    ..Default::default()
                },
                expanded,
            );
            assert_eq!(bounds.position, rect(x, y, w, h).position);
            assert_eq!(bounds.size, rect(x, y, w, h).size);
        }
    }
}
