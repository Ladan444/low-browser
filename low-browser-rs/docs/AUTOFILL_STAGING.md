# Autofill staging: exclusive Vault ownership and trusted selection

This is an isolated development slice from production baseline
576faa331e2702ebc2d8fa3a913419be7d72c7d0. The previously audited HTTPS selector
methods and tests are ported from independent research
ba9feb913d3fd0103a4c42c82fc3780a5179a7a3. No research test suite or native
transport is wholesale merged. No user-facing autofill button, production
selection IPC, or production credential release is enabled by this slice.

## Real production foundation

- Capture the locked active profile's ID, label and path atomically rather
  than using independent snapshots or the default fallback identity.
- One exclusive process-wide Vault access slot. Every existing manual Vault
  session now owns a lease through actual native OS backend lifetime.
  Acquisition is nonblocking/fail-closed. A second handle/worker cannot open
  another Vault snapshot while a manual or worker lease is held. Manual
  add/list/delete/reveal/generator/CSV logic remains otherwise unchanged.
- The private native backend open accepts only the captured lease, rechecks
  current locked profile and canonical path, rejects temporary/foreign
  profile, and uses the actual Credential Manager or Secret Service.
- Exact HTTPS selectors read matching canonical scheme/host/effective-port
  accounts only; suggestion rows contain zeroized usernames and opaque IDs,
  no password or generic serialization. Credential re-read validates
  profile/namespace/origin/record binding. These selectors are not exposed
  through production IPC.

## Staged test-only chooser/worker

The fixture-only selection authority is not registered in production
AppEvent or the Chrome command allowlist. It requires actual dedicated
Chrome-source messages, an explicit action, a request nonce, single-use
selection token and selected record ID, unexpired matching profile,
tab instance, document generation and exact synthetic HTTPS target.
Ordinary sources cannot begin, select, or consume an outstanding offer.
The separate fixture worker uses the same process-wide lease, opens the
actual profile-bound OS backend on its own thread, returns only matching
suggestions, and accepts only the one authorised selected account. The
private synthetic credential result is verified and dropped in Rust;
no credentials go to Chrome or a site's DOM. Worker holds its lease through
result acknowledgement/stop or bounded expiry; no OS-store mutation during
selection. No global profile switch, no main-thread worker pumping.

The unlinked test-only chooser renders origin/profile/account names with
textContent, requires actual isTrusted account and confirmation clicks, and
posts only opaque token/ID with explicit confirmation; cancel clears state.
Programmatic clicks and insecure origin must not trigger selection. It is
not shipped in the production Chrome asset.

Native vault UI acceptance extends existing actual Chrome/ordinary Wry
source and real disposable Credential Manager/Secret Service fixture with
manual-versus-worker exclusion both ways, same-host differing HTTPS port
account filter, wrong source/token/record/document/nonexplicit negative
paths, one-shot replay denial, actual synthetic OS record readback and exact
cleanup. The target's HTTPS URL is deliberately **synthetic fixture
metadata**, not an actual live native TLS/frame proof. Native raw protected
Chrome posts simulate the deliberate gesture; the separate real browser
renderer test proves isTrusted click enforcement. No page filling or submit
occurs. Native acceptance still needs independent Windows/Linux CI.

Optional local actual browser test:
python tools/vault_selection_chrome_test.py /path/to/sandboxed/chromium

Local verified: actual sandboxed Chromium trusted account selection/cancel,
synthetic DOM clicks denied, username markup inert, insecure origin excluded,
token/ID-only IPC shape; extracted lease/authority/worker compiled and tested
with actual pure profile/vault/IPC modules and a stub in-memory backend
(18 Rust tests). The latter is not native OS-store acceptance.

## Remaining production gate

1. Port the previously separately tested native context/OS-store async
   research into production engine ownership, not its synchronous test
   event-pump. Native Wry view handles must be owned without a self-borrow;
   register context owner and authoritative top-level document/TLS trackers
   before site navigation. Use private nonblocking wake/callback channel;
   AppEvent carries notification only, never credential payload or Clone.
2. Actual trusted Chrome request account selection only for currently
   loaded, verified exact HTTPS top-level document with valid TLS and
   active non-temporary profile/tab. Require real native revocable owner
   context and isolated exact document/form nonce probe before suggestions.
   No ordinary page credential IPC or generic eval secret.
3. Retain the exclusive lease through read and final native commit
   acknowledgement, cancel on tab/profile/nav/frame/context/process changes,
   and coordinate manual open with worker shutdown. Do not release a
   profile lock while worker owns it. Avoid accepting native post-dispatch
   tab-switch races; actual engine UI/shortcuts must coordinate commit
   lifetime. Sites own the DOM after explicit consent; no promise that a
   site cannot transmit values. No silent autofill, no auto-submit.
4. Production Chrome bootstrap/source hardening and participating site
   engine password-autosave controls require native verification. Real
   credential release remains unavailable until complete combined native
   tests verify consent, correct account, all denials, zero secret logs.
5. Windows: native CDP system-unique context and typed arguments require
   capability detection; unsupported runtime fails closed. Linux:
   currently production WebKitGTK v2.38 remains unchanged. Typed native
   call_async_javascript_function requires v2.40; options are explicit
   separate opt-in build/runtime minimum with verified packages, or keep
   Linux autofill disabled. Linking v2.40 into default would silently
   raise the minimum and is not allowed. No generic script interpolation,
   unsupported FFI fallback, or unsafe default feature.
