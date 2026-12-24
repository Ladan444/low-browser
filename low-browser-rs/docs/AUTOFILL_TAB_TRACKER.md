# Native document tracking: staged revocation-only boundary

This independent test-only increment on 35dcf44 preserves the existing
manual Vault and all product binaries. Previous native synthetic HTTPS,
typed argument and OS-store gates at research 0b0a9c8 are independent:
they do not authorize actual browser tabs. No feature, credential transport,
site injection, selection IPC, or Linux API/minimum changes here.

The observer owns a cloned COM ICoreWebView2 or WebKit WebView handle,
never borrows a Wry WebView from its own TabView. Native callback registration
is optional and Windows partial registration rolls back on failure. Native
signals revoke a monotonically changing witness; terminal drop poisons it
before disconnecting callbacks and before dropping the view. Overflow fails
closed. The native callbacks only mutate a thread-affine cell. The witness
is intentionally not a credential target and cannot turn into one. Both
regular Engine navigation commands and native load/source/process changes
revoke it; tab switch, new tab, discard, close, restore and exit own the
observer lifetime. Profile launch opens a different process and revokes
active selection in the originating process. This observer is enabled
only in the disposable native Vault UI fixture. No worker consumes it.

The actual current ChildSpawner starts the initial URL inside the Wry builder
before Engine receives a handle. The observer therefore cannot certify the
initial committed document; it grants **nothing**, including after navigation.
The separate native fixture only checks revocation on a subsequent direct
native load and Engine tab lifetime. Tests use synthetic page content and
no real user secrets. Do not equate this with authoritative TLS/frame proof.

## Required next integration and acceptance contract

* Change only participating site views to an explicit blank construction,
  attach owner/tracker, disable engine-native password auto-save/autofill,
  register runtime callbacks/world and then navigate the requested URL.
  Internal pages, Chrome, restored/discarded view and temporary profiles
  must not inherit previous authority. Failure to attach, query capability,
  or register any required handler excludes that view from autofill.
* TabView owns independent platform handles; an epoch is revoked
  synchronously before LOW navigations/history/reload, tab visibility
  and profile exit, and on native signals. Asynchronous private callback
  channel contains correlation IDs/results, never generic AppEvent
  credential clones. A wake event contains no sensitive payload. On queue
  overload, timeout, malformed result, process loss, saturation, capability
  unknown or commit lock error, cancel and erase the pending operation;
  no UI event pump or nested wait in production.
* Windows: before first site navigation subscribe to NavigationStarting
  (NavigationId; redirects can share ID, so generation still changes),
  ContentLoading (reject error page), NavigationCompleted (same ID;
  IsSuccess=true; no web error), SourceChanged and ProcessFailed; on
  ICoreWebView2_14 or later subscribe to ServerCertificateErrorDetected
  and reject/invalidate, never override validation. Unsupported/unknown
  certificate policy or cached certificate exception fails closed. Native
  exact Source HTTPS must equal CDP Page.getFrameTree's root URL and
  securityOrigin, including effective port; bind root frameId + loaderId,
  correlate Runtime.executionContextCreated (nondefault named isolated
  world, frameId, local ID plus system unique ID), compare the authoritative
  top frame again before and after the callback. Require positive
  certificate/security-state evidence for this exact navigation, not just
  IsSuccess or isSecureContext. Verify native support for relevant CDP
  security-state/certificate metadata before making it a production gate;
  if unavailable or not correlatable, deny. Track Page.frameNavigated
  for root and same-document changes, frame detachment and context
  destruction/clear; lack of context/loader/URL continuity denies.
* Linux: use the native WebKit top-level load-changed signal for
  Started/Redirected/Committed/Finished, reject failed or TLS-error signal
  and process termination, get_tls_info at committed/current HTTPS
  (actual certificate present, errors empty); no invalid certificate
  exception or TLS-ignore settings. URI changes revoke. Document-start
  top-frame named world registered before navigation provides independent
  isolated nonce and document identity, verified again using typed
  call_async_javascript_function with fixed code and exact HTTPS
  href/origin. This typed API requires v2.40; remain off at v2.38
  default. Explicit opt-in supported build or no Linux autofill; no
  string interpolation. WebKit has no public CDP frame/loader ID here;
  use native committed-load generation + isolated world nonce + exact URL
  and top-level check, never pretend a Wry Page event is a native ID.
* Contract: an unforgeable private ActiveDocument proof includes process
  profile lock binding, tab ID + view instance, epoch/generation,
  exact canonical HTTPS href/origin, platform native commit/frame/world
  identity, expiry and nonce. It expires on any uncertainty. Only
  authoritative owner can create it. Begin offer requires live proof
  and explicit trusted Chrome request. Confirm selected opaque row needs
  one-shot offer token, same exact current proof, isolated unambiguous
  form references, no automatic submit, and exclusive Vault worker lease
  through final acknowledged native typed dispatch. Before dispatch and in
  isolated code recheck all applicable proof. Ordinary site cannot generate
  a credential request. Preserve no-secret event/log/renderer outputs.
* Native acceptance: reuse disposable trusted loopback TLS fixture from
  research, actual native Chrome/TabView, independent exact-host/different
  port, untrusted certificate without exception, HTTP, redirects,
  same-document URL, navigation during pending query, iframes, failed
  navigation, reload, tab switch/discard/restore, process loss, profile
  exit, temporary profile, stale nonce/form, ambiguous/hidden fields,
  backend failure, and explicit account selection. For Windows require
  actual positive proof of certificate policy, exact navigation association
  and unique CDP context; for Linux require native TLS and named-world
  identity, explicit capability. Test callback ordering, bounded queue,
  revocation before late callback and early native view destruction.
  Use only synthetic credentials in disposable OS stores/CA, exact
  cleanup, no certificate bypass or user-PC changes. Real typed worker
  result may be tested only after this gate passes; no autofill button or
  real credential release in this increment.
