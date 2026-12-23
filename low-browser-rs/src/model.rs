//! События, которые приходят в главный event loop приложения.

/// Единый тип пользовательского события для winit и tao.
#[derive(Debug, Clone)]
pub enum AppEvent {
    /// Сообщение из JS любого webview (оболочка или страница low://).
    Ipc(u64, String),
    Page(u64, bool),
    Download(u64, bool),
    Activity(u64, u64, String),
    #[cfg(windows)]
    Meter(u64, Option<crate::meter::Reading>),
    #[cfg(windows)]
    Checked(u64, u64, String),
    #[cfg(windows)]
    Suspended(u64, u64, bool),
    Chrome(String),
    #[cfg(all(windows, target_arch = "x86_64"))]
    Update(crate::update::State),
    Settings(u64, String),
    /// Смена document title во вкладочном webview: (id вкладки, новый заголовок).
    Title(u64, String),
    /// Запрос открыть URL в новой вкладке (window.open, цель _blank).
    NewTab(u64, String),
}
