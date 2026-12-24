# Test-only asynchronous native context ownership

This research slice replaces only the actual OS-vault synthetic acceptance
harness's synchronous world bootstrap with a bounded callback-driven owner.
It does not wire a real Chrome UI, browser IPC, real credentials or a
production feature. The previously proven native navigation/TLS tracker is
still supplied by the test harness; integrating it into the production
engine remains a separate acceptance gate.

Windows: register native CDP context-created/destroyed/cleared events before
Runtime.enable; dispatch fixed Runtime.enable, Page.enable, Page.getFrameTree,
Page.createIsolatedWorld, second Page.getFrameTree, and credential-free
Runtime.evaluate bootstrap in successive outer event-loop turns. Require
canonical live top-frame URL/effective origin, frame ID and unchanged loader
ID, random world name, non-default context in same frame, event integer ID
equal to create-world response and system-unique context ID. Handle creation
event arriving before or after method reply. Never accept arbitrary CDP
methods or a default/main-world credential path. No nested native calls
inside WebView2 completion handlers; bounded private nonblocking queue,
request IDs, phase and 10-second expiry fail closed. Native navigation
start/source/process events advance epoch. Destroy of the actual active
context or all contexts invalidates its lease; stale old contexts cannot
satisfy new request.

Linux: register the fixed document-start top-frame script in the owning
view's named UserContentManager world before navigating the fixture, exact
synthetic HTTPS origin allowlist, then use typed native asynchronous
call_async_javascript_function to check registered world, top-level exact
URL/HTTPS origin and secure context. Native load/redirect/source/failure
events revoke the epoch. Remove exact user script/signals on owner drop.
WebKitGTK 2.40 API remains test-dev-only; no production minimum change.

A returned WorldBinding is a revocable UI-thread-only native lease, not an
opaque string accepted from ordinary content. Owner cancel/drop or relevant
native invalidation revokes it even when the live top-level URL remains
unchanged. Adapter rechecks lease at start, every private callback and
immediately before typed argument dispatch, together with actual live
document/context/profile/tab/expiry/cancellation checks. Existing OS
selection tests now use the owner, plus explicit cancel/late callback,
reload while bootstrap pending, revocation of ready context and rejection
of already queued private synthetic credential on owner cancellation.
Only the fixture pumps UI events while waiting for proof; owner and
adapter do not pump or wait synchronously.

Local verification: cargo metadata locked/no-deps, formatting, diff check;
standalone extracted shared state machine (mock platform, no native ABI)
passed both CDP context creation event/reply orderings and lease
revocation, with 13 pure Rust tests. Independent sandboxed Chromium
verified actual CDP URL/securityOrigin/loaderId/frame ID on trusted
loopback TLS. Actual native Wry/OS-store integration execution remains
pending CI for this patch.

Remaining production requirements: actual trusted Chrome user control,
nonblocking AppEvent-compatible owner/transport lifecycle, authoritative
native tracker in real engine, one serial Vault owner coordinated with
manual management, no user-profile changes while request pending, disable
or opt-in on unsupported WebKitGTK versions, and no UI switch/close race
during already-accepted native dispatch. Need a bounded world lifecycle
(reuse one verified per-document context or cap/reclaim stale worlds on
Windows); current fixture creates per-attempt worlds and bounds retained
context identity tracking to 64 per renderer. The owner expiry must be
driven by production event/timer dispatch rather than fixture pumping.
A callback-dispatched typed argument cannot be forcibly recalled on all
runtimes; isolated one-shot form/document/origin guard is still the final
boundary. No automatic filling or form submission, no actual user
credentials and no production enablement justified by this proof alone.
