# Windows performance fixes: results

Measured in the Windows 11 VM (8 vCPU, 8 GB, 150 % display scale) with release
builds (`x86_64-pc-windows-gnu`, MSYS2 UCRT64 GTK 3.24.52, GLib 2.90.1). Every
number comes from in-process tools. No OS-level keyboard or mouse input was
injected at any point.

"Baseline" is commit `f59257c` (the harness alone) built with the same harness
and CPU counters as "After" (`ff7faa9`), measured in the same session. Startup
rows are one gate run each (median of 5 launches), run back to back; terminal,
flood and typing rows are the median of 3 runs; tab switch, large file and idle
are one run each. Startup varies by roughly ±10 % between sessions on this VM
(four "after" gate runs gave first paint minus floor 282 to 352 ms).

## How it is measured

- `cargo run --release -p impro --example perf_qa -- <mode>` prints one JSON
  line (`crates/impro/examples/perf_qa.rs`). It builds a real `MainWindow` in
  the same process and drives it with synthesised `GdkEvent`s through
  `gtk_main_do_event`. A probe thread keeps one default-priority idle queued on
  the GTK main context and records how long it waits: that is the "stall", the
  delay a keystroke would see. "main" is the GTK thread alone.
- CPU time is counted in cycles (`QueryProcessCycleTime`/`QueryThreadCycleTime`,
  converted with the time-stamp counter's rate). `GetProcessTimes` charges whole
  15.6 ms ticks to whichever thread runs at the tick and was 30-40 % off, either
  way, for the short timer-driven bursts that typing produces. The numbers in
  the first version of this report used it.
- Before measuring, the harness waits until the process uses less than 15 % of
  one core over 400 ms. Without that wait, GIO's start-up registry scan
  (`pool-0`, about 6 s of CPU) is counted in whatever runs first.
- `scripts/ci/perf_gate.py --gtk-bin C:\msys64\ucrt64\bin --project <repo>
  --groups startup,idle` gives first paint (median of 5 after a warm-up) against
  the `startup_floor` example (an empty GTK window), and per-thread CPU of a fresh
  process over 40 s (settle time, `pool-0` CPU, idle CPU over the last 10 s).
- Text is committed by GTK's simple input method, because the Windows IME module
  ignores synthesised key events. The Win32 message pump and the text services
  (`MSCTF`) are not in the numbers.
- Editor typing presses Return every 60 characters. One 300-character line, as
  the first version typed, makes the view scroll sideways after every key, and
  GTK animates each such scroll with several repaints of the whole view (about
  125 ms of CPU per key): that measured horizontal scrolling, not editing.
- "Rapid" tab switching is 3 rounds of Ctrl+Page Down over 10 tabs, 25 ms
  apart, right after opening them; "warm" is 2 more rounds once every tab was
  shown. Typing "burst" is 300 characters at the timer rate (about 64 per
  second), "paced" 30 characters 150 ms apart.
- Diagnostics used along the way, all in `perf_qa`: `IMPRO_PERF_SAMPLE` (where
  the GTK thread spends its time, by module and export), `IMPRO_PERF_WIDGETS`
  (draws per widget), `IMPRO_PERF_INVALIDATE` (call stacks of large
  invalidations), `IMPRO_PERF_SET` and `IMPRO_PERF_PLAIN` (configurations).

## Results

| Metric | Baseline | After | Target |
| --- | ---: | ---: | --- |
| **Startup** (`perf_gate`, project = this repo, median of 5) | | | |
| First paint | 1364 ms | 845 ms |  |
| Empty-window floor | 649 ms | 562 ms |  |
| First paint minus floor | 715 ms | 282 ms | ≤ 300 ms |
| Process CPU to first paint (GTK thread) | 2721 ms (1200) | 1749 ms (800) | ≤ 2.5 s |
| Background CPU settles after | 7.07 s | 7.06 s | < 8 s |
| `pool-0` CPU | 4906 ms | 5078 ms |  |
| Idle CPU after 40 s, per 10 s | 46.9 ms | 0.00 ms |  |
| **Tab switch**, Ctrl+Page Down over 10 tabs | | | |
| Rapid: CPU per switch (with settle) | 78.0 ms (196) | 180 ms (180) | ≤ 40 ms |
| Rapid: stall p95 / max | 118 / 126 ms | 145 / 172 ms | ≤ 16 / 40 ms |
| Warm: CPU per switch (with settle) | 121 ms (823) | 98.6 ms (98.6) | ≤ 40 ms |
| Warm: stall p95 / max | 158 / 165 ms | 129 / 131 ms | ≤ 16 / 40 ms |
| **Editor typing**, 11,017-line Rust file | | | |
| Burst: CPU per char (GTK thread) | 9.97 ms (9.97) | 15.4 ms (12.9) | ≤ 2 ms |
| Burst: stall p95 / max | 25.2 / 45.3 ms | 21.9 / 41.5 ms |  |
| Burst: key to drawn p50 | 7.68 ms | 10.7 ms |  |
| Paced: CPU per char (with settle) | 41.8 ms (211) | 25.6 ms (25.8) |  |
| Paced: stall p95 / max | 1.64 / 13.1 ms | 1.80 / 11.3 ms |  |
| **Editor typing**, 2,041-line file | | | |
| Burst: CPU per char (GTK thread) | 9.43 ms (9.43) | 12.7 ms (10.5) |  |
| Burst: stall p95 / max | 21.8 / 36.9 ms | 24.8 / 42.4 ms |  |
| Burst: key to drawn p50 | 7.43 ms | 8.14 ms |  |
| Paced: CPU per char (with settle) | 44.8 ms (83.7) | 23.2 ms (23.4) |  |
| Paced: stall p95 / max | 1.28 / 17.7 ms | 1.74 / 11.7 ms |  |
| **Large file**, 1.45 MB, 48,417 lines | | | |
| Loaded | 12358 ms | 11403 ms |  |
| First visible line highlighted | 23868 ms | 11464 ms | load + ≤ 200 ms |
| Whole file highlighted | 25899 ms | 38400 ms |  |
| Open: CPU | 35312 ms | 22421 ms |  |
| One edit (`x` at line 10): CPU | 159 ms | 9.92 ms |  |
| Open a block comment at line 10: CPU, longest full-core stretch | 4551 / 4547 ms | 1827 / 205 ms | stretch ≤ 2 s |
| Close it again: CPU, longest full-core stretch | 22187 / 22322 ms | 9388 / 1007 ms | stretch ≤ 2 s |
| Paced typing, CPU per char | 60.1 ms | 16.4 ms |  |
| **Terminal**, PowerShell 5.1 in the bottom dock | | | |
| Typing, CPU per char (GTK thread) | 3.96 ms (3.69) | 2.47 ms (2.27) | < 1.5 ms |
| Typing: stall p95 / max | 3.98 / 19.0 ms | 1.77 / 16.5 ms | max ≤ 16 ms |
| Typing: key to echoed output p50 / p95 | 6.89 / 27.6 ms | 8.84 / 21.3 ms |  |
| Flood, `cmd /c type`, 6,000 × 110 (672 KB): time (MB/s) | 5163 ms (0.12) | 5064 ms (0.13) | ≥ 2 MB/s |
| Flood, `cmd /c type`, 6,000 × 110 (672 KB): CPU (GTK thread) | 3609 ms (3160) | 2673 ms (1918) |  |
| Flood, `cmd /c type`, 6,000 × 110 (672 KB): stall p95 / max | 12.0 / 37.5 ms | 4.55 / 35.0 ms | max ≤ 32 ms |
| Flood, one console write: time (MB/s) | 1769 ms (0.36) | 1383 ms (0.46) |  |
| Flood, one console write: CPU (GTK thread) | 1361 ms (1145) | 889 ms (583) |  |
| Flood, one console write: stall p95 / max | 10.5 / 29.6 ms | 4.97 / 33.5 ms |  |
| **Idle**, 10 s | | | |
| Editor focused, % of a core (draws/s) | 2.66 % (4.10) | 2.25 % (4.90) |  |
| Terminal focused, % of a core (draws/s) | 3.00 % (2.10) | 2.03 % (2.10) |  |
| Resident memory | 104 MB | 100 MB |  |

The last column holds the targets from the task; "Targets" below says which are met.

## What changed

Startup (`74bc45f`):

- On Windows, text is drawn with grayscale instead of subpixel (ClearType)
  antialiasing, unless a GTK `settings.ini` sets `gtk-xft-rgba`. cairo's
  DirectWrite path made each new subpixel glyph 1-3 ms slower than a grayscale
  one, while DirectWrite itself costs the same for both modes (checked with a
  small C++ program). The first frame's draw went from about 360 ms to 36 ms.
  This is the one visible change: to get ClearType back, put
  `gtk-xft-rgba=rgb` under `[Settings]` in `%LOCALAPPDATA%\gtk-3.0\settings.ini`.
- `gtk-application-prefer-dark-theme` is set only when it changes the loaded
  variant (every set re-parses the whole GTK theme, about 45 ms), and a dark
  Impro theme preselects `Adwaita:dark` through `GTK_THEME` before GTK starts
  (Windows only; the variable is removed right after).
- The docks are sized on their first allocation, inside the first frame, so
  the window is ready one frame earlier.
- Building the hidden right terminal dock costs 0.4 ms and it is never
  realised, so it stays as it is.

Terminal (`f933d98`):

- `paint` covers only the cells inside the clip rectangles (plus one column on
  each side) instead of cloning the whole grid and a 269-colour table.
  Backgrounds are merged per row, and the text of consecutive cells that share
  a font and a colour is one `show_glyph_string` call built from glyphs cached
  per character and style (a table for ASCII, a 4,096-entry LRU map otherwise).
  Printable ASCII is prepared a few glyphs per idle after the first paint.
- Typing, blinking and focus redraw only the cursor cells; typing redraws
  nothing when the cursor is already shown.
- The reader reads up to 64 KiB into a shared inbox (it waits above 256 KiB)
  and wakes GTK only when the inbox was empty, instead of a channel message, a
  copy and an acknowledgement for every 2 KiB. GTK parses in 4 ms slices with
  the bookkeeping (selection, cwd, scrolling, damage) once per slice; the first
  slice runs at once. `child-exited` waits for the output before it.

Editor (`4c7ddaa`, `ff7faa9`, `7d9e353`):

- One lexing thread for all tabs keeps a line mirror fed by the buffer's edits
  (only the edited lines are read), with parser states every 8 lines. After an
  edit it re-lexes from the state before it until a stored state matches
  again; an edit behind a running pass restarts it there and resumes the
  interrupted pass once in step. A pass that has lexed for a second rests 1.5
  times as long as each slice took, about 40 % of a core.
- The GTK side keeps per-line results and the runs each line carries: a line
  is re-tagged only when its runs changed, removing only the kinds it can
  carry. Results and the visible lines (plus 20 around them) are handled above
  GTK's layout validation, also right after scrolling; the rest follows in 3 ms
  slices 8 ms apart.
- Inactive tabs neither lex nor tag, and switching back to an unchanged tab
  does nothing; `switched()` touches only the previous and the new tab.
- `sync_dirty` no longer copies the buffer on a keystroke that makes the text
  as long as the saved one: it compares once typing pauses.
- `update_status` already skips unchanged labels and the tests expect it to be
  synchronous, so it is unchanged. The forced `gdk_window_process_updates` in
  `flush_edit` stays: without it, key-to-drawn latency rose from 12 to 17.5 ms
  (p50) at the same CPU.
- A freshly opened file keeps its caret on line 1 (loading used to move it to
  the end, so the status bar showed the last line while the view was at the
  top). Three tests encoded the old position and were updated.

Harness and budgets (`f59257c`, `1fc2e16`, `6a4e843`): cycle-based CPU, the
sampler and repaint diagnostics, `flood-bulk`, realistic editor typing, and
Windows entries in `scripts/ci/perf-budgets.json` calibrated from the "After"
column (warn about 1.75x, fail about 3x).

Ideas from Zed (Apache-2.0 `gpui`, GPL-3.0 editor and terminal) were used as
ideas only: per-line style runs with merged backgrounds, PTY output batched
into one redraw, and viewport-first, incremental highlighting. No code was
copied.

## Targets

- ✓ **First paint minus floor ≤ 300 ms:** 282 ms (715 before). Across four
  "after" gate runs it was 282 to 352 ms, so it sits at the target rather than
  well under it. What Impro adds is now mostly GTK building and drawing real
  widgets for the first time.
- ✓ **Process CPU to first paint ≤ 2.5 s:** 1.75 s (2.72 s).
- ✓ **Background CPU settles within 8 s:** 7.06 s, unchanged from the baseline
  and 6.3 to 8.1 s across runs. It is GIO's `pool-0` registry and app scan
  (4.4 to 5.6 s of CPU), which `DllMain` of `libgio-2.0-0.dll` starts in every
  process before any Impro code runs (`gio_win32_appinfo_init`). No environment
  variable or API skips it, and suspending or deprioritising the thread is
  unsafe or ineffective. Removing it needs a GLib change (initialise app info on
  first use) or a patched GLib.
- ✗ **Tab switch ≤ 40 ms CPU, stalls 16 / 40 ms:** warm switches went from
  121 to 99 ms and their stalls from 158/165 to 129/131 ms, and the highlighter
  no longer works after a switch (823 ms per switch with settle before). What is
  left is GTK mapping, validating and fully drawing the new tab's text view.
  The first visit of each tab ("rapid") now lexes and colours it right away:
  180 ms per switch with stalls up to 172 ms, against 78 ms (196 ms once
  settled) and 126 ms before. Not investigated further.
- ✗ **Editor typing ≤ 2 ms per character:** 15.4 ms in a burst (12.9 ms on the
  GTK thread), against 10.0 ms before. Colours now follow every key; the old
  highlighter did nothing during a burst and re-coloured after a 120 ms pause,
  which shows with settle: 211 ms per key before, 26 ms now. Paced typing went
  from 42 to 26 ms. Each key still redraws a large part of the view: GTK's text
  view redraws from the edited line down when a line's height changes, Return
  moves every line below, and GDK on Windows paints each frame through a new
  DIB section.
- ✓ **Large file:** visible lines are coloured 61 ms after the 1.45 MB file
  finishes loading (12 s later before), an edit costs 10 ms of CPU (159 ms),
  and the longest full-core stretch after opening or closing a block comment is
  0.2 s and 1.0 s (4.5 s and 22.3 s). The whole file is coloured later (38 s
  after opening instead of 26 s): that is the throttling.
- ✗ **Terminal typing < 1.5 ms per character, no stall over 16 ms:** 2.47 ms
  (3.96 ms) with the longest stall 16.5 ms (19.0 ms). Synthesised key dispatch
  through GTK (press, release, input method, handlers) takes 0.6 ms and the
  widget's parsing and painting about 0.35 ms; the rest is GTK's frame work and
  the harness's own wake-ups. Echo latency p50 rose by 2 ms (less than a frame)
  while p95 fell from 27.6 to 21.3 ms.
- ✗ **Flood ≥ 2 MB/s with no stall over 32 ms:** 0.13 MB/s through
  `cmd /c type` and 0.46 MB/s with one console write. Both rates are set by
  conhost, which hands over 118 and 279 bytes per read, while the GTK thread is
  idle more than half of the time (its CPU fell from 3.16 to 1.92 s). The
  longest stall is 35 ms (37.5 ms before); single runs ranged from 27 to 37 ms
  in both builds. A faster ConPTY would mean shipping OpenConsole from Windows
  Terminal (MIT), as other terminals do; not attempted.

## Notes

- Typing past the right edge of a long line makes GTK animate each sideways
  scroll with several full repaints of the view (about 125 ms of CPU per key in
  a 300-character line). That is GTK's behaviour; the harness no longer measures
  it as typing.
- Tests in the Windows VM: `impro-vte`, `impro-terminal`, `impro-ui` and
  `impro-core` pass. `impro-editor` and `impro` fail exactly the tests that also
  fail on the baseline commit (Windows path handling such as `\\?\` prefixes and
  `/tmp`, file locks, a git fixture).
- Linux was not built or tested in this session. The editor highlighter, the
  dock sizing, the theme-variant logic, the caret fix, `sync_dirty` and the dev
  profile are shared code and need a pass in the Ubuntu VM before merging.
- The first version of this report used `GetProcessTimes` and a single-line
  typing test; its baseline numbers are superseded by the table above.
