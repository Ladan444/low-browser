# Deliberate synthetic credential arguments — research only

This extends the successful synthetic marker gate at d9cc442. All code is
under integration tests; the test uses two fixed obviously synthetic strings.
No production feature, ordinary page IPC command, Vault record read, or UI
is added. The native test profile is disposable and uses the existing
ephemeral hosted CI TLS fixture. The test server rejects any POST.

## Evidence expected from native CI

1. A native successful top-level HTTPS navigation and live URL, document
   generation (actual native navigation/source/URI events), isolated top-frame
   world, probe with exact form refs and one-shot nonce, then explicit
   simulated trusted chrome selection before any synthetic backend read.
2. Confirmation checks the native generation/live origin/full URL/TLS and
   the fixture's active non-temporary profile and tab identity, an opaque
   chrome token, selected record ID, expiry, then rechecks native stamp
   after the synthetic backend read.
3. Windows: native WebView2 CallDevToolsProtocolMethod using a fixed
   Runtime.callFunctionOn declaration and typed arguments, with the
   previously verified system-unique isolated execution context ID.
   Linux: native WebKitGTK call_async_javascript_function with fixed body,
   registered named top-frame world and typed GLib a{sv} dictionary.
   No username/password in an eval expression, injected initialization
   script, ordinary page IPC, callback payload, log or URL.
4. Isolated confirm synchronously consumes its nonce, rechecks exact
   document URL/origin/top-frame/refs and eligibility, then writes both
   fields using its native DOM setter; no click, event dispatch or submit.
   Host gets boolean only. A separate isolated world reads back synthetic
   values to assert equality without logging them.
5. Tests exercise actual Wry ordinary page IPC into a discard-only fixture
   sink, native same-URL reload, cross-port navigation, SPA native URI
   change, replaced form, ambiguous form, stale late native transport and
   wrong isolated nonce/replay; fake profile/tab/record/temporary/consent/
   backend errors deny before dispatch. The fixture selection and backend
   are deliberately simulated; this is NOT proof that production profile,
   actual Vault, or Chrome UI integration exists or is secure.

The Linux typed argument binding is feature-gated on WebKitGTK v2_40.
The project uses v2_38 in ordinary release builds; the new target-specific
dev-dependency requests v2_40 ONLY for the test. The older v2_38
run_async_javascript_function_in_world C API exists but is not wrapped by
the current Rust crate's generated binding. Production Linux autofill
must remain disabled unless a supported typed argument API is available
and independently tested; never fall back to generic interpolation.

Primary API documentation:
- https://webkitgtk.org/reference/webkit2gtk/2.40.2/method.WebView.call_async_javascript_function.html
- https://chromedevtools.github.io/devtools-protocol/tot/Runtime/
- https://learn.microsoft.com/en-us/microsoft-edge/webview2/reference/win32/icorewebview2

## Proposed production async adapter (not implemented)

Never copy the integration-test synchronous callback wait and event
pumping into production. Keep one host-owned cancellable attempt state
machine per browser, routed through the existing main-thread AppEvent
queue. Every callback is tagged with a random request ID, native tab
instance/generation, exact live URL/origin, active profile ID and phase.
Cancel on any native navigation/source change, process failure, view
discard, profile change, tab switch/close, window shutdown, expiry,
certificate failure or explicit cancellation. Ignore stale callbacks.

1. User explicitly opens the isolated Chrome key control. Host captures
   a native stamp (exact HTTPS origin and effective port, healthy TLS
   and no certificate override, loaded top-level visible document,
   ordinary non-temporary active profile/tab). Dispatch fixed isolated
   form probe asynchronously, no secrets. Store the document-local nonce
   and exact DOM refs only inside isolated world. A successful current
   callback permits asking Vault for matching **suggestions**, not passwords.
2. Do not block the UI while the OS credential store works. On a
   profile-bound worker owned by the application, use the separate
   private Vault::suggestions_for_origin API (only id and zeroized
   username). If the selected backend/handle is not thread-safe, create
   that worker's own profile-bound backend instance or leave unavailable.
   Return only matching suggestion IDs/usernames to isolated Chrome, never
   ordinary page IPC. Show canonical ASCII HTTPS origin and profile label,
   not site title. Bind an opaque chrome token to the selected record list
   and attempt; a trusted actual user action must confirm a single record.
3. Consume that attempt once, validate current native state and commit a
   fresh isolated preflight if necessary. Only then have the profile-bound
   worker use Vault::credential_for_autofill(id, expected_origin). Its
   private Zeroizing username/password values are never serialized to
   the Chrome controller or ordinary page IPC. On callback revalidate
   active profile, tab, native navigation generation/source/URL/TLS and
   current request phase; reject if stale, drop/zeroize the record.
4. On UI thread invoke the fixed typed native call with that record's
   values. No blocking, no arbitrary CDP or script chosen by page.
   Windows requires event-correlated system-unique context, no remote
   port, no fallback to ExecuteScript. Linux requires persistent registered
   named world and supported typed a{sv} API; native document nonce/ref
   guard is mandatory because its named world can be reused after navigation.
   The isolate rechecks exact top-level HTTPS URL/origin and same form
   refs immediately before writes; consume nonce before writing and return
   boolean only. Native async callback again checks request phase/stamp
   before reporting a generic success/failure. Never log request bodies,
   credentials or raw callback/exception output; short-lived OS/renderer/
   argument copies cannot all be guaranteed zeroized.
5. On explicit cancellation or stale callback, don't dispatch new
   arguments and don't retry. A dispatched async call cannot be assumed
   cancellable on Windows; the isolated nonce/ref and origin guards remain
   the final boundary. UI should not allow tab-switch continuation while
   the commit is being queued; no silent autofill or form submission.
   Sites own their DOM after consent and may observe/transmit values;
   preventing all site-side behavior is not a promise this feature can make.

Do not enable real credentials until native typed argument tests pass on
both engines and a separate production integration verifies actual profile
isolation, trust/user gesture, Vault worker lifecycle, denial paths and
secret-free logs. A failed runtime capability check must leave normal
manual vault management available and autofill disabled.
