# Windows performance audit (release build, Windows 11 VM)

STATUS: PARTIAL. Startup, idle CPU, tab switching and editor typing were measured. Terminal typing latency, terminal output-flood throughput and Markdown live-edit typing were **not** measured (see "Not measured").

## Test machine and method

- Windows 11 VM, 8 vCPU (Ryzen 7 8845HS host), 8 GB RAM, VMware SVGA 3D (no real GPU), 1800x1185 client window, GTK 3 from MSYS2 UCRT64, `target/release/impro.exe` (fat LTO, 12.6 MB).
- Startup: `IMPRO_QA_TIMING=1` + `IMPRO_QA_SCREENSHOT=<png>` (the app's own first-paint timer), 1 warm-up + 6-10 runs, settings copied to a scratch `%APPDATA%`.
- Idle/CPU: process and per-thread CPU time over fixed windows; call stacks sampled with SuspendThread/GetThreadContext/StackWalk64 (exports only: `impro.exe` is stripped, so GTK/GLib/Win32 frames are named, impro frames are not).
- Interaction: real `SendInput` keystrokes, a `SendMessageTimeout(WM_NULL)` probe thread (main-loop response time) and screen-region hashing (key to first changed pixel). Floor for the VM + capture pipeline, measured with Notepad: key to first changed pixel p50 = 67 ms (p90 109 ms).
- Caveat: this is a VM without GPU acceleration. Absolute numbers are worse than on bare metal. The comparison point that matters is the empty-GTK-window floor measured on the same VM.

## Results

### Startup (first paint)

| | median | range |
| --- | ---: | ---: |
| impro, project folder open | 1,314-1,508 ms (one 10-run set: 1,988) | 1,249-2,300 ms |
| empty GTK window (`startup_floor`) on the same VM | 767-842 ms | |
| charter ceiling / Linux baseline in `perf-budgets.json` | 400 / 220 ms | |

Phase medians (ms from process start; run with median first paint 1,314):

| phase | at | delta |
| --- | ---: | ---: |
| `gtk-startup` (GTK/GLib/Pango init, before `activate`) | 352 | 352 |
| `window-shell` (MainWindow built: CSS ~93 in-window, explorer, editor, 2 terminal docks) | 560 | 208 |
| `shown` (`show_all`) | 861 | 301 |
| first `draw` | 1,299 | 438 |
| first paint | 1,314 | 15 |

- The empty-window floor already needs ~350-420 ms for GTK init and ~330 ms for the first `show_all`: about 60% of impro's first paint is GTK-on-Win32 in this VM, which impro cannot change. impro's own share is roughly 550-700 ms.
- Process CPU for one start-to-first-paint run: 3.5-5.0 s for impro, 1.8 s for the empty window.
- Env-var experiments (`GSETTINGS_BACKEND=memory`, `DBUS_SESSION_BUS_ADDRESS=disabled:`, `PANGOCAIRO_BACKEND=win32`, all three): 0-6% change, within noise. Not worth shipping.
- **Startup CPU tail:** a GLib thread named `pool-0` burns about 5 s of CPU in the first 20-30 s (stacks: `gio` registry reads, `shell32`/`combase` task pool, `CreateXmlReader`, `RoGetActivationFactory`: GIO's Windows app-info / package scan). The process only settles below 6% CPU 22-28 s after the window appears; 40 s after start idle CPU is 0.6% of one core (63 ms in 10 s; budget warn is 5 ticks = 50 ms). impro code does not call any app-info API directly; the trigger is inside GTK/GIO and is not yet identified.

### Tab switching (10 tabs open: 5 x ~2k-line .rs, 11k-line and 38k-line .rs, .md, .toml)

- Ctrl+PageDown to first changed pixel: p50 66-131 ms per destination (typically 80-100 ms); the harness floor is 67 ms.
- 30 switches at 25 ms spacing: 4.3-5.1 s of CPU (about 150 ms CPU per switch), main-loop response p50 1.6-1.9 ms, **p95 42-47 ms, p99 72 ms, max 95-106 ms**.
- Cause candidates (code): `EditorPanel::switched` (panel.rs:726) calls `set_active` on every tab; `set_active(true)` restarts the highlighter, which copies the whole buffer on the main thread and, for a tab that was never lexed or whose lex was cancelled, re-lexes the whole file (below). A tab left before its lex finishes loses all lexing work.

### Editor typing (panel.rs 1.9k lines and large.rs 11k lines; caret at line 1)

- Key to first changed pixel: p50 49-51 ms, p90 56-69 ms. That is at or below the VM floor (67 ms): perceived key latency is fine.
- Burst of 300 characters at 6 ms spacing (about 166 chars/s): **5.8-7.7 ms CPU per character, about one full core while typing**; main-loop response p50 0.9-1.4 ms, p95 4-12 ms, max 25-32 ms.
- UI-thread profile during the burst (370 samples): 89% busy; **84% of busy samples are inside `win32u`** (`NtUserPeekMessage` 25% as a leaf, `NtUserSetTimer` 9%, GetDC/GetKeyState/PostMessage/TranslateMessage...), 15-20% inclusive in Windows text services (`textinputframework`, `MSCTF`, `CtfImeAssociateFocus`). No impro function is visible (stripped). Switching `GTK_IM_MODULE=gtk-im-context-simple` did not change the per-character CPU (6-7 ms), so IME is not the lever by itself.
- 1.4 MB file (`big.rs`, just under `MAX_BYTES` 1,500,000): one run burned **16.2 s of CPU** after a 300-character edit near the top, the other 0.09 s (the file may not have been editable yet in that run, so treat as unreliable). 16 s / 1.4 MB is about 87 KB/s: syntect (`default-fancy`, pure-Rust regex) lexing is very slow on this VM, and the whole file is re-lexed from the edit to the end.

### Idle CPU and memory

- Right after start: 15% of one core (the `pool-0` tail above). After 40 s: 0.6% of one core, 80 MB working set, 36 MB private, 24 threads.
- Terminal cursor blink idle cost was not isolated (needs focus in the terminal).

## Code findings (not all measured)

Terminal, Windows widget: `crates/impro-vte/src/windows/widget.rs`, `conpty.rs`

1. `paint()` (widget.rs:1675-1695) clones every visible cell and builds a 269-entry colour-override `Vec` on **every** paint, before the clip rectangle is used, so a one-line damage redraw costs the same as a full redraw. Each non-blank cell then does a `HashMap<String, Layout>` lookup and its own `pangocairo::show_layout` (line 1787): per-glyph Pango/Cairo calls are the most expensive thing a terminal can do on Win32. The layout cache is cleared wholesale at 4,096 entries (line 1665).
2. `typed()` (line 1531) and the cursor blink timer (line 1625, every 600 ms while focused) call `queue_draw()` on the whole widget instead of invalidating the cursor cell.
3. Output pump (conpty.rs:429-493, widget.rs:402-447): 2 KB reads, one packet in flight with a per-packet `mpsc` channel and `to_vec` copy, 256-byte parser slices per `feed_data` with a 2 ms budget. Every `feed_data` call recomputes selection range, clones the cwd `String`, collects a damage `Vec`, reconfigures the scrollbar adjustment and queues per-line draws. Throughput is bounded by main-loop iterations (estimated 120-250 KB/s at 60 fps; not measured on Windows).

Editor: `crates/impro-editor/src/highlight.rs`, `tab.rs`, `panel.rs`

4. `Highlighter::begin()` (highlight.rs:1080-1122) copies the whole buffer text in 4,096-character slices on the main thread after every debounce (120 ms) and every activation. The worker then concatenates, runs `text.split('\n').any(|s| s.chars().count() > MAX_LINE)` (lines 1140-1141 and again at 180) and `text.chars().count()` over the whole text, and keeps another full copy in `LexCache`.
5. Highlight results are only delivered after the **entire** lex finishes (highlight.rs:1166-1190). Visible lines are only reordered first inside that final batch. For large files nothing is highlighted for seconds, and a restart (any keystroke, tab switch) throws away the in-progress lex. `dirty_end` is the end of the file, so every edit removes and re-applies all tags from the edit to EOF.
6. Per keystroke (tab.rs:180-197): `update_status` (iter line/offset + `set_text` of the status bar), `sync_dirty`, `flush_edit` which forces a synchronous `gdk_window_process_updates` through an idle at priority 130 (tab.rs:730-747). `sync_dirty` does a full-buffer string compare whenever the character count equals the saved count (tab.rs:479).
7. Observed in the first screenshot: a freshly opened file shows the top of the document while the status bar says `Ln 1901, Col 1` (end of file). The streamed load probably leaves the caret at the end; verify, it is a behaviour bug rather than a speed bug.

Tooling

8. No Windows performance harness exists. `window_qa`, `editor_perf`, `perf_gate.py`, `startup_bench.py` are Unix/X11-only (the Windows builds of `window_qa`, `editor_perf` and `emulator_bench` are empty 240 KB stubs). The Windows CI that used to run the smoke lab was removed (commit 81bee45).

## Not measured, and why

- Terminal key latency, terminal flood throughput, cursor-blink idle cost, Markdown live-edit typing. The live-input harness (real `SendInput`) was stopped because some keystrokes reached the Claude Code message box while impro was not in front. Do not run real-input tests on a desktop someone is using; use in-process synthetic events or an isolated VM session and abort when impro is not the foreground window.

## Fix prompt

See the final section of the chat reply that produced this file; the same prompt is kept below.

```text
You are optimising Impro (Rust, GTK 3, Windows 11 + Linux, repo root = current directory) for smoothness on Windows. Work in this Windows VM on a branch. Do not weaken Linux: gate Windows-only changes with cfg(windows) and keep shared code correct on both. Use `/c/msys64/ucrt64/bin` cargo (x86_64-pc-windows-gnu), `cargo build --release -p impro -j 3`, and run only the tests for crates you touch.

SAFETY: never inject OS-level keyboard/mouse input (SendInput, mouse_event, SetForegroundWindow tricks) on this desktop. Drive the app in-process (synthesise GdkEvents / call widget APIs from a test or example) or use IMPRO_QA_TIMING. If you ever need real input, first prove impro is the foreground window and abort otherwise.

Baseline (this VM, release): first paint 1.3-2.0 s vs 0.8 s for an empty GTK window (examples/startup_floor); CPU does not settle below 6% until 22-28 s because a GIO thread named "pool-0" burns ~5 s (Windows app-info / package scan); tab switching costs ~150 ms CPU each with main-loop stalls p95 ~45 ms / max ~100 ms; typing costs 6-7 ms CPU per character (one core at 166 chars/s); a 1.4 MB file takes ~16 s of CPU to re-lex after an edit and shows no highlight until it finishes; no Windows perf harness exists. Details and file:line evidence are in reports/windows/perf-audit.md - read it first.

Do the work in this order, measuring before and after each step and keeping a results table in reports/windows/perf-fix.md:

1. Harness (small, first). Make a Windows-capable, in-process measurement path: port the useful parts of crates/impro/examples/window_qa.rs, crates/impro-editor/examples/editor_perf.rs and scripts/ci/perf_gate.py off cfg(unix) (or add Windows equivalents) so that startup first-paint (IMPRO_QA_TIMING + IMPRO_QA_SCREENSHOT), tab switch, editor typing burst (CPU per char, main-loop stall p95/max via a g_timeout latency probe) and terminal typing/flood run without OS input. Add Windows entries to scripts/ci/perf-budgets.json calibrated from your own runs.

2. Startup. (a) Find what starts the "pool-0" GIO thread (sample it: SuspendThread + StackWalk64 on the thread, or run with G_MESSAGES_DEBUG and bisect gtk::Application/GApplication registration, icon-theme and content-type lookups, show_uri) and avoid or defer it so background CPU settles in < 8 s. (b) Build only what is visible at first paint: construct the hidden right terminal dock, settings pages, command palette and non-visible explorer parts lazily (crates/impro/src/window.rs MainWindow::with_values, around the "docks" and "terminal-pane" trace points), use no_show_all for hidden containers so show_all does not realise them, and move CSS work that is not needed for the first frame (style-settings ~93 ms) off the critical path or cache it. Target: first paint - empty-window floor <= 300 ms, and total process CPU to first paint <= 2.5 s.

3. Terminal (crates/impro-vte/src/windows/widget.rs, conpty.rs). (a) Make paint() O(damaged cells): do not clone the whole grid or rebuild the 269-entry override table per paint; iterate only rows/cells intersecting cr.clip_extents(); draw per run of same-style cells (one Pango layout per row-run, or a cached glyph surface/atlas) instead of one show_layout per cell; replace the wholesale 4,096-entry cache clear with an LRU. (b) typed() and the blink timer should invalidate only the cursor cell(s), not the whole widget. (c) Rework the output pump: read larger chunks (>= 16 KB), coalesce packets, drop the per-packet mpsc/to_vec/ack, parse in slices tied to the frame clock budget (about 4 ms), compute selection/cwd/adjustment once per batch instead of per 256-byte slice. Target: typing in a PowerShell dock adds < 1.5 ms CPU per char and no main-loop stall > 16 ms; a 6,000-line x 110-column flood completes without any stall > 32 ms and at >= 2 MB/s.

4. Editor (crates/impro-editor/src/highlight.rs, tab.rs, panel.rs). (a) Highlighting must be viewport-first and incremental: deliver highlight for the visible range (plus margin) as soon as it is lexed, lex the rest in the background in budgeted slices, keep partial results when cancelled, and keep the LexCache across tab deactivate/activate so switching to an unchanged tab does zero lexing. (b) Stop copying the whole buffer on the main thread per debounce: feed the worker with edit deltas (insert/delete ranges) or a shared rope/Arc<str>, drop the whole-text split('\n')/chars().count() scans and the second full text copy, and limit tag removal/re-application to the lexed dirty range that actually changed. (c) Per keystroke: throttle or defer update_status, make sync_dirty O(1) (track dirty via history/revision, not a full string compare), and justify or remove the forced gdk_window_process_updates in flush_edit by measuring. (d) switched(): only touch the previous and new tab, not all tabs. Target: rapid Ctrl+PageDown over 10 tabs (incl. an 11k-line file) <= 40 ms CPU per switch and main-loop stall p95 <= 16 ms / max <= 40 ms; editing in an 11k-line file <= 2 ms CPU per char; a 1.4 MB file shows visible-range highlight within 200 ms and never burns a full core for more than 2 s after a single edit.

5. Verify the freshly opened-file caret: the status bar shows Ln <last line> while the view is at the top; confirm and fix if it is a bug (caret should be at line 1 unless restored).

Rules: no behaviour regressions (run the crate tests you touch plus `cargo clippy -p <crate> -- -D warnings` and `cargo fmt --check`), commit in small steps with `<type>(<scope>): <summary>` messages, do not push, and finish with the before/after table (startup phases, tab switch CPU and stall, typing CPU/char, terminal CPU/char and flood time, idle CPU after 40 s, pool-0 CPU) plus anything you could not measure.
```
