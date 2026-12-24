//! Ядро браузера: вкладки, оболочка, навигация, команды.
//! Ничего не знает про winit/tao — только про webview и состояние.

use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use wry::dpi::{LogicalPosition, LogicalSize};
use wry::Rect;

use crate::appearance::{AsciiArt, Palette};
use crate::model::AppEvent;
use crate::pages::{self, PageCtx};
use crate::privacy::{page_init_script, Blocklist};
use crate::resolve::{normalize_internal, resolve_input, Resolved, SearchEngine};
use crate::store::{config_dir, Edge, Store, TabLayout, Theme};
#[cfg(windows)]
#[path = "adaptive.rs"]
mod adaptive;
#[cfg(target_os = "linux")]
#[path = "linux_adaptive.rs"]
mod linux_adaptive;

const NAV: f64 = 52.;
const STRIP: f64 = 44.;
const RAIL: f64 = 56.;
const BOOKMARK_BAR: f64 = 34.;

/// Контекст, общий для всех webview.
#[derive(Clone)]
pub struct SpawnCtx {
    pub proxy: Arc<dyn Fn(AppEvent) + Send + Sync>,
    pub store: Arc<Mutex<Store>>,
    pub blocklist: Arc<Blocklist>,
    pub blocked: Arc<AtomicU64>,
    pub session: Arc<String>,
    pub tab_count: Arc<std::sync::atomic::AtomicUsize>,
    pub blocklist_size: usize,
    /// true, если custom-протокол low уже зарегистрирован в общем контексте.
    pub protocol_registered: Arc<AtomicBool>,
    internal_ipc_token: Option<String>,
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

struct PendingCssExtension {
    instance: u64,
    document: u64,
    request: u64,
    token: String,
    expires: std::time::Instant,
    package: crate::css_extension::CssExtension,
}

struct HomeNoteBinding {
    document: u64,
    token: zeroize::Zeroizing<String>,
    acknowledged: bool,
    last_request: u64,
}

struct TabView {
    id: u64,
    url: String,
    title: String,
    view: Option<wry::WebView>,
    bounds: Option<Rect>,
    #[cfg(windows)]
    clipped: bool,
    // A replacement WebView must never inherit callbacks queued by its predecessor.
    instance: u64,
    document: u64,
    home_motion: Option<(u64, bool)>,
    home_note_binding: Option<HomeNoteBinding>,
    home_note_blocked_document: Option<u64>,
    // Expected Started + Finished sequence for an explicit GET issued by LOW.
    // A later in-page navigation may be a POST and is only eligible for suspension.
    #[cfg(any(windows, target_os = "linux"))]
    reloadable_document: u64,
    loading: bool,
    downloads: usize,
    pinned: bool,
    #[cfg(windows)]
    background: adaptive::Background,
    #[cfg(target_os = "linux")]
    linux_background: linux_adaptive::Background,
}

impl TabView {
    fn block_home_note_navigation(&mut self) {
        self.home_note_binding = None;
        self.home_note_blocked_document = Some(self.document);
    }

    fn exact_home_document(&self) -> bool {
        if self.loading
            || self.url != "low://home"
            || self.home_note_blocked_document == Some(self.document)
        {
            return false;
        }
        #[cfg(any(windows, target_os = "linux"))]
        if self.reloadable_document > self.document {
            return false;
        }
        self.view
            .as_ref()
            .and_then(|v| v.url().ok())
            .is_some_and(|url| {
                crate::ipc_policy::page_source(&url, cfg!(windows))
                    == crate::ipc_policy::Source::Home
            })
    }

    fn blocker(&self, active: u64) -> Option<&'static str> {
        if self.view.is_none() {
            Some("Выгружена")
        } else if self.id == active {
            Some("Активная")
        } else if self.pinned {
            Some("Защищена")
        } else if self.loading {
            Some("Загрузка страницы")
        } else if self.downloads > 0 {
            Some("Загрузка файла")
        } else if !crate::energy::restorable(&self.url) {
            Some("Служебная страница")
        } else {
            None
        }
    }

    fn owns(&self, instance: u64) -> bool {
        self.instance == instance && self.view.is_some()
    }
}

struct PendingPasswordImport {
    token: String,
    request: u64,
    expires: std::time::Instant,
    plan: crate::password_import::Plan,
    _timer_cancel: std::sync::mpsc::Sender<()>,
}

struct PendingBookmarkImport {
    instance: u64,
    document: u64,
    request: u64,
    token: String,
    expires: std::time::Instant,
    plan: crate::bookmark_import::Plan,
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
    panel: bool,
    vault: Option<crate::vault::Vault>,
    vault_ready: bool,
    password_import: Option<PendingPasswordImport>,
    bookmark_import: Option<PendingBookmarkImport>,
    css_extension_pending: Option<PendingCssExtension>,
    zapret: crate::zapret_info::Panel,
    #[cfg(test)]
    zapret_check_fixture: Option<crate::zapret_info::ReleaseInfo>,
    #[cfg(windows)]
    governor: adaptive::Governor,
    #[cfg(target_os = "linux")]
    linux_governor: linux_adaptive::Governor,
    #[cfg(target_os = "linux")]
    linux_epoch: u64,
    #[cfg(target_os = "linux")]
    linux_meter: Option<std::sync::mpsc::Sender<()>>,
    #[cfg(windows)]
    epoch: u64,
    probe_id: u64,
    pending: Option<(u64, u64, u64, String)>,
    #[cfg(windows)]
    meter: Option<std::sync::mpsc::Sender<()>>,
    pub status: Option<String>,
    last_size: (f64, f64),
    #[cfg(windows)]
    last_maximized: Option<bool>,
}

impl Drop for Engine {
    fn drop(&mut self) {
        // Release all children before the owning native window and profile WebContext.
        self.tabs.clear();
        self.chrome.take();
    }
}

