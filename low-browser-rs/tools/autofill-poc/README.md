# Autofill isolated-context synthetic marker experiment (not a browser feature)

Base candidate: `f584640ba81cff86f3202855bb898d04637f00ff`.
This experimental standalone test crate is deliberately outside the LOW Browser
dependency graph, IPC, assets, Vault and Chrome. It does not retrieve or accept
real credentials, expose a user feature, change OS trust, or ship in a release.
The fixed synthetic marker is the only value the isolated payload writes.

## Run

```sh
cargo test --locked
python3 chromium_marker.py /path/to/sandboxed/chromium
```

The Python test requires Playwright, OpenSSL and certutil (NSS). It starts only
loopback HTTPS fixture servers, creates a temporary CA and NSS profile, and
disables certificate-error overrides. An unrelated certificate must fail.
It does not start a system trust import or expose a remote debugging port.

Cloud results: 3 Rust tests passed. Real sandboxed Chromium CDP test passed
using locally trusted disposable HTTPS, exact two-origin matching, verified
isolated context unique ID, hostile main-world prototypes/globals, stale
context after reload and cross-port navigation, wrong nonce/replay,
same-origin DOM replacement and SPA URL mutation, wrong form action and
ambiguous/hidden/new-password forms, child-frame denial, invalid certificate
denial, no submit. This is **Chromium CDP mechanism evidence only**.

## Native gates still required before credential release

* Windows WebView2: use Microsoft's native `ICoreWebView2::CallDevToolsProtocolMethod`
  and DevTools events. Register Runtime context events before enabling Runtime;
  resolve actual main-frame ID with Page.getFrameTree, create isolated world
  with random world name and grantUniveralAccess=false, correlate event
  `executionContextCreated` to frame ID/name/context ID and require the event's
  system-unique context ID. Invoke only fixed isolated probe/confirm functions
  using uniqueContextId with no user-controlled methods or expressions. Await
  each call before next; fail closed if command/result/context is unsupported.
  Never fall back to Wry generic evaluate_script or expose debug port. Require
  native committed successful HTTPS navigation without certificate bypass.
* Linux WebKitGTK: use named-world main-frame
  `webkit_web_view_evaluate_javascript` or `call_async_javascript_function`, not
  the default Wry script world. Fixed bootstrap and isolated probe retain
  exact DOM refs plus a random one-shot nonce; confirmation in a new world
  after navigation must not possess nonce/ref state. Require native
  `get_tls_info` with no error flags and actual TLS errors policy FAIL.
  Test whether new documents/worlds and BFCache restoration actually destroy
  or invalidate state; use pagehide guard and native navigation generation.
* Native test fixtures should run in disposable Windows and Ubuntu CI
  machines, with test CA only in the runner's disposable trust context and
  strict certificate validation; prove both known-valid and unrelated bad CA.
  Do not disable sandboxing/TLS checks or install trust certificates on
  developer workstations. Test both supported native engines independently.
* Bind request/confirmation to active ordinary profile, native tab instance,
  document generation, actual live top-level HTTPS origin including effective
  port, full URL, explicit trusted chrome gestures, TLS validity, 15 second
  expiry, one-shot nonce and isolated form identity. Invalidate on navigation,
  redirect, same-document URL change, tab switch/close/reload/unload or
  profile change. Native events and isolated guards are BOTH required.
* Production form selection needs further coverage (including ancestor
  visibility/occlusion, cross-field overrides, form ownership and framework
  compatibility). This intentionally conservative fixture uses explicit
  username/current-password autocomplete and does not dispatch events,
  click or submit. Sites own the DOM and can read any filled values; never
  promise prevention of a site's own submission or transmission.
* Current cloud lacks GTK/WebKit pkg-config dev packages and Xvfb; existing
  WebKitGTK shared library alone is insufficient. Attempted disposable
  Xorg dummy display failed to establish local listening sockets. Windows
  WebView2 is not available on this Linux host. The native tests above have
  not passed or been implemented here; no production credential handling
  must be enabled based on this PoC.

Primary API references:

- https://learn.microsoft.com/en-us/microsoft-edge/webview2/reference/win32/icorewebview2
  (ExecuteScript can run in a new document after NavigationStarting)
- https://chromedevtools.github.io/devtools-protocol/tot/Runtime/
- https://chromedevtools.github.io/devtools-protocol/tot/Page/
- https://webkitgtk.org/reference/webkit2gtk/stable/class.WebView.html
- https://webkitgtk.org/reference/webkit2gtk/stable/method.WebView.get_tls_info.html
