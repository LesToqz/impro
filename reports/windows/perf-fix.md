# Windows performance fixes: results

Measured in the Windows 11 VM (8 vCPU, 8 GB, 150 % display scale) with release
builds (`x86_64-pc-windows-gnu`, MSYS2 UCRT64 GTK 3.24.52, GLib 2.90.1). Every
number comes from in-process tools. No OS-level keyboard or mouse input was
injected at any point.

## How it is measured

- `cargo run --release -p impro --example perf_qa -- <mode>` prints one JSON
  line (`crates/impro/examples/perf_qa.rs`). It builds a real `MainWindow` in
  the same process and drives it with synthesised `GdkEvent`s through
  `gtk_main_do_event`. A probe thread keeps one default-priority idle queued on
  the GTK main context and records how long it waits: that is the "stall", the
  delay a keystroke would see. CPU is process CPU (minus the probe's own
  thread) from `impro_core::perf`. "main" is the GTK thread alone.
- Before measuring, the harness waits until the process uses less than 15 % of
  one core over 400 ms (4.4 to 5.2 s here). Without that wait, GIO's start-up
  registry scan (`pool-0`, about 6 s of CPU) is counted in whatever runs first.
- `python3 scripts/ci/perf_gate.py --gtk-bin C:\msys64\ucrt64\bin --project
  <repo> --groups startup,idle` runs `impro.exe` with `IMPRO_QA_TIMING=1` for
  first paint (median of 5 after a warm-up), compares it with the
  `startup_floor` example (an empty GTK window), and samples per-thread CPU of a
  fresh process for 40 s (settle time, `pool-0` CPU, idle CPU over the last
  10 s).
- Windows timers tick every 15.6 ms, so "6 ms" typing really arrives at about
  50 to 90 characters per second, and CPU counters move in 15.6 ms steps.
- Text is committed by GTK's simple input method (`GTK_IM_MODULE` is set by the
  harness), because the Windows IME module ignores synthesised key events. The
  Win32 message pump and the text services (`MSCTF`) are not in the numbers.

## Results

"Rapid" tab switching is 3 rounds of Ctrl+Page Down over 10 tabs, 25 ms
apart, right after opening them. "Warm" switching is 2 more rounds once every
tab has been shown and highlighted. Typing "burst" is 300 characters at the
15.6 ms timer rate. "Paced" is 30 characters 150 ms apart, so the highlighter's
debounce fires after every key.

| Metric | Baseline |
| --- | ---: |
| **Startup** (`perf_gate`, project = this repo) | |
| First paint, median | 1334 ms |
| Empty-window floor | 618 ms |
| First paint minus floor | 716 ms |
| Process CPU to first paint (main thread) | 2773 ms (1234) |
| Background CPU settles after | 8.3 s |
| `pool-0` CPU | 5938 ms |
| Idle CPU after 40 s | 62.5 ms per 10 s |
| **Tab switch**, 10 tabs | |
| Rapid: CPU per switch (with settle) | 71.9 ms (190.6 ms) |
| Rapid: stall p95 / max | 106.7 / 124.7 ms |
| Warm: CPU per switch (with settle) | 140.6 ms (884.4 ms) |
| Warm: stall p95 / max | 246.8 / 267.4 ms |
| **Editor typing**, 11,017-line Rust file | |
| Burst: CPU per char | 13.3 ms |
| Burst: stall p95 / max | 21.4 / 50.8 ms |
| Paced: CPU per char (with settle) | 129.7 ms (134.9 ms) |
| Paced: stall p95 / max | 30.7 / 44.7 ms |
| 2,041-line file, burst / paced CPU per char | 11.4 / 135.9 ms |
| **Large file**, 1.45 MB, 48,417 lines | |
| Loaded | 13.2 s |
| First visible line highlighted | 23.6 s |
| Whole file highlighted | 27.5 s |
| One edit (`x` at line 10): CPU | 234 ms |
| Open a block comment at line 10: CPU, longest full-core stretch | 4.6 s, 3.9 s |
| Close it again: CPU, longest full-core stretch | 21.6 s, 4.3 s |
| Paced typing, CPU per char | 59.4 ms |
| **Terminal**, PowerShell 5.1 in the bottom dock | |
| Typing, CPU per char (main) | 3.71 ms (3.52 ms) |
| Typing: stall p95 / max | 3.1 / 5.0 ms |
| Typing: key to echoed output p50 / p95 / max | 6.9 / 50.8 / 82.2 ms |
| Flood, 6,000 lines × 110 columns (672 KB): time | 5.67 s (0.11 MB/s) |
| Flood: CPU (main) | 4.41 s (3.89 s) |
| Flood: stall p95 / max | 12.8 / 39.1 ms |
| Longest single output callback | 35 to 56 ms |
| **Idle**, 10 s | |
| Editor focused | 3.0 to 8.9 % of a core |
| Terminal focused | 2.2 to 4.5 % of a core |
| Resident memory | 103 MB |

## Notes

- GIO's `DllMain` starts the registry scan in every process that loads
  `libgio-2.0-0.dll`, before any of Impro's code runs.
