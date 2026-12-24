# Production-shaped asynchronous autofill adapter – test-only research

Base research had successful native synthetic typed argument transport
on Windows WebView2 and Linux WebKitGTK. This new adapter is an independent
test-only lifecycle slice. The application executable, page assets, actual
Chrome IPC, current profile manager and production autofill UI do not link
or expose it. It is not a browser feature or release candidate.

## Boundary and asynchronous contracts

- The existing native test harness supplies a proven actual Wry live
  document stamp, matching successful HTTPS load, native navigation/source
  generation, and isolated context name/unique ID; the world is established
  with the existing **test-only synchronous fixture**. The new adapter
  cannot establish a trusted world from ordinary IPC. Production wiring
  still needs a nonblocking, cancellable context-bootstrap owner for the
  WebView's lifecycle. Do not copy fixture callback polling/event pumps
  into the live UI.
- The adapter owns one random expiring request with independent document
  nonce, single-use Chrome selection token, exact native URL/origin,
  native tab instance/document generation, and locked profile ID and
  canonical directory. Caller supplies a trusted native live snapshot
  on every callback and immediately before native dispatch; no site
  reported URL, account ID, or native world name is treated as authority.
- Begin requires simulated explicit Chrome gesture; asynchronous fixed
  native isolated probe validates exact origin and form refs. A current
  positive result is the only way to request matching account suggestions.
  The private OS worker returns only ID + Zeroizing username suggestions,
  never a password in an offer. Explicit single-record selection consumes
  the offer token; wrong account/origin/profile/tab/nonce/expiry/state
  denies before requesting a credential. Only the matching real profile
  worker may accept a command – it separately checks captured ID/path.
- The worker opens the real OS backend lazily, inside its own thread, from
  a locked, explicitly captured profile (no global active-profile switch).
  It calls existing strict Vault::suggestions_for_origin and
  Vault::credential_for_autofill APIs. No real user profile is opened in
  the fixture. The test-only private opener selects the actual
  Secret Service/Credential Manager backend. No file/password fallback.
  Cancellation flag + expiry checked before and after the OS read.
- The private channel carries non-Debug/non-Serialize zeroized credential
  only for a matching request. Stale callback results are dropped (including
  stale credentials), not logged or sent to Chrome. Every effect checks
  phase, same native binding and deadline. The final dispatch again
  compares a fresh live native stamp and cancellation/expiry.
- Dispatch uses actual callback-only native typed arguments; no waiting,
  synchronous pump, generic main-world secret interpolation or ordinary
  IPC. Windows uses fixed Runtime.callFunctionOn declaration and
  system-unique isolated context, caller-owned Zeroizing serialized UTF-8
  and UTF-16 buffers (no credential-bearing HSTRING). Native callback
  deserializes only a boolean; exception content is ignored. Linux uses
  actual typed WebKit call_async_javascript_function and persistent
  isolated world. Credential values are borrowed from Vault Zeroizing
  buffers and dropped after native arguments are accepted. OS/renderer/
  immutable native buffers cannot all be promised zeroized.
- The isolated fixture's nonce/form refs are consumed once; it checks exact
  top frame, HTTPS origin/full URL, same refs, no ambiguous/hidden/non-login
  fields and same-origin POST target before native DOM setter; no click,
  input/change event, or form submission. The application must never claim
  a site cannot read or transmit values after the user deliberately fills.
- Cancellation can only prevent work not yet dispatched; already accepted
  native calls cannot be assumed cancellable. The isolated origin/nonce/
  form guard is final. A real UI integration must prevent switching/closing
  a pending native target while dispatch is queued, invalidate on every
  native navigation/source/context/process change, and handle app shutdown.

## Native fixture acceptance

Actual disposable locked profile A contains a selected synthetic account at
the proper HTTPS port and another at a different port; locked profile B
contains a different synthetic account at the same origin. On Linux the
runner starts a new D-Bus Secret Service/keyring with fresh XDG paths;
Windows uses the actual Credential Manager with opaque random IDs.
Only exact synthetic records are written/removed, with teardown cleanup.
Native positive selection reads the actual OS-backed record via the async
worker, delivers typed arguments and independently verifies synthetic
fields; the HTTPS fixture rejects any POST.

Negative acceptance: no gesture, wrong token/account/profile/tab, temporary
profile, native same-URL reload, other port, ambiguous form, cross-profile
worker misrouting, native stale credential completion, explicit cancel,
elapsed timeout, stale native dispatch, actual OS record deleted after
offer. Existing native marker/typed synthetic proof retains direct stale
context/form mutation/ordinary IPC/nonce/certificate-denial checks.
The native fixture's simulated user gesture/tab selection is not evidence
that the production Chrome controller integrates this feature.

## Required next gate

Keep the feature disabled until production integrates an authoritative
native tracker/context owner and actual trusted Chrome account dialog,
with no ordinary-page capability, one host-owned cancellable attempt,
nonblocking AppEvent-compatible callbacks, verified active profile lifetime,
and secret-free logs. Coordinate the worker with existing manual Vault
mutations: this test worker is read-only and owns an index snapshot, so
production must serialize Vault access or reopen/refresh a profile-bound
worker snapshot safely before selection, not race concurrent index writes.
Close/join worker outside the UI thread after cancelling attempts; never
read old data from a released profile lock.

Linux typed argument API requires WebKitGTK v2.40; current production
minimum v2.38 remains unchanged because the feature is requested only by
the existing test dev dependency. Unsupported production runtime must
disable autofill; no fallback to generic evaluation or raw IPC. Windows
CDP uniqueContextId support also needs fail-closed runtime capability
verification. No release feature should be enabled solely on a successful
research run.
