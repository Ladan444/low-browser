# LOW local CSS compatibility prototype
Not a general WebExtension engine.

| Runtime / scope | Native capability (official docs) | LOW safe subset |
|---|---|---|
| Windows WebView2 | Browser extension flag + local unpacked extension folder; AddBrowserExtension and GetBrowserExtensions; browser extension UI (toolbar badges, actions, popups) has no host. Runtime >= 120.0.2210.55 required. | Native extension loader remains disabled. CSS-only manifest import below. |
| Linux WebKitGTK | Native WebKitWebExtension modules are compiled shared libraries running in web process, NOT Firefox/Chrome WebExtension packages. | Same CSS-only manifest import, through Wry renderer. |
| Chrome/Firefox JS scripts, permissions, background/service workers, action popup, API storage, tabs, downloads, CRX/XPI | Not tested/supported here. Linux has no equivalent browser-extension API through Wry. | Rejected; not simulated. |

## Accepted local format
Explicit opt-in from Settings: select unpacked manifest.json and all referenced CSS files.
One package per profile. Manifest version 2 or 3, name, version, optional description, content_scripts only. Exact HTTP(S) origin with /* match path; optional explicit exact non-default port for local development. No wildcard hosts or schemes, no low.* or low://. Top-level document only.
CSS restricted to simple ASCII selectors and literal whitelisted style properties; no URL, @import, comments, escape sequences, functions, JS, permissions, custom variables, remote resources, subframe injection. Any unsupported field or file fails closed.
Stored profile-local after preview lists origins and explicit confirmation. No external file references or credentials stored. Revalidate stored data. Host-generated script repeats origin and top-frame checks before applying. Removal removes LOW-owned styles from active and other open same-profile tabs when possible and prevents future application; a malicious site may choose to copy styles it receives.
No new IPC primitive is exposed to websites. Do not enable native arbitrary extensions via Wry.
Site CSS may not apply under sites' own CSP; this prototype does not circumvent CSP.

## Primary sources
- Microsoft WebView2 Win32 Profile7: https://learn.microsoft.com/en-us/microsoft-edge/webview2/reference/win32/icorewebview2profile7
- Microsoft secure WebView2 guidance: https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/security
- Wry 0.58.2 Windows builder methods: https://docs.rs/wry/0.58.2/wry/trait.WebViewBuilderExtWindows.html
- WebKitGTK WebExtension C API: https://webkitgtk.org/reference/webkit2gtk-web-extension/unstable/class.WebExtension.html
- Chromium content scripts: https://developer.chrome.com/docs/extensions/develop/concepts/content-scripts
- Firefox/Mozilla match patterns: https://developer.mozilla.org/en-US/docs/Mozilla/Add-ons/WebExtensions/Match_patterns

The synthetic fixture in tools/fixtures/css-extension is original local test material. Browser-native tests reuse the existing loopback settings/IPC fixture; do not download or execute marketplace extensions.
