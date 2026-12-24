# Synthetic native autofill marker gate (test only)

This integration test is intentionally standalone and not part of browser
startup, IPC or any production credential flow. It uses fixed synthetic
marker strings only, in local HTTPS synthetic pages.

CI test: `python tools/native_autofill_fixture.py` from `low-browser-rs`.
It refuses to modify trust unless GITHUB_ACTIONS=true and
RUNNER_ENVIRONMENT=github-hosted. It generates short-lived random CA and leaf
certificates, temporarily installs only that CA in the disposable hosted
runner's trust store, launches loopback servers, runs the test, and removes
the exact CA in finally. Untrusted CA must be rejected by the native engine.
No TLS errors are bypassed. No native credential backend is accessed.

Windows: WebView2's native callback interfaces correlate matching top-level
NavigationId with successful NavigationCompleted, then use fixed CDP
commands, event-correlated system-unique isolated context ID, and no
remote-debugging port. Missing CDP uniqueContextId support is a failure.
Linux: with the project's existing WebKitGTK v2_38 feature,
run_javascript_in_world is the available named-world API; evaluate_javascript
is gated behind v2_40. TLS policy Fail and tls_info without error flags are
required. Neither branch transports a real password.

The test checks positive native isolated marker delivery, negative certificate,
cross-port, stale document, wrong nonce/replay, same-document URL change,
DOM replacement, ambiguous/hidden/new-password/cross-origin form and
same-origin child-only form. The fixture server fails the check if any POST
occurs. Ordinary main-world monkeypatches must not alter isolated functions
or built-in setter operations.

Cloud verification before submission: exact Cargo.lock native crate
sources inspected; rustfmt, Python syntax, local CA/leaf fixture and explicit
wrong-CA rejection in process-local TLS context passed. The native test
has **not been compiled or run** here: GTK/WebKit dev packages/Xvfb and
Windows WebView2 are unavailable in this cloud environment. Native GitHub
Actions compilation and execution on both engines are required before
any production autofill design is considered. This is not a feature claim.
