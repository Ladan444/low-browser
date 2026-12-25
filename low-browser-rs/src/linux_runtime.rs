//! Runtime capability is only a prerequisite for a future, independently
//! verified native autofill owner. No credential dispatch is enabled here.
use std::ffi::CStr;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Eligibility {
    Unsupported,
    Legacy,
    ModernStaging,
}

fn classify(version: Option<(u32, u32)>, call: bool, finish: bool) -> Eligibility {
    match version {
        Some((2, minor)) if minor >= 40 && call && finish => Eligibility::ModernStaging,
        Some((2, minor)) if minor >= 38 => Eligibility::Legacy,
        _ => Eligibility::Unsupported,
    }
}

fn lookup(name: &CStr) -> *mut libc::c_void {
    // This is the process's actual loaded WebKit, not a package manager report.
    // SAFETY: dlsym returns a raw pointer; no dereference here.
    unsafe { libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr()) }
}

fn version_symbol(name: &CStr) -> Option<u32> {
    let symbol = lookup(name);
    if symbol.is_null() {
        return None;
    }
    // SAFETY: only called for WebKit's two documented guint(void) version accessors.
    let get_version: unsafe extern "C" fn() -> u32 = unsafe { std::mem::transmute(symbol) };
    Some(unsafe { get_version() })
}

fn probe_loaded() -> Eligibility {
    let version = version_symbol(c"webkit_get_major_version")
        .zip(version_symbol(c"webkit_get_minor_version"));
    classify(
        version,
        !lookup(c"webkit_web_view_call_async_javascript_function").is_null(),
        !lookup(c"webkit_web_view_call_async_javascript_function_finish").is_null(),
    )
}

fn loaded_eligibility() -> Eligibility {
    static ELIGIBILITY: std::sync::OnceLock<Eligibility> = std::sync::OnceLock::new();
    *ELIGIBILITY.get_or_init(probe_loaded)
}

/// Refuse a directly launched modern build when the runtime is incompatible.
/// Legacy has no typed autofill capability even on a modern runtime.
pub(crate) fn can_start() -> bool {
    if cfg!(feature = "linux-modern-staging") {
        loaded_eligibility() == Eligibility::ModernStaging
    } else {
        loaded_eligibility() != Eligibility::Unsupported
    }
}

/// The two builds preserve their own independent gates. A modern binary
/// directly launched against an older or incomplete runtime still cannot
/// release credentials. Future native owner must additionally prove TLS,
/// active document, account consent and typed dispatch; this patch only probes.
pub(crate) fn report() -> &'static str {
    match (cfg!(feature = "linux-modern-staging"), loaded_eligibility()) {
        (_, Eligibility::Unsupported) => "unsupported-runtime; autofill-disabled",
        (true, Eligibility::ModernStaging) => "modern-staging; autofill-disabled",
        (true, Eligibility::Legacy) => "modern-build-runtime-incompatible; autofill-disabled",
        (false, _) => "legacy-build; autofill-disabled",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capability_requires_version_and_both_symbols() {
        assert_eq!(classify(None, true, true), Eligibility::Unsupported);
        assert_eq!(
            classify(Some((2, 37)), true, true),
            Eligibility::Unsupported
        );
        assert_eq!(classify(Some((3, 0)), true, true), Eligibility::Unsupported);
        assert_eq!(classify(Some((2, 38)), true, true), Eligibility::Legacy);
        assert_eq!(classify(Some((2, 40)), true, false), Eligibility::Legacy);
        assert_eq!(classify(Some((2, 40)), false, true), Eligibility::Legacy);
        assert_eq!(
            classify(Some((2, 40)), true, true),
            Eligibility::ModernStaging
        );
    }
}
