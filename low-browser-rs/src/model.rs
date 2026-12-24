//! События, которые приходят в главный event loop приложения.

/// Единый тип пользовательского события для winit и tao.
#[derive(Clone)]
pub enum AppEvent {
    /// Сообщение из JS любого webview (оболочка или страница low://).
    Ipc(u64, String),
    TrustedPage(u64, crate::ipc_policy::Source, String),
    Shortcut(u64, crate::ipc_policy::Shortcut),
    Page(u64, bool),
    Download(u64, bool),
    Activity(u64, u64, String),
    #[cfg(windows)]
    Meter(u64, Option<crate::meter::Reading>),
    #[cfg(windows)]
    Checked(u64, u64, String),
    #[cfg(windows)]
    Suspended(u64, u64, bool),
    #[cfg(target_os = "linux")]
    LinuxMeter(u64, Option<crate::linux_meter::Reading>),
    #[cfg(target_os = "linux")]
    LinuxChecked(u64, u64, bool),
    Chrome(String),
    VaultImportExpired(String),
    #[cfg(all(windows, target_arch = "x86_64"))]
    Update(crate::update::State),
    Settings(u64, String),
    ZapretMetadata(u64, Result<crate::zapret_info::ReleaseInfo, &'static str>),
    /// Смена document title во вкладочном webview: (id вкладки, новый заголовок).
    Title(u64, String),
    /// Запрос открыть URL в новой вкладке (window.open, цель _blank).
    NewTab(u64, String),
}

impl std::fmt::Debug for AppEvent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never format IPC bodies, page URLs or credential-bearing values.
        f.write_str(match self {
            Self::Ipc(..) => "Ipc([redacted])",
            Self::TrustedPage(..) => "TrustedPage([redacted])",
            Self::Shortcut(..) => "Shortcut",
            #[cfg(target_os = "linux")]
            Self::LinuxMeter(..) => "LinuxMeter",
            #[cfg(target_os = "linux")]
            Self::LinuxChecked(..) => "LinuxChecked",
            Self::Chrome(..) => "Chrome([redacted])",
            Self::VaultImportExpired(..) => "VaultImportExpired",
            Self::Settings(..) => "Settings([redacted])",
            Self::ZapretMetadata(..) => "ZapretMetadata",
            Self::Page(..) => "Page",
            Self::Download(..) => "Download",
            Self::Activity(..) => "Activity",
            #[cfg(windows)]
            Self::Meter(..) => "Meter",
            #[cfg(windows)]
            Self::Checked(..) => "Checked",
            #[cfg(windows)]
            Self::Suspended(..) => "Suspended",
            #[cfg(all(windows, target_arch = "x86_64"))]
            Self::Update(..) => "Update",
            Self::Title(..) => "Title",
            Self::NewTab(..) => "NewTab",
        })
    }
}
