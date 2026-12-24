<a name="методика-замеров"></a>
# Measurement methodology

**English** · [Русский](README.ru.md)

**10.1.** Compare the baseline and new release builds on identical local pages with text, a form, video and active JavaScript. Repeat the scenarios with 1, 5 and 20 tabs for each mode. Measure cold starts separately from subsequent starts. Record OS, engine and driver versions, as well as RAM capacity.

**10.2.** On the primary test PC, check Windows 11, Ryzen 5 5500, 16 GB RAM, RTX 5060, 1440p at 180 Hz. Run separate tests on Windows 10 x86 and physical Linux ARM64 hardware. The monitor refresh rate does not impose a required website frame rate.

**10.3.** Measure time until input is ready, switch latency until the correct frame appears, process-tree memory, and CPU/GPU usage when idle and while playing video. Record private bytes on Windows and PSS on Linux. Compare alternatives within the same OS. For switching, record the median and p95 from 100 actions, separately for live and unloaded tabs.

**Proposed acceptance criteria.** Across five runs, compare median startup time and memory after one minute of idle time. A regression of more than 10% in startup or live switching p95 requires investigation before release. On 20 eligible pages, demonstrate memory reduction beyond the variation between runs. Check that live WebViews do not accumulate after 100 open/close cycles. Loss of protected activity blocks release.

| OS and engine | Commit | Mode | Tabs | Startup, ms | p95, ms | RAM, MiB | CPU and GPU, % |
|---|---|---|---|---|---|---|---|

Record a separate row for each run. Do not mix deferred and live tabs.

<a name="повторное-измерение-после-оптимизации"></a>
## Remeasurement after optimisation

Run the following commands one at a time from `low-browser-rs` in PowerShell 7 on Windows x64. Use a new output path for each run. The harness first creates a hidden window and moves it to the centre of a secondary monitor. Among secondary displays, it prefers 1920 × 1080 at 60 Hz (ASUS VH222 on the test PC). If there is only one display, it uses that display. To reproduce the original 180 Hz series, specify `-Monitor primary` explicitly. These settings do not affect the normal browser window. The script blocks concurrent runs in this working directory. WebView2 processes may share the shell profile, which can affect process-tree memory accounting.

```powershell
# 45 runs, 60 seconds each, temporary site profiles.
./tools/measure.ps1 -Output target/stress.csv

# Default budgets, no automatic discard. Keep the fixture center unobscured.
./tools/measure.ps1 -ProfileName default -Display visible -Modes normal -Counts 5,20 -Seconds 10 -Output target/visible.csv
./tools/measure.ps1 -ProfileName default -Display minimized -Repeats 1 -Seconds 10 -Output target/minimized.csv

# CPU pressure with ample memory, first foreground only, then all pages.
./tools/measure.ps1 -ProfileName active -Modes adaptive,potato -Counts 5 -Seconds 16 -Repeats 1 -Output target/active.csv
./tools/measure.ps1 -ProfileName cpu -Modes adaptive,potato -Counts 5 -Seconds 16 -Repeats 1 -Output target/cpu.csv

# Startup cost and first navigation. Test harness only.
./tools/measure.ps1 -StartupProbe -Output target/startup.csv

# Include 100 additional discard and restore cycles per window.
./tools/measure.ps1 -Modes normal -Counts 5,20 -Display hidden -RestoreCycles -Seconds 3 -Repeats 1 -Output target/restore.csv
```

<a name="как-читать-csv"></a>
### Reading the CSV

- `build` contains the SHA-256 hash of the test executable. To compare saved builds, pass `-Executable` with the path to a previously built test executable. Without that argument, the script builds the current version itself.
- The `stress` profile uses 5% CPU, 384 MiB and permits automatic unloading. `default` uses 25%, 1024 MiB and forbids automatic unloading. `active` and `cpu` use 1%, 65536 MiB and permit it. Use `-Modes` to select the mode. In `active`, only the active page runs heavy JavaScript while the test video on the second, background page continues playing.
- `cpu` and `mib` refer to the process tree. In Normal with the default profile, the monitor is off. External PowerShell measures changes in processor time and Private Bytes for processes detected at the beginning of the run. `gpu3d` is a one-off sum of the 3D counters for those PIDs. A zero value does not guarantee that the GPU is idle. The other scenarios use the last ten readings from the built-in monitor and the latest Private Bytes value. A CPU reading may be unavailable when the set of processes changes.
- `return_ms` measures a single return to the first page until JavaScript is ready. `target` specifies the initial state. The visible test then alternates between the first and last live pages 100 times. `switch50_us` and `switch95_us` measure the synchronous engine call. `frame50_us` and `frame95_us` include waiting for a colour marker to appear in the centre of the window. Each check reads one pixel via GDI. `read50_us` and `read95_us` report the cost of the read; it is not subtracted. `restore_js50_us` and `restore_js95_us` measure a separate series of 100 returns after unloading until the document is ready according to JavaScript. This test can use a hidden window.
- `full_bytes` and `selection_bytes` measure the UTF-8 byte size of JSON after decoding in the shell. The JavaScript call wrapper is excluded. For `resize50_us` and `resize95_us`, the engine changes the area width between 1099 and 1100 logical pixels 100 times. `raf95_ms` reports the p95 interval between requestAnimationFrame callbacks in the shell. `raf_over_8ms` counts intervals longer than 8.34 ms (one and a half refresh periods at 180 Hz). In newer CSVs, `raf_late` takes the selected monitor's refresh rate into account and counts intervals longer than one and a half periods (25 ms at 60 Hz). This is an indirect latency measure, not data about every frame displayed by the monitor.
- `-StartupProbe` alternates a normal launch with a shell-only launch, without home-page content. Time is measured from Engine startup until the shell is ready and, for a normal launch, until the home page has loaded. One second later, 30 process-tree readings are collected; first navigation to a local page is then measured. All launches use new temporary site profiles. The system cache is not cleared between runs.