fn secure_vault_chrome(view: &wry::WebView) -> bool {
    #[cfg(windows)]
    {
        use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Settings4;
        use windows::core::Interface;
        use wry::WebViewExtWindows;
        // Never allow the native WebView autofill layer to persist the vault
        // form. If the engine cannot prove those settings, leave vault disabled.
        unsafe {
            view.webview()
                .Settings()
                .and_then(|settings| settings.cast::<ICoreWebView2Settings4>())
                .and_then(|settings| {
                    settings.SetIsPasswordAutosaveEnabled(false)?;
                    settings.SetIsGeneralAutofillEnabled(false)
                })
                .is_ok()
        }
    }
    #[cfg(not(windows))]
    {
        let _ = view;
        cfg!(target_os = "linux") // WebKitGTK chrome builder is ephemeral.
    }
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

fn content_bounds(w: f64, h: f64, layout: TabLayout, expanded: bool, bookmark_bar: bool) -> Rect {
    let nav = NAV + if bookmark_bar { BOOKMARK_BAR } else { 0. };
    match layout.edge {
        Edge::Left | Edge::Right => {
            let width = if layout.compact && !expanded {
                RAIL
            } else {
                f64::from(layout.sidebar_width)
            };
            rect(
                if layout.edge == Edge::Left { width } else { 0. },
                nav,
                w - width,
                h - nav,
            )
        }
        Edge::Top => rect(0., nav + STRIP, w, h - nav - STRIP),
        Edge::Bottom => rect(0., nav, w, h - nav - STRIP),
    }
}

// WebView2 maps the initial custom URL, but load_url passes through unchanged.
fn refresh_css_style(ctx: &SpawnCtx, view: &wry::WebView) {
    if let Some(script) = view.url().ok().and_then(|url| {
        crate::css_extension::site_script(
            lock_store(&ctx.store).settings().css_extension.as_ref(),
            &url,
        )
    }) {
        let _ = view.evaluate_script(&script);
    }
}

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
    let page_proxy = Arc::clone(&ctx.proxy);
    let start_proxy = Arc::clone(&ctx.proxy);
    let end_proxy = Arc::clone(&ctx.proxy);
    let nav_blocklist = Arc::clone(&ctx.blocklist);
    let nav_blocked = Arc::clone(&ctx.blocked);
    let nav_store = Arc::clone(&ctx.store);
    let ipc_proxy = Arc::clone(&ctx.proxy);
    let ipc_token = ctx.internal_ipc_token.clone();
    let protocol_store = Arc::clone(&ctx.store);
    let protocol_blocked = Arc::clone(&ctx.blocked);
    let protocol_session = Arc::clone(&ctx.session);
    let protocol_tabs = Arc::clone(&ctx.tab_count);
    let protocol_blocklist_size = ctx.blocklist_size;

    #[cfg(windows)]
    let builder = builder.with_initialization_script(include_str!("../assets/activity.js"));
    let builder = if let Some(token) = ctx.internal_ipc_token.as_deref() {
        builder.with_initialization_script(crate::ipc_policy::internal_init_script(
            token,
            cfg!(windows),
        ))
    } else {
        builder
    };
    let builder = builder
        .with_url(url)
        .with_bounds(bounds)
        .with_visible(visible)
        .with_autoplay(true) // YouTube и другие плееры: без принудительного пауза
        .with_clipboard(true)
        .with_initialization_script(page_init_script())
        .with_on_page_load_handler(move |event, _| {
            page_proxy(AppEvent::Page(
                tab_id,
                matches!(event, wry::PageLoadEvent::Started),
            ));
        })
        .with_download_started_handler(move |_, _| {
            start_proxy(AppEvent::Download(tab_id, true));
            true
        })
        .with_download_completed_handler(move |_, _, _| {
            end_proxy(AppEvent::Download(tab_id, false))
        })
        .with_ipc_handler(move |req: http::Request<String>| {
            let source = crate::ipc_policy::page_source(&req.uri().to_string(), cfg!(windows));
            if let Some(body) = crate::ipc_policy::authenticated_page_message(
                req.body(),
                ipc_token.as_deref(),
                source,
            ) {
                (ipc_proxy)(AppEvent::TrustedPage(tab_id, source, body));
            }
            // No raw page payload is trusted, even if it says a browser shortcut.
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
                (proxy)(AppEvent::NewTab(tab_id, target));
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
                    settings: store.settings().for_internal_render(),
                    bookmarks: store.bookmarks().to_vec(),
                    history: store.history().to_vec(),
                };
                let body = pages::render(&url, &ctx).into_bytes();
                let response = http::Response::builder()
                    .status(200)
                    .header("content-type", "text/html; charset=utf-8")
                    .header("cache-control", "no-store")
                    .header(
                        "content-security-policy",
                        pages::content_security_policy(&url),
                    )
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
pub fn build_chrome_builder<'a>(
    ctx: &SpawnCtx,
    builder: wry::WebViewBuilder<'a>,
    bounds: Rect,
) -> wry::WebViewBuilder<'a> {
    let ipc_proxy = Arc::clone(&ctx.proxy);
    builder
        .with_html(crate::assets::chrome_html())
        .with_incognito(true)
        .with_devtools(false)
        .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny)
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
    #[cfg(windows)]
    pub(crate) fn browser_exit(&self) -> crate::windows_shutdown::BrowserExit {
        crate::windows_shutdown::BrowserExit::capture(
            self.chrome
                .iter()
                .chain(self.tabs.iter().filter_map(|tab| tab.view.as_ref())),
        )
    }
    pub fn new(
        spawner: Box<dyn ChildSpawner>,
        session: String,
        proxy: Arc<dyn Fn(AppEvent) + Send + Sync>,
    ) -> Result<Self, String> {
        Ok(Self::with_store(
            spawner,
            session,
            proxy,
            Store::load()?,
            &config_dir(),
        ))
    }

    fn with_store(
        spawner: Box<dyn ChildSpawner>,
        session: String,
        proxy: Arc<dyn Fn(AppEvent) + Send + Sync>,
        store: Store,
        dir: &std::path::Path,
    ) -> Self {
        let store = Arc::new(Mutex::new(store));
        let blocked = Arc::new(AtomicU64::new(0));
        let blocklist =
            Blocklist::with_user_file(crate::assets::BLOCKLIST, &dir.join("blocklist.txt"));
        let blocklist_size = blocklist.len();
        let mut random = [0u8; 32];
        let internal_ipc_token = getrandom::fill(&mut random)
            .ok()
            .map(|_| random.iter().map(|b| format!("{b:02x}")).collect());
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
                internal_ipc_token,
            },
            spawner,
            #[cfg(all(windows, target_arch = "x86_64"))]
            updater: None,
            chrome: None,
            expanded: false,
            tabs: Vec::new(),
            active: 0,
            next_tab_id: 1,
            panel: false,
            vault: None,
            vault_ready: false,
            password_import: None,
            bookmark_import: None,
            css_extension_pending: None,
            zapret: Default::default(),
            #[cfg(test)]
            zapret_check_fixture: None,
            #[cfg(windows)]
            governor: Default::default(),
            #[cfg(target_os = "linux")]
            linux_governor: Default::default(),
            #[cfg(target_os = "linux")]
            linux_epoch: 0,
            #[cfg(target_os = "linux")]
            linux_meter: None,
            #[cfg(windows)]
            epoch: 0,
            probe_id: 0,
            pending: None,
            #[cfg(windows)]
            meter: None,
            status: None,
            last_size: (1280.0, 800.0),
            #[cfg(windows)]
            last_maximized: None,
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
        self.vault_ready = secure_vault_chrome(&chrome);
        self.chrome = Some(chrome);
        self.last_size = (width, height);
        let home = lock_store(&self.ctx.store).settings().homepage.clone();
        self.spawn_tab(&home, width, height)?;
        #[cfg(windows)]
        self.restart_meter();
        #[cfg(target_os = "linux")]
        self.linux_restart_meter();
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
        if let Some(view) = self.active_view() {
            let _ = view.set_visible(false);
        }
        #[cfg(windows)]
        self.mark_background();
        #[cfg(target_os = "linux")]
        self.linux_mark_background();
        self.tabs.push(TabView {
            id,
            url: url.clone(),
            title: crate::pages::page_title(&url).unwrap_or_else(|| title_fallback(&url)),
            view: Some(view),
            bounds: Some(bounds),
            #[cfg(windows)]
            clipped: self.expanded,
            instance: id,
            document: 0,
            home_motion: None,
            home_note_binding: None,
            home_note_blocked_document: None,
            #[cfg(any(windows, target_os = "linux"))]
            reloadable_document: 2,
            loading: true,
            downloads: 0,
            pinned: false,
            #[cfg(windows)]
            background: Default::default(),
            #[cfg(target_os = "linux")]
            linux_background: Default::default(),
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

    fn active_view(&self) -> Option<&wry::WebView> {
        self.active_tab()?.view.as_ref()
    }

    fn tab_layout(&self) -> TabLayout {
        lock_store(&self.ctx.store).settings().layout.normalized()
    }
    fn page_bounds(&self, w: f64, h: f64) -> Rect {
        let (layout, bookmark_bar) = {
            let store = lock_store(&self.ctx.store);
            (
                store.settings().layout.normalized(),
                store.settings().bookmark_bar,
            )
        };
        let result = content_bounds(w, h, layout, self.expanded && !cfg!(windows), bookmark_bar);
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

    #[cfg(not(target_os = "linux"))]
    pub fn invalidate_bounds(&mut self) {
        for tab in &mut self.tabs {
            tab.bounds = None;
        }
        let (w, h) = self.last_size;
        self.last_size = (0., 0.);
        self.layout(w, h);
    }

    fn refresh_layout_controls(&self) {
        let layout = serde_json::to_string(&self.tab_layout()).unwrap();
        for view in self
            .tabs
            .iter()
            .filter(|t| t.url == "low://settings")
            .filter_map(|t| t.view.as_ref())
        {
            let _ = view.evaluate_script(&format!("window.lowLayout?.({layout})"));
        }
    }

    fn resize_active(&mut self) {
        let Some(index) = self.active_index() else {
            return;
        };
        let (w, h) = self.last_size;
        let bounds = self.page_bounds(w, h);
        let tab = &self.tabs[index];
        let Some(view) = &tab.view else { return };
        let positioned = tab.bounds == Some(bounds) || view.set_bounds(bounds).is_ok();
        #[cfg(windows)]
        if self.expanded || tab.clipped {
            self.clip_rail(view, bounds);
            self.tabs[index].clipped = self.expanded;
        }
        if positioned {
            self.tabs[index].bounds = Some(bounds);
        }
    }

    pub fn layout(&mut self, width: f64, height: f64) {
        if let Some(chrome) = &self.chrome {
            if self.last_size != (width, height) {
                let _ = chrome.set_bounds(rect(0., 0., width, height));
            }
            #[cfg(windows)]
            {
                let maximized = self.spawner.maximized();
                if self.last_maximized != Some(maximized) {
                    let _ = chrome.evaluate_script(&format!(
                        "document.body?.classList.toggle('maximized',{maximized})"
                    ));
                    self.last_maximized = Some(maximized);
                }
            }
        }
        self.last_size = (width, height);
        if !self.panel && self.vault.is_none() {
            self.resize_active();
        }
    }

    fn restore(&mut self, index: usize) -> bool {
        if self.tabs[index].view.is_some() {
            return true;
        }
        let (w, h) = self.last_size;
        let bounds = self.page_bounds(w, h);
        let instance = self.next_tab_id;
        self.next_tab_id += 1;
        let tab = &mut self.tabs[index];
        let Ok(view) = self
            .spawner
            .spawn_tab(&self.ctx, instance, &tab.url, bounds, false)
        else {
            self.set_status("Не удалось восстановить вкладку. Попробуйте ещё раз.".into());
            return false;
        };
        tab.instance = instance;
        tab.home_motion = None;
        tab.home_note_binding = None;
        tab.home_note_blocked_document = None;
        #[cfg(any(windows, target_os = "linux"))]
        {
            tab.reloadable_document = tab.document + 2;
        }
        tab.loading = true;
        tab.view = Some(view);
        tab.bounds = Some(bounds);
        #[cfg(windows)]
        {
            tab.clipped = false;
        }
        true
    }

    fn switch_tab(&mut self, id: u64) {
        let Some(index) = self.tabs.iter().position(|t| t.id == id) else {
            return;
        };
        let previous = self.active;
        let live = self.tabs[index].view.is_some();
        if !self.restore(index) {
            self.sync_chrome();
            return;
        }
        if let Some(view) = self.active_view().filter(|_| self.active != id) {
            let _ = view.set_visible(false);
        }
        #[cfg(windows)]
        {
            self.mark_background();
            self.tabs[index].wake();
        }
        #[cfg(target_os = "linux")]
        if previous != id {
            self.linux_mark_background();
        }
        self.active = id;
        self.resize_active();
        if let Some(view) = self.active_view() {
            if previous != id || !live {
                let _ = view.set_visible(true);
            }
            refresh_css_style(&self.ctx, view);
            let _=view.evaluate_script("requestAnimationFrame(()=>requestAnimationFrame(()=>window.dispatchEvent(new Event('resize'))))");
            let _ = view.focus();
        }
        // The fast selection path otherwise skips the full chrome snapshot.
        self.sync_player_state();
        if !live || self.panel || previous == id || !self.sync_selection(previous, index) {
            self.sync_chrome();
        } else {
            self.sync_home_clock();
        }
    }

    // The full snapshot remains authoritative on startup, restore and IPC recovery.
    fn sync_selection(&mut self, previous: u64, index: usize) -> bool {
        self.sync_home_motion();
        self.sync_home_note();
        let Some(chrome) = &self.chrome else {
            return false;
        };
        let Some(old) = self.tabs.iter().find(|t| t.id == previous) else {
            return false;
        };
        let tab = &self.tabs[index];
        let bookmarked = lock_store(&self.ctx.store).is_bookmarked(&tab.url);
        let change = json!({
            "previous": previous, "active": tab.id, "oldBlocker": old.blocker(tab.id),
            "blocker":tab.blocker(tab.id), "url": tab.url, "title": tab.title,
            "bookmarked": bookmarked, "blocked": self.ctx.blocked.load(Ordering::Relaxed),
            "status": self.status,
        });
        if chrome
            .evaluate_script(&format!("window.__low?.selectTab({change})"))
            .is_err()
        {
            return false;
        }
        self.status = None;
        true
    }

    fn close_tab(&mut self, id: u64) {
        let Some(index) = self.tabs.iter().position(|t| t.id == id) else {
            return;
        };
        // Create the successor before discarding the last visible page.
        let reveal = self.active == id && self.tabs.len() > 1;
        if reveal {
            let next = if index == self.tabs.len() - 1 {
                index - 1
            } else {
                self.tabs.len() - 1
            };
            if !self.restore(next) {
                self.sync_chrome();
                return;
            }
            #[cfg(windows)]
            self.tabs[next].wake();
            self.active = self.tabs[next].id;
        }
        self.tabs.remove(index);
        self.ctx.tab_count.store(self.tabs.len(), Ordering::Relaxed);
        let (w, h) = self.last_size;
        if self.tabs.is_empty() {
            let home = lock_store(&self.ctx.store).settings().homepage.clone();
            let _ = self.spawn_tab(&home, w, h);
        }
        if reveal && !self.panel && self.vault.is_none() {
            self.resize_active();
            if let Some(view) = self.active_view() {
                let _ = view.set_visible(true);
                refresh_css_style(&self.ctx, view);
            }
        }
        self.sync_chrome();
    }

    /// Главная точка входа для событий из бэкенда.
    pub fn handle_event(&mut self, event: AppEvent) -> CommandOutcome {
        match event {
            #[cfg(windows)]
            AppEvent::Meter(epoch, reading) => {
                if epoch == self.epoch {
                    self.on_sample(reading);
                }
                CommandOutcome::Done
            }
            #[cfg(windows)]
            AppEvent::Checked(instance, token, result) => {
                self.on_checked(instance, token, &result);
                CommandOutcome::Done
            }
            #[cfg(windows)]
            AppEvent::Suspended(instance, token, ok) => {
                self.on_suspended(instance, token, ok);
                CommandOutcome::Done
            }
            #[cfg(target_os = "linux")]
            AppEvent::LinuxMeter(epoch, reading) => {
                if epoch == self.linux_epoch {
                    self.linux_on_sample(reading);
                }
                CommandOutcome::Done
            }
            #[cfg(target_os = "linux")]
            AppEvent::LinuxChecked(instance, token, safe) => {
                self.linux_checked(instance, token, safe);
                CommandOutcome::Done
            }
            AppEvent::Activity(instance, probe_id, result) => {
                if self.panel && self.probe_id == probe_id {
                    self.finish_discard(instance, &result);
                    self.sync_chrome();
                }
                CommandOutcome::Done
            }
            #[cfg(all(windows, target_arch = "x86_64"))]
            AppEvent::Update(state) => {
                if let Some(ref mut updater) = self.updater {
                    updater.state = state;
                }
                self.sync_update();
                CommandOutcome::Done
            }
            AppEvent::ZapretMetadata(generation, result) => {
                let current = if self.panel || self.vault.is_some() {
                    None
                } else {
                    self.active_settings_document()
                };
                if let Some((request, result)) = self.zapret.finish(generation, current, result) {
                    let payload = match result {
                        Ok(release) => json!({"request":request,"release":release}),
                        Err(error) => json!({"request":request,"error":error}),
                    };
                    self.bookmark_reply("lowZapretMetadata", &payload);
                }
                CommandOutcome::Done
            }
            AppEvent::Page(instance, loading) => {
                if loading {
                    self.zapret.invalidate(instance);
                }
                if loading
                    && self
                        .bookmark_import
                        .as_ref()
                        .is_some_and(|p| p.instance == instance)
                {
                    self.bookmark_import = None;
                }
                if loading
                    && self
                        .css_extension_pending
                        .as_ref()
                        .is_some_and(|p| p.instance == instance)
                {
                    self.css_extension_pending = None;
                }
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.owns(instance)) {
                    tab.loading = loading;
                    #[cfg(windows)]
                    if loading {
                        tab.wake();
                    }
                    #[cfg(target_os = "linux")]
                    if loading {
                        tab.linux_reset();
                    }
                    tab.document += 1;
                    tab.home_note_binding = None;
                    tab.home_note_blocked_document = None;
                    if !loading {
                        if let Some(url) = tab
                            .view
                            .as_ref()
                            .and_then(|v| v.url().ok())
                            .filter(|u| crate::energy::restorable(u))
                        {
                            tab.url = url;
                        }
                        if let Some(view) = &tab.view {
                            refresh_css_style(&self.ctx, view);
                        }
                    }
                    self.sync_chrome();
                }
                CommandOutcome::Done
            }
            AppEvent::Download(instance, start) => {
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.owns(instance)) {
                    #[cfg(windows)]
                    if start {
                        tab.wake();
                    }
                    tab.downloads = if start {
                        tab.downloads + 1
                    } else {
                        tab.downloads.saturating_sub(1)
                    };
                    self.sync_chrome();
                }
                CommandOutcome::Done
            }
            AppEvent::TrustedPage(id, source, body)
                if self.active_tab().is_some_and(|t| {
                    t.owns(id)
                        && t.view.as_ref().and_then(|v| v.url().ok()).is_some_and(|u| {
                            crate::ipc_policy::page_source(&u, cfg!(windows)) == source
                        })
                }) =>
            {
                let body = zeroize::Zeroizing::new(body);
                self.handle_ipc(&body, source)
            }
            AppEvent::Shortcut(id, shortcut) if self.active_tab().is_some_and(|t| t.owns(id)) => {
                self.handle_ipc(
                    &json!({"cmd":shortcut.command()}).to_string(),
                    crate::ipc_policy::Source::Shortcut,
                )
            }
            AppEvent::VaultImportExpired(token) => {
                if self
                    .password_import
                    .as_ref()
                    .is_some_and(|p| p.token == token)
                {
                    if let Some(pending) = self.password_import.take() {
                        self.vault_send("lowVaultCsvExpired", &pending.request);
                    }
                }
                CommandOutcome::Done
            }
            AppEvent::Chrome(body) => {
                let body = zeroize::Zeroizing::new(body);
                self.handle_ipc(&body, crate::ipc_policy::Source::Chrome)
            }
            AppEvent::Settings(..)
            | AppEvent::Ipc(..)
            | AppEvent::TrustedPage(..)
            | AppEvent::Shortcut(..) => CommandOutcome::Done,
            AppEvent::Title(id, title) => {
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.owns(id)) {
                    tab.title = if title.trim().is_empty() {
                        title_fallback(&tab.url)
                    } else {
                        title.trim().to_string()
                    };
                    let url = tab.url.clone();
                    let title = tab.title.clone();
                    lock_store(&self.ctx.store).retitle_history(&url, &title);
                    self.sync_chrome();
                }
                CommandOutcome::Done
            }
            AppEvent::NewTab(instance, url) => {
                if self.panel || self.vault.is_some() || !self.tabs.iter().any(|t| t.owns(instance))
                {
                    return CommandOutcome::Done;
                }
                let (w, h) = self.last_size;
                let _ = self.spawn_tab(&url, w, h);
                self.sync_chrome();
                CommandOutcome::Done
            }
        }
    }

    fn active_settings_document(&self) -> Option<(u64, u64)> {
        let tab = self.active_tab()?;
        if tab.loading {
            return None;
        }
        let url = tab.view.as_ref()?.url().ok()?;
        if url.trim_end_matches('/') != view_url("low://settings") {
            return None;
        }
        Some((tab.instance, tab.document))
    }

    fn bookmark_reply(&self, function: &str, payload: &Value) {
        if self.active_settings_document().is_none() {
            return;
        }
        if let Some(view) = self.active_view() {
            // The navigation may race the queued evaluation. Verify the actual
            // JS location too, and expose no local data to a newly loaded site.
            let expected = serde_json::to_string(&view_url("low://settings")).unwrap();
            let script = format!(
                r#"if(location.href.replace(/\/+$/,'')==={expected})window.{function}?.({payload})"#
            );
            let _ = view.evaluate_script(&script);
        }
    }

    fn css_extension_command(&mut self, cmd: &str, msg: &Value) {
        let Some((instance, document)) = self.active_settings_document() else {
            return;
        };
        let request = msg
            .get("request")
            .and_then(Value::as_u64)
            .unwrap_or_default();
        match cmd {
            "css-extension-preview" => {
                self.css_extension_pending = None;
                let manifest = msg.get("manifest").and_then(Value::as_str).unwrap_or("");
                let files = msg
                    .get("files")
                    .cloned()
                    .and_then(|v| {
                        serde_json::from_value::<std::collections::BTreeMap<String, String>>(v).ok()
                    })
                    .unwrap_or_default();
                match crate::css_extension::CssExtension::from_local(manifest, &files) {
                    Ok(package) => {
                        let mut random = [0u8; 16];
                        if getrandom::fill(&mut random).is_err() {
                            return;
                        }
                        let token: String = random.iter().map(|b| format!("{b:02x}")).collect();
                        let reply = json!({"request":request,"name":package.name,"version":package.version,"origins":package.origins(),"token":token});
                        self.css_extension_pending = Some(PendingCssExtension {
                            instance,
                            document,
                            request,
                            token,
                            expires: std::time::Instant::now()
                                + std::time::Duration::from_secs(120),
                            package,
                        });
                        self.bookmark_reply("lowCssPreview", &reply);
                    }
                    Err(error) => self
                        .bookmark_reply("lowCssPreview", &json!({"request":request,"error":error})),
                }
            }
            "css-extension-cancel" => self.css_extension_pending = None,
            "css-extension-confirm" => {
                let Some(plan) = self.css_extension_pending.take() else {
                    return;
                };
                if msg.get("confirmed") != Some(&Value::Bool(true))
                    || msg.get("token").and_then(Value::as_str) != Some(plan.token.as_str())
                    || plan.instance != instance
                    || plan.document != document
                    || plan.request != request
                    || std::time::Instant::now() >= plan.expires
                {
                    return;
                }
                let saved = lock_store(&self.ctx.store).set_css_extension(Some(plan.package));
                self.css_extension_saved(saved);
            }
            "css-extension-remove" if msg.get("confirmed") == Some(&Value::Bool(true)) => {
                self.css_extension_pending = None;
                let saved = lock_store(&self.ctx.store).set_css_extension(None);
                self.css_extension_saved(saved);
            }
            _ => {}
        }
    }

    fn zapret_command(&mut self, cmd: &str, msg: &Value) {
        let Some(document) = self.active_settings_document() else {
            return;
        };
        let Some(request) = msg["request"].as_u64() else {
            return;
        };
        if msg["confirmed"] != true {
            return;
        }
        match cmd {
            "zapret-check" => match self.zapret.begin(document, request) {
                Ok(generation) => {
                    let proxy = self.ctx.proxy.clone();
                    #[cfg(test)]
                    if let Some(release) = self.zapret_check_fixture.take() {
                        proxy(AppEvent::ZapretMetadata(generation, Ok(release)));
                        return;
                    }
                    std::thread::spawn(move || {
                        proxy(AppEvent::ZapretMetadata(
                            generation,
                            crate::zapret_info::check(),
                        ));
                    });
                }
                Err(error) => self.bookmark_reply(
                    "lowZapretMetadata",
                    &json!({"request":request,"error":error}),
                ),
            },
            "zapret-verify" => {
                let Some(encoded) = msg["archive"].as_str() else {
                    return;
                };
                let result = self.zapret.verify(document, request, encoded);
                let payload = match result {
                    Ok(matches) => json!({"request":request,"matches":matches}),
                    Err(error) => json!({"request":request,"error":error}),
                };
                self.bookmark_reply("lowZapretVerify", &payload);
            }
            _ => {}
        }
    }

    fn css_extension_saved(&mut self, saved: bool) {
        if saved {
            for view in self.tabs.iter().filter_map(|t| t.view.as_ref()) {
                refresh_css_style(&self.ctx, view);
            }
            self.bookmark_reply("lowCssSaved", &json!({"saved":true}));
            self.set_status("[ ok ] CSS-пакет сохранён".into());
            self.reload_internal_if_active();
        } else {
            self.bookmark_reply("lowCssSaved", &json!({"saved":false}));
            self.set_status("[ error ] CSS-пакет не сохранён".into());
            self.sync_chrome();
        }
    }

    fn bookmark_import_command(&mut self, cmd: &str, msg: &Value) {
        let Some((instance, document)) = self.active_settings_document() else {
            self.bookmark_import = None;
            return;
        };
        let request = msg["request"].as_u64().unwrap_or_default();
        match cmd {
            "bookmarks-import-cancel" => {
                self.bookmark_import = None;
            }
            "bookmarks-import-preview" => {
                self.bookmark_import = None;
                let Some(raw) = msg["value"].as_str() else {
                    return;
                };
                let existing = lock_store(&self.ctx.store).bookmarks().to_vec();
                match crate::bookmark_import::make_plan(raw, &existing) {
                    Ok(plan) => {
                        let mut random = [0u8; 16];
                        if getrandom::fill(&mut random).is_err() {
                            self.bookmark_reply("lowBookmarkPreview",&json!({"request":request,"error":"Не удалось создать защищённое подтверждение импорта."}));
                            return;
                        }
                        let token = random
                            .iter()
                            .map(|b| format!("{b:02x}"))
                            .collect::<String>();
                        let info = crate::profiles::active_info();
                        let label = if info.temporary {
                            format!("{} · до закрытия", info.label)
                        } else {
                            info.label
                        };
                        self.bookmark_reply("lowBookmarkPreview",&json!({"request":request,"token":token,"profile":label,"preview":plan.preview()}));
                        self.bookmark_import = Some(PendingBookmarkImport {
                            instance,
                            document,
                            request,
                            token,
                            expires: std::time::Instant::now()
                                + std::time::Duration::from_secs(300),
                            plan,
                        });
                    }
                    Err(error) => self.bookmark_reply(
                        "lowBookmarkPreview",
                        &json!({"request":request,"error":error.message()}),
                    ),
                }
            }
            "bookmarks-import-confirm" if msg["confirmed"] == true => {
                let pending = self.bookmark_import.take().filter(|p| {
                    p.instance == instance
                        && p.document == document
                        && p.request == request
                        && std::time::Instant::now() < p.expires
                        && msg["token"].as_str() == Some(p.token.as_str())
                });
                let Some(pending) = pending else {
                    self.bookmark_reply("lowBookmarkResult",&json!({"request":request,"message":"Предпросмотр устарел. Выберите HTML-файл снова; ничего не изменено."}));
                    return;
                };
                let result = lock_store(&self.ctx.store).import_bookmarks(&pending.plan.additions);
                let message = match result {
                    Ok(count) => {
                        format!("Импортировано: {count}. Существующие закладки сохранены.")
                    }
                    Err(error) => error.to_owned(),
                };
                self.bookmark_reply(
                    "lowBookmarkResult",
                    &json!({"request":request,"message":message}),
                );
                self.sync_chrome();
            }
            _ => (),
        }
    }

    fn vault_send(&self, function: &str, value: &impl serde::Serialize) {
        if let (Some(chrome), Ok(encoded)) = (&self.chrome, serde_json::to_string(value)) {
            let encoded = zeroize::Zeroizing::new(encoded);
            let script =
                zeroize::Zeroizing::new(format!("window.{function}?.({})", encoded.as_str()));
            let _ = chrome.evaluate_script(script.as_str());
        }
    }

    fn vault_rows(&self) {
        if let Some(vault) = &self.vault {
            match vault.list() {
                Ok(items) => self.vault_send("lowVaultRows", &items),
                Err(error) => {
                    self.vault_send("lowVaultRows", &Vec::<crate::vault::Item>::new());
                    self.vault_send("lowVaultStatus", &error.message());
                }
            }
        }
    }

    fn password_import_command(&mut self, action: &str, msg: &Value) {
        if action == "password-import-cancel" {
            self.password_import = None;
            return;
        }
        let Some(vault) = self.vault.as_mut() else {
            self.password_import = None;
            return;
        };
        let request = msg["request"].as_u64().unwrap_or_default();
        match action {
            "password-import-preview" => {
                self.password_import = None;
                let Some(raw) = msg["csv"].as_str() else {
                    return;
                };
                match crate::password_import::prepare(raw, vault) {
                    Ok(plan) => {
                        let mut random = [0u8; 16];
                        if getrandom::fill(&mut random).is_err() {
                            self.vault_send("lowVaultCsvPreview",&json!({"request":request,"error":"Не удалось создать подтверждение импорта."}));
                            return;
                        }
                        let token = random
                            .iter()
                            .map(|b| format!("{b:02x}"))
                            .collect::<String>();
                        let info = crate::profiles::active_info();
                        self.vault_send("lowVaultCsvPreview",&json!({"request":request,"token":token,"profile":info.label,"preview":plan.preview()}));
                        let expiry = std::time::Duration::from_secs(120);
                        let proxy = Arc::clone(&self.ctx.proxy);
                        let timer_token = token.clone();
                        let (timer_cancel, timer_wait) = std::sync::mpsc::channel::<()>();
                        std::thread::spawn(move || {
                            // Dropping a cancelled/confirmed pending plan
                            // immediately disconnects the timer; no sleeper
                            // accumulation while repeatedly picking files.
                            if matches!(
                                timer_wait.recv_timeout(expiry),
                                Err(std::sync::mpsc::RecvTimeoutError::Timeout)
                            ) {
                                proxy(AppEvent::VaultImportExpired(timer_token));
                            }
                        });
                        self.password_import = Some(PendingPasswordImport {
                            token,
                            request,
                            expires: std::time::Instant::now() + expiry,
                            plan,
                            _timer_cancel: timer_cancel,
                        });
                    }
                    Err(error) => self.vault_send(
                        "lowVaultCsvPreview",
                        &json!({"request":request,"error":error.message()}),
                    ),
                }
            }
            "password-import-confirm" if msg["confirmed"] == true => {
                let pending = self.password_import.take().filter(|p| {
                    p.request == request
                        && std::time::Instant::now() < p.expires
                        && msg["token"].as_str() == Some(p.token.as_str())
                });
                let Some(pending) = pending else {
                    self.vault_send("lowVaultCsvPreview",&json!({"request":request,"error":"Предпросмотр устарел. Выберите CSV снова; ничего не сохранено."}));
                    return;
                };
                let result = pending.plan.apply(vault);
                self.vault_rows();
                self.vault_send(
                    "lowVaultCsvResult",
                    &json!({"request":request,"result":result}),
                );
            }
            _ => (),
        }
    }

    fn vault_command(&mut self, msg: &Value) {
        let action = msg["action"].as_str().unwrap_or_default();
        if matches!(
            action,
            "password-import-preview" | "password-import-confirm" | "password-import-cancel"
        ) {
            self.password_import_command(action, msg);
            return;
        }
        if action == "open" && self.vault.is_none() {
            if !self.vault_ready {
                return;
            }
            match crate::vault_native::open() {
                Ok(vault) => {
                    self.vault = Some(vault);
                    if let Some(view) = self.active_view() {
                        let _ = view.set_visible(false);
                    }
                    if let Some(chrome) = &self.chrome {
                        let _ = chrome.focus();
                    }
                    self.sync_chrome();
                }
                Err(error) => {
                    self.set_status(error.message().into());
                    self.sync_chrome();
                }
            }
            return;
        }
        if action == "close" && self.vault.take().is_some() {
            self.password_import = None;
            self.vault_send("lowVaultClear", &true);
            self.resize_active();
            if let Some(view) = self.active_view() {
                let _ = view.set_visible(true);
                let _ = view.focus();
            }
            self.sync_chrome();
            return;
        }
        if action == "generate" {
            if self.vault.is_none() || !self.vault_ready || msg["confirmed"] != true {
                return;
            }
            let Some(request) = msg["request"]
                .as_u64()
                .filter(|n| (1..=9_007_199_254_740_991).contains(n))
            else {
                return;
            };
            // Only borrow the zeroizing secret for serialization. Do not copy
            // it into a JSON Value, state, status, storage or an ordinary page.
            #[derive(serde::Serialize)]
            struct Reply<'a> {
                request: u64,
                secret: Option<&'a str>,
                error: Option<&'a str>,
            }
            let generated = serde_json::from_value::<crate::password_generator::Options>(
                msg["options"].clone(),
            )
            .map_err(|_| crate::password_generator::Error::InvalidOptions)
            .and_then(|options| crate::password_generator::generate(&options));
            let (secret, error) = match &generated {
                Ok(secret) => (Some(secret.as_str()), None),
                Err(error) => (None, Some(error.message())),
            };
            self.vault_send(
                "lowVaultGenerated",
                &Reply {
                    request,
                    secret,
                    error,
                },
            );
            return;
        }
        let Some(vault) = &mut self.vault else { return };
        let text = |key: &str| msg[key].as_str().unwrap_or_default();
        match action {
            "list" => self.vault_rows(),
            "add" => {
                let result = vault.add(text("origin"), text("username"), text("password"));
                self.vault_rows();
                self.vault_send(
                    "lowVaultStatus",
                    &result
                        .map_or_else(|e| e.message(), |_| "Пароль сохранён системным хранилищем."),
                );
            }
            "reveal" => match vault.reveal(text("id"), text("origin")) {
                Ok(password) => self.vault_send("lowVaultReveal", &password.as_str()),
                Err(error) => self.vault_send("lowVaultStatus", &error.message()),
            },
            "delete" if msg["confirmed"] == true => {
                let result = vault.delete(text("id"), text("origin"));
                self.vault_rows();
                self.vault_send(
                    "lowVaultStatus",
                    &result.map_or_else(|e| e.message(), |_| "Запись удалена."),
                );
            }
            _ => (),
        }
    }

    fn energy_command(&mut self, msg: &Value) {
        let action = msg["action"].as_str().unwrap_or_default();
        if action == "open" && !self.panel {
            self.panel = true;
            if let Some(view) = self.active_view() {
                let _ = view.set_visible(false);
            }
            #[cfg(windows)]
            {
                self.restart_meter();
            }
            #[cfg(target_os = "linux")]
            self.linux_restart_meter();
            return;
        }
        if !self.panel {
            return;
        }
        #[cfg(any(windows, target_os = "linux"))]
        if action == "configure" {
            if let Ok(budget) =
                serde_json::from_value::<crate::energy::Budget>(msg["budget"].clone())
            {
                if budget.valid() {
                    let saved = lock_store(&self.ctx.store).set_power(budget);
                    #[cfg(windows)]
                    {
                        for tab in &mut self.tabs {
                            tab.wake();
                        }
                        self.restart_meter();
                    }
                    #[cfg(target_os = "linux")]
                    self.linux_restart_meter();
                    self.set_status(
                        if saved {
                            "Настройки сохранены"
                        } else {
                            "Применено до закрытия. Не удалось записать настройки."
                        }
                        .into(),
                    );
                }
            }
            return;
        }
        let id = msg["id"].as_u64().unwrap_or_default();
        if matches!(action, "close" | "restore") {
            self.panel = false;
            self.pending = None;
            #[cfg(windows)]
            {
                self.restart_meter();
            }
            #[cfg(target_os = "linux")]
            self.linux_restart_meter();
            self.resize_active();
            if let Some(view) = self.active_view() {
                let _ = view.set_visible(true);
            }
            if action == "restore" {
                self.switch_tab(id);
            } else if let Some(view) = self.active_view() {
                let _ = view.focus();
            }
            return;
        }
        #[cfg(target_os = "linux")]
        if action == "permit-linux" {
            self.linux_permission(id, msg);
            return;
        }
        let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) else {
            return;
        };
        if action == "pin" {
            #[cfg(target_os = "linux")]
            tab.linux_reset();
            #[cfg(windows)]
            tab.wake();
            tab.pinned = !tab.pinned;
            self.pending = None;
            return;
        }
        #[cfg(windows)]
        if action == "discard" {
            tab.wake();
        }
        let Some(view) = &tab.view else { return };
        if action != "discard"
            || msg["confirmed"] != true
            || tab.blocker(self.active).is_some()
            || msg["document"].as_u64() != Some(tab.document)
        {
            return;
        }
        if self.pending.is_some() {
            self.set_status("Проверка уже идёт. Чтобы отменить её, закройте панель.".into());
            return;
        }
        let Ok(url) = view.url() else { return };
        if !crate::energy::restorable(&url) {
            return;
        }
        if tab.url != url {
            tab.url = url;
            self.set_status("Адрес изменился. Проверьте вкладку ещё раз.".into());
            return;
        }
        let instance = tab.instance;
        self.probe_id += 1;
        let probe_id = self.probe_id;
        self.pending = Some((instance, tab.document, tab.id, url));
        let proxy = self.ctx.proxy.clone();
        if view
            .evaluate_script_with_callback(crate::energy::PROBE, move |result| {
                proxy(AppEvent::Activity(instance, probe_id, result))
            })
            .is_err()
        {
            self.pending = None;
            self.set_status("Не удалось проверить страницу.".into());
        } else {
            self.set_status("Проверка страницы…".into());
        }
    }

    fn finish_discard(&mut self, instance: u64, result: &str) {
        let Some((expected, document, id, url)) = self.pending.take() else {
            return;
        };
        let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) else {
            return;
        };
        let Some(view) = &tab.view else { return };
        let reason = if instance != expected
            || !tab.owns(instance)
            || tab.document != document
            || view.url().ok().as_ref() != Some(&url)
            || tab.blocker(self.active).is_some()
        {
            Some("Состояние изменилось. Выгрузка отменена.")
        } else {
            match result.trim() {
                "0" => None,
                "1" => Some("Подождите окончания загрузки."),
                "2" => Some("Защищено воспроизведение или звонок."),
                "3" => Some("Защищена форма или редактор."),
                _ => Some("Не удалось проверить страницу. Выгрузка отменена."),
            }
        };
        #[cfg(windows)]
        let reason = reason.or_else(|| {
            (crate::energy::playing(view) == Some(true)).then_some("Вкладка воспроизводит звук.")
        });
        #[cfg(target_os = "linux")]
        let reason = reason.or_else(|| {
            (!linux_adaptive::native_safe(view))
                .then_some("Защищено воспроизведение, звонок или состояние неизвестно.")
        });
        if let Some(reason) = reason {
            self.set_status(reason.into());
            return;
        }
        tab.url = url;
        drop(tab.view.take());
        self.set_status("Вкладка выгружена. Выберите её для повторной загрузки.".into());
    }

    fn handle_ipc(&mut self, body: &str, source: crate::ipc_policy::Source) -> CommandOutcome {
        let chrome = source == crate::ipc_policy::Source::Chrome;
        let settings = source == crate::ipc_policy::Source::Settings;
        let ipc_limit = if settings {
            8 * 1024 * 1024
        } else {
            2 * 1024 * 1024
        };
        if body.len() > ipc_limit {
            return CommandOutcome::Done;
        }
        let Ok(mut message) = serde_json::from_str::<Value>(body) else {
            return CommandOutcome::Done;
        };
        let cmd = message.get("cmd").and_then(Value::as_str).unwrap_or("");
        if !crate::ipc_policy::allow(source, cmd) {
            return CommandOutcome::Done;
        }
        if cmd == "vault" {
            if chrome && !self.panel {
                self.vault_command(&message);
            }
            // Wipe known sensitive fields before releasing parsed IPC storage.
            use zeroize::Zeroize;
            for key in ["password", "username", "origin", "csv"] {
                if let Some(Value::String(value)) = message.get_mut(key) {
                    value.zeroize();
                }
            }
            return CommandOutcome::Done;
        }
        if self.vault.is_some() && (!chrome || !matches!(cmd, "window" | "chrome-ready")) {
            return CommandOutcome::Done;
        }
        if self.panel && (!chrome || !matches!(cmd, "energy" | "window" | "chrome-ready")) {
            return CommandOutcome::Done;
        }
        if matches!(
            cmd,
            "home-note-ready"
                | "home-note-bound"
                | "home-note-load"
                | "home-note-save"
                | "home-note-clear"
        ) {
            if source == crate::ipc_policy::Source::Home {
                self.home_note_command(&message);
            }
            // Never copy note contents into the generic navigation/status path.
            if let Some(Value::String(value)) = message.get_mut("value") {
                use zeroize::Zeroize;
                value.zeroize();
            }
            return CommandOutcome::Done;
        }
        if matches!(cmd, "zapret-check" | "zapret-verify") {
            if settings && !chrome {
                self.zapret_command(cmd, &message);
            }
            // Do not retain local file bytes in parsed IPC storage.
            if let Some(Value::String(value)) = message.get_mut("archive") {
                use zeroize::Zeroize;
                value.zeroize();
            }
            return CommandOutcome::Done;
        }
        if matches!(
            cmd,
            "bookmarks-import-preview" | "bookmarks-import-confirm" | "bookmarks-import-cancel"
        ) {
            if settings && !chrome {
                self.bookmark_import_command(cmd, &message);
            }
            return CommandOutcome::Done;
        }
        if cmd.starts_with("css-extension-") {
            if settings {
                self.css_extension_command(cmd, &message);
            }
            return CommandOutcome::Done;
        }
        if matches!(
            cmd,
            "set-home-background-color"
                | "set-home-background-image"
                | "reset-home-background"
                | "set-home-animation"
                | "reset-home-animation"
        ) {
            if settings
                && !chrome
                && self.active_settings_document().is_some()
                && message["confirmed"] == true
            {
                let value = message["value"].as_str().unwrap_or("");
                let saved = match cmd {
                    "set-home-background-color" => {
                        crate::home_media::HomeBackdrop::from_color(value).map(|backdrop| {
                            lock_store(&self.ctx.store).set_home_backdrop(Some(backdrop))
                        })
                    }
                    "set-home-background-image" => {
                        crate::home_media::HomeBackdrop::from_image(value).map(|backdrop| {
                            lock_store(&self.ctx.store).set_home_backdrop(Some(backdrop))
                        })
                    }
                    "reset-home-background" => {
                        Ok(lock_store(&self.ctx.store).set_home_backdrop(None))
                    }
                    "set-home-animation" => {
                        crate::home_media::HomeAnimation::from_gif(value).map(|animation| {
                            lock_store(&self.ctx.store).set_home_animation(Some(animation))
                        })
                    }
                    "reset-home-animation" => {
                        Ok(lock_store(&self.ctx.store).set_home_animation(None))
                    }
                    _ => unreachable!(),
                };
                match saved {
                    Ok(saved) => self.appearance_result(saved),
                    Err(error) => {
                        self.set_status(format!("[ error ] {error}"));
                        self.sync_chrome();
                    }
                }
            }
            // Original source bytes are not retained in parsed IPC storage.
            if let Some(Value::String(value)) = message.get_mut("value") {
                use zeroize::Zeroize;
                value.zeroize();
            }
            return CommandOutcome::Done;
        }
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
                    self.resize_active();
                }
                CommandOutcome::Done
            }
            "open" if crate::ipc_policy::trusted_link(source, &value) => self.navigate_raw(&value),
            "open-bookmark-bar" if chrome => {
                // Only an actual visible current-profile entry can navigate;
                // do not pass arbitrary legacy strings to the search resolver.
                let valid = lock_store(&self.ctx.store)
                    .bookmark_bar_links()
                    .iter()
                    .any(|b| b.url == value);
                if valid {
                    self.navigate_url(value);
                }
                CommandOutcome::Done
            }
            "set-home-note-enabled" if settings && self.active_settings_document().is_some() => {
                let Some(enabled) = message["value"].as_bool() else {
                    return CommandOutcome::Done;
                };
                let saved = lock_store(&self.ctx.store).set_home_note_enabled(enabled);
                let current = lock_store(&self.ctx.store).settings().home_note.enabled();
                let expected_settings = serde_json::to_string(&view_url("low://settings")).unwrap();
                for tab in &mut self.tabs {
                    let Some(view) = &tab.view else { continue };
                    let source = view
                        .url()
                        .ok()
                        .map(|u| crate::ipc_policy::page_source(&u, cfg!(windows)));
                    if saved
                        && tab.url == "low://home"
                        && source == Some(crate::ipc_policy::Source::Home)
                    {
                        if view.load_url(&view_url("low://home")).is_ok() {
                            tab.block_home_note_navigation();
                        }
                    } else if tab.url == "low://settings"
                        && source == Some(crate::ipc_policy::Source::Settings)
                    {
                        let _ = view.evaluate_script(&format!("if(window.top===window&&(location.href==={expected_settings}||location.href==={expected_settings}+'/'))window.lowHomeNoteSetting?.({current})"));
                    }
                }
                self.set_status(
                    if saved {
                        "[ ok ] виджет заметки сохранён"
                    } else {
                        "[ error ] виджет заметки не сохранён"
                    }
                    .into(),
                );
                self.sync_chrome();
                CommandOutcome::Done
            }
            "set-home-clock" if settings && self.active_settings_document().is_some() => {
                let Some(enabled) = message["value"].as_bool() else {
                    return CommandOutcome::Done;
                };
                let saved = lock_store(&self.ctx.store).set_home_clock(enabled);
                let current = lock_store(&self.ctx.store).settings().home_clock;
                for tab in &mut self.tabs {
                    let Some(view) = &tab.view else { continue };
                    let source = view
                        .url()
                        .ok()
                        .map(|u| crate::ipc_policy::page_source(&u, cfg!(windows)));
                    if saved
                        && tab.url == "low://home"
                        && source == Some(crate::ipc_policy::Source::Home)
                    {
                        // Stop any previous instance before replacing this exact internal page.
                        let expected = serde_json::to_string(&view_url("low://home")).unwrap();
                        let action = if current {
                            "window.lowHomeClockPolicy?.(false,true)"
                        } else {
                            "window.lowHomeClockPolicy?.(false,true);document.getElementById('home-clock')?.setAttribute('hidden','')"
                        };
                        let _ = view.evaluate_script(&format!("if(location.href==={expected}||location.href==={expected}+'/'){{{action}}}"));
                        if view.load_url(&view_url("low://home")).is_ok() {
                            tab.block_home_note_navigation();
                        }
                    } else if tab.url == "low://settings"
                        && source == Some(crate::ipc_policy::Source::Settings)
                    {
                        let expected = serde_json::to_string(&view_url("low://settings")).unwrap();
                        let _ = view.evaluate_script(&format!("if(location.href==={expected}||location.href==={expected}+'/')window.lowHomeClockSetting?.({current})"));
                    }
                }
                self.set_status(
                    if saved {
                        "[ ok ] виджет часов сохранён"
                    } else {
                        "[ error ] виджет часов не сохранён"
                    }
                    .into(),
                );
                self.sync_chrome();
                CommandOutcome::Done
            }
            "set-bookmark-bar" if settings && self.active_settings_document().is_some() => {
                let Some(enabled) = message["value"].as_bool() else {
                    return CommandOutcome::Done;
                };
                let saved = lock_store(&self.ctx.store).set_bookmark_bar(enabled);
                self.resize_active();
                self.set_status(
                    if saved {
                        "[ ok ] панель закладок сохранена"
                    } else {
                        "[ error ] панель закладок не сохранена"
                    }
                    .into(),
                );
                self.sync_chrome();
                let current = lock_store(&self.ctx.store).settings().bookmark_bar;
                for view in self
                    .tabs
                    .iter()
                    .filter(|tab| tab.url == "low://settings")
                    .filter_map(|tab| tab.view.as_ref())
                    .filter(|view| {
                        view.url().ok().is_some_and(|url| {
                            crate::ipc_policy::page_source(&url, cfg!(windows))
                                == crate::ipc_policy::Source::Settings
                        })
                    })
                {
                    let _ = view.evaluate_script(&format!("window.lowBookmarkBar?.({current})"));
                }
                CommandOutcome::Done
            }

            "energy" if chrome => {
                self.energy_command(&message);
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
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == self.active) {
                    if let Some(view) = &tab.view {
                        let navigating =
                            tab.home_note_binding.is_some() && view.can_go_back().unwrap_or(true);
                        if view.go_back().is_ok() && navigating {
                            tab.block_home_note_navigation();
                        }
                    }
                }
                CommandOutcome::Done
            }
            "forward" => {
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == self.active) {
                    if let Some(view) = &tab.view {
                        let navigating = tab.home_note_binding.is_some()
                            && view.can_go_forward().unwrap_or(true);
                        if view.go_forward().is_ok() && navigating {
                            tab.block_home_note_navigation();
                        }
                    }
                }
                CommandOutcome::Done
            }
            "reload" => {
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == self.active) {
                    if let Some(view) = &tab.view {
                        if view.reload().is_ok() && tab.home_note_binding.is_some() {
                            tab.block_home_note_navigation();
                        }
                    }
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
            "set-theme" if settings => {
                let theme = match value.as_str() {
                    "dark" => Theme::Dark,
                    "light" => Theme::Light,
                    "custom" => Theme::Custom,
                    _ => return CommandOutcome::Done,
                };
                let saved = lock_store(&self.ctx.store).set_theme(theme);
                self.appearance_result(saved);
                CommandOutcome::Done
            }
            "set-custom-theme" if settings => {
                let saved = serde_json::from_value::<Palette>(message["value"].clone())
                    .ok()
                    .is_some_and(|palette| {
                        lock_store(&self.ctx.store).set_custom_palette(Some(palette))
                    });
                self.appearance_result(saved);
                CommandOutcome::Done
            }
            "reset-custom-theme" if settings => {
                let saved = lock_store(&self.ctx.store).set_custom_palette(None);
                self.appearance_result(saved);
                CommandOutcome::Done
            }
            "set-ascii-art" if settings => {
                let saved = serde_json::from_value::<AsciiArt>(message["value"].clone())
                    .ok()
                    .is_some_and(|art| lock_store(&self.ctx.store).set_ascii_art(Some(art)));
                self.appearance_result(saved);
                CommandOutcome::Done
            }
            "reset-ascii-art" if settings => {
                let saved = lock_store(&self.ctx.store).set_ascii_art(None);
                self.appearance_result(saved);
                CommandOutcome::Done
            }
            "open-profile" | "create-profile" if settings => {
                let result = crate::profiles::launch_named(&value, cmd == "create-profile");
                self.set_status(match result {
                    Ok(()) => "[ ok ] запрошен запуск отдельного окна".into(),
                    Err(error) => format!("[ error ] {error}"),
                });
                self.reload_internal_if_active();
                CommandOutcome::Done
            }
            "open-temporary-profile" if settings => {
                let result = crate::profiles::launch_temporary();
                self.set_status(match result {
                    Ok(()) => "[ ok ] запрошен запуск временного окна".into(),
                    Err(error) => format!("[ error ] {error}"),
                });
                self.sync_chrome();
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
                if let Some(view) = self.active_view() {
                    let _ = view.clear_all_browsing_data();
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

    fn appearance_result(&mut self, saved: bool) {
        if saved {
            // Reload trusted internal pages only; external content is untouched.
            for tab in &mut self.tabs {
                if tab.url.starts_with("low://") && !pages::is_player_url(&tab.url) {
                    if let Some(view) = &tab.view {
                        if view.load_url(&view_url(&tab.url)).is_ok() && tab.url == "low://home" {
                            tab.block_home_note_navigation();
                        }
                    }
                }
            }
            self.set_status("[ ok ] оформление сохранено".into());
        } else {
            self.set_status("[ error ] оформление отклонено или не сохранено".into());
        }
        self.sync_chrome();
    }

    fn reload_internal_if_active(&mut self) {
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == self.active) {
            if tab.url.starts_with("low://") && !pages::is_player_url(&tab.url) {
                let url = tab.url.clone();
                if let Some(view) = &tab.view {
                    if view.load_url(&view_url(&url)).is_ok() && url == "low://home" {
                        tab.block_home_note_navigation();
                    }
                }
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
            if let Some(view) = &tab.view {
                let result = view.load_url(&view_url(&url));
                if result.is_ok() {
                    tab.block_home_note_navigation();
                }
                #[cfg(any(windows, target_os = "linux"))]
                {
                    tab.reloadable_document = if result.is_ok() { tab.document + 2 } else { 0 };
                }
                if result.is_err() {
                    self.set_status("Не удалось открыть страницу".into());
                }
            }
        }
        self.sync_chrome();
    }

    /// Выполняет /команду (без ведущего слэша). Возвращает Exit для /exit.
    pub fn run_command(&mut self, line: &str) -> CommandOutcome {
        let mut parts = line.splitn(2, char::is_whitespace);
        let cmd = parts.next().unwrap_or("").trim().to_ascii_lowercase();
        let arg = parts.next().unwrap_or("").trim().to_string();
        match cmd.as_str() {
            "home" | "about" | "help" | "keys" | "settings" | "bookmarks" | "history"
            | "player" => {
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

    /// Native visibility and budget update the local player's foreground-only
    /// gate and drawing policy. Showing the page never starts or resumes media.
    fn sync_player_state(&self) {
        if !self.tabs.iter().any(|tab| pages::is_player_url(&tab.url)) {
            return;
        }
        let (potato, theme, palette) = {
            let store = lock_store(&self.ctx.store);
            let settings = store.settings();
            (
                settings.power.mode == crate::energy::Mode::Potato,
                settings.effective_theme().as_str(),
                settings
                    .active_palette()
                    .map(|palette| palette.css())
                    .unwrap_or_default(),
            )
        };
        let expected = serde_json::to_string(&view_url("low://player")).unwrap();
        for tab in self
            .tabs
            .iter()
            .filter(|tab| pages::is_player_url(&tab.url))
        {
            if let Some(view) = &tab.view {
                if !view.url().is_ok_and(|url| pages::is_player_url(&url)) {
                    continue;
                }
                let state = json!({
                    "visible": tab.id == self.active && !self.panel && self.vault.is_none(),
                    "potato": potato, "theme": theme, "palette": palette,
                });
                // Recheck the JS document as navigation may race evaluation.
                let _ = view.evaluate_script(&format!(
                    "if(location.href==={expected}||location.href==={expected}+'/')window.lowPlayerState?.({state})"
                ));
            }
        }
    }

    fn sync_home_clock(&self) {
        let (enabled, potato) = {
            let store = lock_store(&self.ctx.store);
            let settings = store.settings();
            (
                settings.home_clock,
                settings.power.mode == crate::energy::Mode::Potato,
            )
        };
        if !enabled {
            return;
        }
        for tab in self
            .tabs
            .iter()
            .filter(|tab| tab.url == "low://home" && !tab.loading)
        {
            let Some(view) = &tab.view else { continue };
            if !view.url().ok().is_some_and(|url| {
                crate::ipc_policy::page_source(&url, cfg!(windows))
                    == crate::ipc_policy::Source::Home
            }) {
                continue;
            }
            let active = tab.id == self.active && !self.panel && self.vault.is_none();
            let expected = serde_json::to_string(&view_url("low://home")).unwrap();
            let _ = view.evaluate_script(&format!("if(location.href==={expected}||location.href==={expected}+'/')window.lowHomeClockPolicy?.({active},{potato})"));
        }
    }

    fn sync_home_note(&mut self) {
        let permit = lock_store(&self.ctx.store).settings().home_note.enabled()
            && !self.panel
            && self.vault.is_none();
        let expected = serde_json::to_string(&view_url("low://home")).unwrap();
        for tab in &mut self.tabs {
            if !permit || tab.id != self.active || !tab.exact_home_document() {
                tab.home_note_binding = None;
                continue;
            }
            if tab
                .home_note_binding
                .as_ref()
                .is_none_or(|b| b.document != tab.document)
            {
                let mut bytes = [0u8; 16];
                if getrandom::fill(&mut bytes).is_err() {
                    continue;
                }
                let token = bytes
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect::<String>();
                tab.home_note_binding = Some(HomeNoteBinding {
                    document: tab.document,
                    token: zeroize::Zeroizing::new(token),
                    acknowledged: false,
                    last_request: 0,
                });
            }
            let binding = tab.home_note_binding.as_ref().unwrap();
            if binding.acknowledged {
                continue;
            }
            let payload = json!({"instance":tab.instance,"document":binding.document,"token":binding.token.as_str()});
            // Only metadata is sent during the handshake. Saved note content
            // requires a separate explicit trusted Home load action.
            let script = format!("if(window.top===window&&(location.href==={expected}||location.href==={expected}+'/')&&document.readyState==='complete')window.lowHomeNoteBind?.({payload})");
            if let Some(view) = &tab.view {
                let _ = view.evaluate_script(&script);
            }
        }
    }

    fn home_note_command(&mut self, msg: &Value) {
        if self.panel
            || self.vault.is_some()
            || !lock_store(&self.ctx.store).settings().home_note.enabled()
        {
            return;
        }
        let cmd = msg["cmd"].as_str().unwrap_or("");
        if cmd == "home-note-ready" {
            // A completed JS renderer can ask for metadata again, never text.
            self.sync_home_note();
            return;
        }
        let active = self.active;
        let Some(index) = self
            .tabs
            .iter()
            .position(|tab| tab.id == active && tab.exact_home_document())
        else {
            return;
        };
        let tab = &mut self.tabs[index];
        let Some(binding) = tab.home_note_binding.as_mut() else {
            return;
        };
        if msg["instance"].as_u64() != Some(tab.instance)
            || msg["document"].as_u64() != Some(tab.document)
            || binding.document != tab.document
            || msg["token"].as_str() != Some(binding.token.as_str())
        {
            return;
        }
        if cmd == "home-note-bound" {
            binding.acknowledged = true;
            return;
        }
        if !binding.acknowledged || msg["confirmed"] != true {
            return;
        }
        let Some(request) = msg["request"]
            .as_u64()
            .filter(|n| (1..=9_007_199_254_740_991).contains(n))
        else {
            return;
        };
        if request <= binding.last_request {
            return;
        }
        binding.last_request = request;
        #[derive(serde::Serialize)]
        struct Reply<'a> {
            request: u64,
            token: &'a str,
            ok: bool,
            revision: Option<u64>,
            text: Option<&'a str>,
            error: Option<&'static str>,
        }
        let mut store = lock_store(&self.ctx.store);
        let reply = match cmd {
            "home-note-load" => Reply {
                request,
                token: binding.token.as_str(),
                ok: true,
                revision: Some(store.settings().home_note.revision()),
                text: Some(store.settings().home_note.text()),
                error: None,
            },
            "home-note-save" | "home-note-clear" => {
                let revision = msg["revision"].as_u64();
                let value = if cmd == "home-note-clear" {
                    Some("")
                } else {
                    msg["value"].as_str()
                };
                let result = revision
                    .zip(value)
                    .ok_or("Недопустимый запрос заметки.")
                    .and_then(|(revision, value)| store.save_home_note(revision, value));
                match result {
                    Ok(revision) => Reply {
                        request,
                        token: binding.token.as_str(),
                        ok: true,
                        revision: Some(revision),
                        text: None,
                        error: None,
                    },
                    Err(error) => Reply {
                        request,
                        token: binding.token.as_str(),
                        ok: false,
                        revision: None,
                        text: None,
                        error: Some(error),
                    },
                }
            }
            _ => return,
        };
        // Borrow saved text only for this exact active document, not a Value
        // clone, generic protocol response, chrome snapshot, or log.
        let Ok(payload) = serde_json::to_string(&reply) else {
            return;
        };
        let payload = zeroize::Zeroizing::new(payload);
        let expected = serde_json::to_string(&view_url("low://home")).unwrap();
        let script=zeroize::Zeroizing::new(format!("if(window.top===window&&(location.href==={expected}||location.href==={expected}+'/'))window.lowHomeNoteReply?.({})",payload.as_str()));
        drop(store);
        if let Some(view) = &tab.view {
            let _ = view.evaluate_script(&script);
        }
    }

    fn sync_home_motion(&mut self) {
        let (has_animation, permitted) = {
            let store = lock_store(&self.ctx.store);
            let configured = store.settings().home_animation.is_some();
            (
                configured,
                configured
                    && store.settings().power.mode != crate::energy::Mode::Potato
                    && !self.panel
                    && self.vault.is_none(),
            )
        };
        // A newly rendered GIF starts on its first frame, and cannot animate
        // until the native owner permits this exact active home document.
        // Deduplicate notifications so resource-meter ticks do no extra work.
        let expected = serde_json::to_string(&view_url("low://home")).unwrap();
        for tab in &mut self.tabs {
            if tab.url != "low://home" {
                tab.home_motion = None;
                continue;
            }
            if tab.loading || (!has_animation && tab.home_motion.is_none()) {
                continue;
            }
            // An explicit GET can change view.url before Started has reached
            // this event loop. Do not bind a home-motion permission to the
            // previous document; the subsequent complete generation retries.
            #[cfg(any(windows, target_os = "linux"))]
            if tab.reloadable_document > tab.document {
                continue;
            }
            let Some(view) = &tab.view else { continue };
            if view.url().ok().is_some_and(|url| {
                crate::ipc_policy::page_source(&url, cfg!(windows))
                    == crate::ipc_policy::Source::Home
            }) {
                let allow = permitted && tab.id == self.active;
                let state = (tab.document, allow);
                if tab.home_motion != Some(state)
                    && view
                        .evaluate_script(&format!("if(location.href==={expected}||location.href==={expected}+'/')window.lowHomeMotion?.({allow})"))
                        .is_ok()
                {
                    tab.home_motion = Some(state);
                }
            }
        }
    }

    fn sync_chrome(&mut self) {
        self.sync_home_clock();
        self.sync_player_state();
        self.sync_home_motion();
        self.sync_home_note();
        let tabs: Vec<Value> = self
            .tabs
            .iter()
            .map(|tab| {
                #[cfg(windows)]
                let paused = tab.background.paused;
                #[cfg(not(windows))]
                let paused = false;
                #[cfg(target_os = "linux")]
                let (permitted, permittable) = (
                    tab.linux_background.permitted_document == Some(tab.document),
                    tab.linux_permittable(),
                );
                #[cfg(not(target_os = "linux"))]
                let (permitted, permittable) = (false, false);
                json!({
                    "autoAllowed":permitted,"autoEligible":permittable,
                    "paused":paused,
                    "id": tab.id,
                    "title": tab.title.strip_suffix(" — LOW-BROWSER").unwrap_or(&tab.title),
                    "url": tab.url,
                    "active": tab.id == self.active,
                    "pinned":tab.pinned,
                    "sleeping":tab.view.is_none(),
                    "blocker":tab.blocker(self.active),
                    "document":tab.document,
                })
            })
            .collect();
        let tab = self.active_tab();
        let url = tab.map_or("", |t| t.url.as_str());
        let title = tab.map_or("", |t| t.title.as_str());
        let (layout, power, search, theme, palette, bookmarked, bookmark_bar, bookmark_links) = {
            let store = lock_store(&self.ctx.store);
            let settings = store.settings();
            (
                settings.layout.normalized(),
                settings.power,
                settings.search.clone(),
                settings.effective_theme().as_str(),
                settings.active_palette().cloned(),
                store.is_bookmarked(url),
                settings.bookmark_bar,
                store.bookmark_bar_links(),
            )
        };
        let status = self.status.as_deref();
        let profile = crate::profiles::active_info();
        let state = json!({
        "power":power,
        "layout": layout,
        "theme": theme,
        "profile": { "label":profile.label, "temporary": profile.temporary },
        "palette": palette,
        "sizes": [NAV, STRIP, RAIL, layout.sidebar_width],
        "frameless": crate::custom_frame(),
        "panel":self.panel,
        "vaultOpen":self.vault.is_some(),
        "vaultAvailable":self.vault_ready && !profile.temporary,
        "meter":cfg!(any(windows,target_os="linux")),
        "linuxEnergy":cfg!(target_os="linux"),
        "tabs": tabs,
        "active": self.active,
        "url": url,
        "title": title,
        "bookmarked": bookmarked,
        "bookmarkBar": { "enabled": bookmark_bar, "links": bookmark_links, "height": BOOKMARK_BAR },
        "blocked": self.ctx.blocked.load(Ordering::Relaxed),
        "status": status,
        "search": search,
        "session": *self.ctx.session,
           });
        self.status = None;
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
#[cfg(all(test, windows, target_arch = "x86_64"))]
#[path = "energy_webview_test.rs"]
mod energy_webview_test;

#[cfg(all(test, any(all(windows, target_arch = "x86_64"), target_os = "linux")))]
#[path = "bookmark_import_webview_test.rs"]
mod bookmark_import_webview_test;
#[cfg(all(test, any(all(windows, target_arch = "x86_64"), target_os = "linux")))]
#[path = "vault_webview_test.rs"]
mod vault_webview_test;

#[cfg(all(test, any(all(windows, target_arch = "x86_64"), target_os = "linux")))]
#[path = "player_webview_test.rs"]
mod player_webview_test;

#[cfg(all(test, any(windows, target_os = "linux")))]
#[path = "home_note_webview_test.rs"]
mod home_note_webview_test;

#[cfg(all(test, target_os = "linux"))]
#[path = "linux_energy_webview_test.rs"]
mod linux_energy_webview_test;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn vault_ipc_is_rejected_from_site_and_settings() {
        struct NoViews;
        impl ChildSpawner for NoViews {
            #[cfg(windows)]
            fn window_action(&self, _: &str) {}
            #[cfg(windows)]
            fn maximized(&self) -> bool {
                false
            }
            fn spawn_chrome(&mut self, _: &SpawnCtx, _: Rect) -> wry::Result<wry::WebView> {
                unreachable!()
            }
            fn spawn_tab(
                &mut self,
                _: &SpawnCtx,
                _: u64,
                _: &str,
                _: Rect,
                _: bool,
            ) -> wry::Result<wry::WebView> {
                unreachable!()
            }
        }
        let root = tempfile::tempdir().unwrap();
        let mut engine = Engine::with_store(
            Box::new(NoViews),
            "fixture".into(),
            Arc::new(|_| {}),
            Store::in_memory(),
            root.path(),
        );
        engine.vault_ready = true;
        for settings in [false, true] {
            for action in ["open", "list", "add", "reveal", "delete", "generate"] {
                let body=serde_json::json!({"cmd":"vault","action":action,"origin":"https://fixture.invalid","username":"synthetic-user","password":"synthetic-secret","confirmed":true}).to_string();
                let _ = engine.handle_ipc(
                    &body,
                    if settings {
                        crate::ipc_policy::Source::Settings
                    } else {
                        crate::ipc_policy::Source::Untrusted
                    },
                );
                assert!(engine.vault.is_none());
                assert!(engine.status.is_none());
            }
        }
        let formatted = format!("{:?}", AppEvent::Chrome("synthetic-secret".into()));
        assert!(!formatted.contains("synthetic-secret"));
        assert!(!root.path().join("vault-index-v1.json").exists());
        for settings in [false, true] {
            let _ = engine.handle_ipc(
                r#"{"cmd":"bookmarks-import-confirm","confirmed":true,"request":1,"token":"fake"}"#,
                if settings {
                    crate::ipc_policy::Source::Settings
                } else {
                    crate::ipc_policy::Source::Untrusted
                },
            );
            let _=engine.handle_ipc(r#"{"cmd":"bookmarks-import-preview","request":1,"value":"<!DOCTYPE NETSCAPE-Bookmark-file-1><DL></DL>"}"#,if settings {crate::ipc_policy::Source::Settings} else {crate::ipc_policy::Source::Untrusted});
            assert!(engine.bookmark_import.is_none());
            assert!(lock_store(&engine.ctx.store).bookmarks().is_empty());
        }
    }
    #[test]
    fn custom_sidebar_width() {
        let layout = TabLayout {
            edge: Edge::Left,
            compact: false,
            sidebar_width: 344,
            ..Default::default()
        };
        let expected = rect(344., NAV, 656., 648.);
        let actual = content_bounds(1000., 700., layout, false, false);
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
                false,
            );
            assert_eq!(bounds.position, rect(x, y, w, h).position);
            assert_eq!(bounds.size, rect(x, y, w, h).size);
            let with_bar = content_bounds(
                1000.,
                700.,
                TabLayout {
                    edge,
                    compact,
                    ..Default::default()
                },
                expanded,
                true,
            );
            assert_eq!(
                with_bar.position,
                rect(x, y + BOOKMARK_BAR, w, h - BOOKMARK_BAR).position
            );
            assert_eq!(
                with_bar.size,
                rect(x, y + BOOKMARK_BAR, w, h - BOOKMARK_BAR).size
            );
        }
    }
}
