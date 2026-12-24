# low-browser

**English** · [Русский](README.ru.md)

A Rust browser with a terminal-style interface, the monochrome LOW DITHER NOIR theme, and address-bar commands.

[Download the latest release](https://github.com/Ladan444/low-browser/releases/latest) · [v0.0.6](https://github.com/Ladan444/low-browser/releases/tag/v0.0.6) · [Build guide](low-browser-rs/README.md)

On Windows x64, extract the ZIP and run `low-browser.exe` next to `portable.txt`. WebView2 Runtime is required.

Open **Settings → Tab bar** (Настройки → Панель вкладок) or type `/settings`. The tab bar can be placed at the top, bottom, left or right. The compact side bar expands on hover.

Settings let you switch between the dark and light LOW DITHER NOIR themes; the selection is saved locally. [Changes in v0.0.5](releases/v0.0.5.md).

## ⚡ LOW Adaptive Energy Power

The ⚡ button next to the bookmark star opens tab controls. CPU and memory targets and the Normal, Adaptive and Full Potato modes are available on Windows. Automatic full tab unloading requires separate permission. [Guide](low-browser-rs/README.md#low-adaptive-energy-power) · [Changes in v0.0.4](releases/v0.0.4.md)

<a name="006-candidate"></a>
## Version 0.0.6

Version 0.0.6 adds theme editing, local image-to-ASCII conversion, separate local profile windows, manual OS-backed password storage, HTML bookmark import, and local password CSV import. A limited local CSS-only extension importer and Flowseal release-metadata/ZIP verification passed native fixture tests on Windows and Linux; Linux process-tree telemetry and controlled background-page discard also passed native tests. [Release notes](releases/v0.0.6.md) · [Guide](low-browser-rs/README.md).

Import uses local HTML bookmark and password CSV exports, not Google/Mozilla OAuth or history import. Extension compatibility is limited to a validated CSS-only subset, without extension JavaScript. Flowseal metadata lookup and manual local ZIP verification do not install or run Zapret. Linux process-tree CPU/RSS monitoring and opt-in eligible background-page discard under memory pressure passed native checks; CPU and RAM targets are not hard OS limits.

<a name="план-разработки"></a>
## Development roadmap

[Seven areas, dependencies and acceptance criteria](00-foundation/ROADMAP.md) · [Themed release roadmap (RU / EN)](00-foundation/RELEASE_ROADMAP.md#english) · Priorities: Adaptive Energy Power, profile isolation, and data protection.

[Vision](00-foundation/VISION.md) · [Specification](00-foundation/SPEC.md) · [Architecture](00-foundation/ARCHITECTURE.md) · [Rules](00-foundation/AGENTS.md)

Stages 00–05 establish the shared foundation. After stage 05, data, navigation and interface work can proceed independently. Automatic unloading must wait until download and background-activity signals are available. Final acceptance covers all areas.

| Stage | Tasks | Acceptance | Status |
|---|---|---|---|
| 00. Reproducible baseline | [Plan](01-stages/00-foundation/PROMPT.md) | [Checks](01-stages/00-foundation/CHECKLIST.md) | [In progress](01-stages/00-foundation/STATUS.md) |
| 01. Four builds and reliable CI | [Plan](01-stages/01-platforms-ci/PROMPT.md) | [Checks](01-stages/01-platforms-ci/CHECKLIST.md) | [Planned](01-stages/01-platforms-ci/STATUS.md) |
| 02. Engine capability validation | [Plan](01-stages/02-engine-validation/PROMPT.md) | [Checks](01-stages/02-engine-validation/CHECKLIST.md) | [In progress](01-stages/02-engine-validation/STATUS.md) |
| 03. Commands, navigation and focus | [Plan](01-stages/03-core-stabilization/PROMPT.md) | [Checks](01-stages/03-core-stabilization/CHECKLIST.md) | [Planned](01-stages/03-core-stabilization/STATUS.md) |
| 04. Windows and tab lifecycle | [Plan](01-stages/04-window-tab-engine/PROMPT.md) | [Checks](01-stages/04-window-tab-engine/CHECKLIST.md) | [In progress](01-stages/04-window-tab-engine/STATUS.md) |
| 05. Profiles, privacy and settings persistence | [Plan](01-stages/05-privacy-storage/PROMPT.md) | [Checks](01-stages/05-privacy-storage/CHECKLIST.md) | [Planned](01-stages/05-privacy-storage/STATUS.md) |
| 06. First run and session recovery | [Plan](01-stages/06-onboarding-sessions/PROMPT.md) | [Checks](01-stages/06-onboarding-sessions/CHECKLIST.md) | [Planned](01-stages/06-onboarding-sessions/STATUS.md) |
| 07. Everyday features | [Plan](01-stages/07-browser-features/PROMPT.md) | [Checks](01-stages/07-browser-features/CHECKLIST.md) | [Planned](01-stages/07-browser-features/STATUS.md) |
| 08. Command line and themes | [Plan](01-stages/08-terminal-themes/PROMPT.md) | [Checks](01-stages/08-terminal-themes/CHECKLIST.md) | [In progress](01-stages/08-terminal-themes/STATUS.md) |
| 09. Memory management | [Plan](01-stages/09-memory-engine/PROMPT.md) | [Checks](01-stages/09-memory-engine/CHECKLIST.md) | [In progress](01-stages/09-memory-engine/STATUS.md) |
| 10. Performance and regressions | [Plan](01-stages/10-performance/PROMPT.md) | [Checks](01-stages/10-performance/CHECKLIST.md) | [In progress](01-stages/10-performance/STATUS.md) |
| 11. Release | [Plan](01-stages/11-release/PROMPT.md) | [Checks](01-stages/11-release/CHECKLIST.md) | [In progress](01-stages/11-release/STATUS.md) |

[Performance](02-topics/performance/README.md) · [Themes](02-topics/themes/README.md) · [Icons](02-topics/icons/README.md) · [Accessibility](02-topics/accessibility/README.md)
