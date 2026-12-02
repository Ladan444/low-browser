//! События, которые приходят в главный event loop приложения.

/// Единый тип пользовательского события для winit и tao.
#[derive(Debug, Clone)]
pub enum AppEvent {
    /// Сообщение из JS любого webview (оболочка или страница low://).
    Ipc(String),
    /// Смена document title во вкладочном webview: (id вкладки, новый заголовок).
    Title(u64, String),
    /// Запрос открыть URL в новой вкладке (window.open, цель _blank).
    NewTab(String),
}
