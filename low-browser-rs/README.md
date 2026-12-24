# LOW-BROWSER

**English** · [Русский](README.ru.md)

A Rust browser with a terminal-style shell. Type `/help` to see the available commands, or `/settings` to configure the browser. The tab bar can be placed at the top, bottom, left or right. Compact mode is available on either side; on Windows the expanded bar overlays the page. The selected DITHER NOIR theme is saved locally.

The published stable release is v0.0.5. The [0.0.6 candidate](#006-candidate) section describes changes for the next version, not features of an already published binary.

<a name="архитектура"></a>
## Architecture

| Layer | Implementation |
| --- | --- |
| Window and events | winit 0.30 (Windows/macOS) / tao + GTK (Linux) |
| Page rendering | system engine through wry 0.58: WebView2 (Chromium) on Windows, WebKitGTK on Linux, WKWebView on macOS |
| Shell (tabs and address bar) | static HTML/CSS/JS inside a child WebView, communicating with Rust through IPC |
| Tabs | records containing URL and title; the WebView is released when a tab is unloaded |
| Blocking | built-in domain list (hosts format), cosmetic CSS, and a user-defined `blocklist.txt` |
| Storage | `state.json` in the data directory, with browsing history kept in memory |

System engines provide native rendering and multimedia without shipping a separate browser engine or Electron. Codec support depends on the installed system engine.

<a name="установка-и-запуск"></a>
## Installation and launch

The target platforms are Windows 10/11 and Linux (X11 or XWayland). Release CI builds Windows x64 and Linux x86_64. The macOS build runs separately and is not a mandatory part of the release. x86 and Linux ARM64 require separate verification.

<a name="сборка-из-исходников"></a>
### Building from source

Rust (stable, ≥ 1.92) is required. On Debian/Ubuntu-compatible systems:

```bash
sudo apt install build-essential libgtk-3-dev libwebkit2gtk-4.1-dev libdbus-1-dev
cd low-browser-rs
cargo build --release --locked
./target/release/low-browser
```

On Windows (PowerShell):

```powershell
cd low-browser-rs
cargo build --release --locked
.\target\release\low-browser.exe
```

On Windows, [Microsoft Evergreen WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/) is required.

<a name="портативный-режим-по-возможности"></a>
### Portable mode (where available)

- `low-browser --portable` stores data in `data/` next to the executable.
- Alternatively, place `portable.txt` next to the executable (it is included in the portable Windows ZIP).
- Alternatively, set the directory through the `LOW_BROWSER_DATA` environment variable, which takes precedence.

The Windows EXE runs with the GUI subsystem and does not open an extra CMD window. For CLI-only arguments in PowerShell, use a synchronous pipeline:

```powershell
& .\low-browser.exe --version | Out-String
& .\low-browser.exe --help | Out-String
& .\low-browser.exe --print-energy-preview | Out-String
```

To redirect output and check the exit code:

```powershell
$process = Start-Process -FilePath .\low-browser.exe -ArgumentList --version -Wait -PassThru -NoNewWindow -RedirectStandardOutput out.txt -RedirectStandardError err.txt
$process.ExitCode
```

A bare GUI application invocation from PowerShell may be asynchronous; the EXE itself does not create a new console. See [Rust](https://doc.rust-lang.org/reference/runtime.html#the-windows_subsystem-attribute) and [PowerShell](https://learn.microsoft.com/powershell/module/microsoft.powershell.management/start-process).

<a name="куда-кладутся-данные"></a>
### Data locations

| Platform | Default directory |
| --- | --- |
| Windows | `%APPDATA%\low-browser` |
| macOS | `~/Library/Application Support/low-browser` |
| Linux | `~/.local/share/low-browser` (or the XDG data directory) |
| Portable | `data/` next to the executable |
| Override | `LOW_BROWSER_DATA` |

In the 0.0.6 candidate, the default profile keeps its previous directory; named profiles use `profiles/p-<id>/`, and temporary profiles use unique directories under `temporary/`. A persistent profile stores its settings and bookmarks in `state.json`. Site data is kept separately by the WebView. LOW passwords are kept in the OS credential store, not in `state.json`.

<a name="что-уже-умеет"></a>
## Current features

- Tabs with independent back/forward history.
- Address bar: URLs, domains, search queries and `/commands`.
- Internal pages `low://home`, `low://about`, `low://help`, `low://keys`, `low://settings`, `low://bookmarks`, `low://history`.
- Settings and bookmarks in `state.json`; browsing history in memory only.
- Cosmetic hiding of common ad containers and blocking navigation to domains in the blocklist.
- HTML5 video and audio through the system engine; compatibility with individual sites and codecs is not guaranteed.
- Shortcuts: Alt+T/W/D/B, Alt+←/→, Alt+Home; `/` focuses the address bar and `?` opens help.
- Portable mode and a compact release build (LTO, `opt-level=s`, stripped symbols).

<a name="кандидат-006"></a>
## 0.0.6 candidate

- **Appearance:** editor for six colours with live preview, contrast checks, JSON import/export and reset. Local PNG, JPG, WebP, GIF and BMP to ASCII conversion with 16 brightness levels, detail, contrast and inversion controls, and TXT export. The image is not sent over the network.
- **Profiles:** create a named profile or open a temporary window in Settings. `--profile work` and `--temporary-profile` are also available. Names support 1–32 lowercase Latin letters, digits, hyphens and underscores; the first character must be a letter or digit. Profiles can be open simultaneously in separate windows with independent site data and settings. Temporary window data is cleaned up on closing; after a crash, cleanup is retried at the next launch. This is not a guarantee of trace-free use.
- **Passwords:** manually add, briefly reveal and delete passwords in the current persistent profile. Windows uses Credential Manager; Linux uses Secret Service (a running service is required). Temporary profiles cannot access the vault. If the OS store is unavailable, passwords are not written to a plaintext file. Up to 128 records per profile; no shared cloud account, separate master password or autofill.
- **Bookmark import:** in Settings, choose a local Chrome/Firefox HTML export (Netscape bookmark format, up to 2 MiB and 2,000 links at a time), review the preview, and confirm or cancel. Valid HTTP(S) addresses without embedded credentials are added; existing records are not replaced, and duplicates are skipped.
- **Password CSV import:** export a CSV manually, select it in the password vault (up to 256 KiB and 512 rows), and confirm the record-count preview. Secrets are not displayed in the preview and duplicates are not overwritten. The source CSV contains plaintext passwords: delete it yourself after a successful import. LOW does not read other browsers' live profiles.

- **CSS extension compatibility (limited):** select a local unpacked `manifest.json` (v2/v3) and its CSS files in Settings, review the exact HTTP(S) origins and confirm. One package per profile; up to 64 KiB of CSS in the supported literal subset. Only top-level documents on the listed origins are styled; unsupported selectors, values, network-loading CSS, JavaScript, extension permissions and APIs, background workers, panels and CRX/XPI packages are not supported. The files are not uploaded.
- **Flowseal release information:** Settings can request metadata for the official immutable stable release of [Flowseal/zapret-discord-youtube](https://github.com/Flowseal/zapret-discord-youtube) after explicit one-time consent. LOW can compare a user-selected ZIP (up to 4 MiB) locally with the SHA-256 from GitHub metadata. A match is not an independent signature, attestation or guarantee of safe execution. LOW does not download, install, start, update or elevate the external Windows component, choose strategies or servers, or alter OS networking.

The CSS and Flowseal paths passed native synthetic-fixture tests on Windows and Linux. A live Flowseal metadata lookup through the configured cloud SOCKS5h proxy timed out; live access on the user’s network has not been verified.

Local exports are imported only after confirmation; Google/Mozilla OAuth/cloud sync, history or cookie import, arbitrary extension JavaScript and universal Chrome/Firefox API compatibility are not supported.

<a name="блокировка--честно"></a>
## Blocking, without exaggeration

Three separate mechanisms:

1. Domains from the built-in list (`assets/blocklist.txt`) and the user's file are blocked during navigation.
2. Cosmetic CSS (`assets/cosmetic.css`) hides common ad containers, but does not block network requests by itself.
3. Blocklist diagnostics are available in `low://settings`. In the 0.0.6 candidate, the technical rule count has been removed from the home page; the blocklist remains enabled.

Blocking subresource requests (images, scripts, etc.) depends on engine capabilities and is not guaranteed. To extend the list, create or edit `blocklist.txt` in the current profile directory in hosts format (`0.0.0.0 ads.example.com`) and restart that window: the list is read at startup.

<a name="данные-и-сеть"></a>
## Data and network

Settings, targets and bookmarks are stored locally. Resource measurements stay inside the browser process. Sites make their normal network requests. The Windows x64 update check contacts GitHub Releases from the default profile only in 0.0.6; named and temporary windows do not query releases. Installing an update requires clicking a button and write access to the program directory.

<a name="известные-ограничения-честно"></a>
## Known limitations

- **Linux/Wayland:** X11 or XWayland is recommended.
- **Keyboard:** Alt+… shortcuts are intended for LOW commands. Ctrl/Cmd shortcuts are handled by the system or site.
- **Windows:** after showing a hidden tab, WebView2 can sometimes need an additional frame update; behaviour on every site is not guaranteed.
- **macOS:** a separate experimental build; not part of mandatory Windows/Linux release validation.
- **Code signing:** releases are unsigned. Windows SmartScreen may show a warning. Use the official release, compare the published checksums, or build from source.

<a name="сборка-для-слабых-машин-и-ci"></a>
## Low-resource builds and CI

When a `v*` tag is published, GitHub Actions runs tests and builds Windows x64 and Linux x86_64. PR checks do not publish a release. macOS tests and builds can be started separately through Run workflow. CI artifacts are available for 14 days.

<a name="структура"></a>
## Structure

```text
low-browser-rs/
  Cargo.toml              dependencies
  src/main.rs             entry point, arguments, session ID
  src/engine.rs           tabs, shell, navigation, commands
  src/backend_winit.rs    Windows/macOS: winit window and child WebViews
  src/backend_linux.rs    Linux: tao + GTK
  src/resolve.rs          addresses, search, commands
  src/privacy.rs          blocklist
  src/store.rs            settings and bookmarks, history in memory
  src/profiles.rs         local and temporary profiles (0.0.6)
  src/vault.rs            local vault interface (0.0.6)
  src/pages.rs            internal low:// pages
  src/model.rs            AppEvent
  assets/chrome.html      shell
  assets/internal.css     internal page styles
  assets/blocklist.txt    domain list
  assets/cosmetic.css     cosmetic filtering
```

<a name="вопросы-честности"></a>
## Transparency

WebView2 Runtime is required on Windows. X11 or XWayland is recommended on Linux. Builds are unsigned.

## LOW Adaptive Energy Power

In the normal window, click ⚡ next to the bookmark star. The Protect button (Защитить) keeps a tab in memory until protection is removed or the tab closes. Protection applies to the current session. For a background page, click Unload… (Выгрузить…) and confirm. A tab with the ☾ symbol reloads when selected. The Restore control (Восстановить) in the panel can also bring it back.

The tab's position and address are retained. Returning to it performs a new load in the same context. Filled-in data, scroll position and navigation history may be lost. Activity detection cannot see every call, editor or nested frame. If unsure, leave the tab protected.

On Windows, set **CPU 1–100%** and **RAM 256–65536 MiB** and click Apply (Применить). At first launch the defaults are Normal, 25% and 1024 MiB. The targets apply to the current instance's process tree. Readings are taken once per second; CPU percentage is relative to all logical processors. Private Bytes measures private allocated memory. Shared processes outside the tree may not be counted. A dash means no comparable reading is available.

- **Normal:** manual unloading only. The monitor is off when the panel is closed.
- **Adaptive:** after two consecutive readings exceed the same target, selects one eligible page that has been in the background for at least 8 seconds. Under CPU-only pressure, suspension is available. Automatic full unloading is possible only after two consecutive RAM-target exceedances and user permission.
- **Full Potato:** attempts to suspend checked tabs after 3 seconds in the background, even below target usage. Notifications and background synchronisation may be delayed. Unloading is possible if the RAM target is exceeded. Under CPU-only pressure, unloading is allowed for an already suspended page after three consecutive readings above the threshold following suspension. User permission is required in both cases.

After unloading due to CPU pressure, Full Potato compares the mean load over the next three available readings with the last reading before unloading. If the reduction is no more than 0.5 percentage points, further CPU-driven unloads are blocked until usage returns within target or the monitor restarts. This limits needless reloads when the active page is consuming CPU. Missing or partial data reset the CPU-over-target sequence.

Suspension retains the WebView; selecting it restores the page. Automatic full unloading is disabled by default. If enabled, the automation may release an eligible page's WebView on exceeding the target. After additional in-tab navigations, automation is limited to suspension. New automatic actions are paused while the panel is open. If all tabs are protected, resource usage may remain above target. Returning to Normal removes suspension; previously unloaded pages reload when selected.

CPU and RAM targets are soft, not hard OS limits.

The Linux candidate implements live CPU and resident-memory (RSS) readings for the browser process tree. CPU is measurement only. Under sustained RSS pressure, Adaptive and Full Potato may discard an eligible inactive page only after explicit automatic-discard permission and per-document opt-in. Navigation resets document permission. Active, protected, unknown or potentially interactive pages are excluded conservatively. No hard CPU/RAM caps, native background suspension, universal JavaScript disabling or guaranteed memory reduction are provided on Linux. Native Linux tests confirmed process-tree measurements and controlled discard of an eligible background page. The Linux path does not provide Windows mode parity.

For an isolated Windows test, copy the EXE into a separate directory with `portable.txt` and without the `LOW_BROWSER_DATA` environment variable. The `--native-frame` option restores the native window frame. Drag the inner edge of the side bar to change its width; double-click to reset the width. For horizontal tabs, open `/settings`.

On Windows x64, the default profile checks the latest stable Ladan444/low-browser GitHub release on startup. Installation only starts when the button is clicked; the archive's SHA-256 is checked against GitHub metadata. This is not an independent digital signature. Close the other windows and back up your data before updating, and restart the browser manually after installation. Upgrading from 0.0.1 requires manual installation.
