# impro architecture

impro is a Rust 2021 workspace on one GTK3 gtk-rs **0.18** stack. Shared
versions live in the root `Cargo.toml`; `webkit2gtk` is 2.0. Local `impro-vte`
wraps libvte-2.91 without introducing a second GLib/GTK ABI; its nested
`impro-vte-sys` package supplies the FFI. The workspace requires Rust 1.88 or
newer, matching the minimum required by the locked `plist`, `time` and `time-core`
releases. Cargo jobs are limited to three; run one Cargo operation at a time.

## Crates and dependency direction

| Crate | Responsibility | Internal dependencies |
| --- | --- | --- |
| impro-core | Identity, 14 themes, settings, filesystem operations, pure note edits | None; no GTK/GIO |
| impro-ui | Shared CSS/provider, tokens, motion, widgets, icons, note toolbar | core |
| impro-vte | Safe Terminal/Pty and local FFI | Local sys binding |
| impro-explorer | File tree, notes, search, Git status | core, ui, chrome |
| impro-terminal | Docks, panes, terminal bar and resize handling | core, ui, vte |
| impro-editor | Tabs, gutter, source editing and syntect highlighting | core, ui, chrome, markdown |
| impro-markdown | Markdown parsing, block/table edits, live rendering, slash/selection menus | core, ui |
| impro-chrome | Titlebar, palettes, overlays and notices | core, ui |
| impro-settings-ui | Searchable settings dialog and hotkeys | core, ui |
| impro-gitviews | Git data, Git graph and commit WebKit hosts/assets | core, ui |
| impro-graph | Independent native graph engine and GTK view | core, ui |
| impro-update | In-app updates from the GitHub releases: the look, the checked download, the installer, the popup | core, ui |
| impro | Binary, application, window and feature integration | All feature crates, core, ui |

Direction is `impro → feature crates → impro-ui → impro-core`; VTE is a sibling
of ui. Features never depend on the application crate. Editor → Markdown is
the explicit feature dependency. Graph engine modules are GTK-free even though
the crate also contains its native GTK view. No async runtime is used.

## Application modules

| Module in `crates/impro/src` | Responsibility |
| --- | --- |
| `main.rs`, `cli.rs` | Argument parsing (`impro [path ...]`), logging panic hook and process exit |
| `launch.rs` | Pure launch resolution (project root and files from the arguments, "ambient launch" detection) and the `state.json` store of the last and recent folders, the workplace and what the updater remembers |
| `session.rs` | The workplace: window size and, per folder, open files, docks and explorer; saving it, bringing it back and going to another folder |
| `updates.rs` | The update icon and its popup in the window, the daily look, the notice when a download ends |
| `welcome.rs` | Start page shown while no tab is open: actions with their real shortcuts and recent folders, installed through `EditorPanel::set_empty_widget` |
| `win/` | Window-frame seam. `policy.rs` holds the pure decisions (title, DWM attribute list, first-run theme, reduce motion) and is tested on Linux; `sys.rs` and `frame.rs` make the Windows OS calls and compile to no-ops elsewhere |
| `lib.rs` | Library exports used by the binary, integration tests and QA examples |
| `app.rs` | GTK application lifecycle, initial settings snapshot, first-paint capture |
| `window.rs` | `MainWindow` composition, panel signals, project lifecycle and shutdown |
| `commands.rs` | File/View menus, accelerators, palette, quick switcher and cache warmup |
| `docks.rs` | Bottom/right dock choice, capacity, fullscreen and feature toggles |
| `views.rs` | Native graph hosting, Git graphs, commit tabs and note actions |
| `preferences.rs` | Settings dispatch, live theme/font changes and write-behind integration |
| `style.rs` | Idempotent registration of every feature's CSS |
| `startup_icons.rs` | Preparation of remaining native icon render points |

The window owns a horizontal sidebar split, a bottom vertical dock split, a
right horizontal dock split, editor, titlebar and overlay. Bottom terminals are
side by side; right terminals are stacked. All pane kinds share the configured
capacity. Graph/Git handles and commit tabs have explicit shutdown hooks.
Callbacks use weak window owners; closing the window cancels pending work.
Project epochs reject responses from a previous Open Folder operation.

## Startup sequence

1. Parse arguments before GTK; `--help` and `--version` exit without a display.
   Initialize bundled icon support and read the settings snapshot before UI event
   dispatch. The application id is `dev.impro.impro`, with window title `impro`.
   A launch that names only files gives them to the running impro and ends: on Linux through
   the application id, on Windows, where there is no session bus, with a window message
   (`win::hand_over`).
2. Register feature CSS and apply the initial palette/fonts. Construct the
   complete widget skeleton: titlebar, explorer, editor, dock containers and
   overlay. Wire menus/signals and apply in-memory preferences. Initial directory
   scanning is asynchronous; it does not wait for the complete tree.
3. Create the terminals of the remembered workplace, or the default bottom one, only
   when autostart is enabled. They leave the keyboard to the editor. Custom
   shell paths are validated on a worker before their first pane is spawned.
   VTE spawning is asynchronous. No graph index or WebKit view is created here: remembered
   graph and Git panes follow after the first draw, at LOW idle priority. Remembered files
   are looked up on a worker and then open like those of the command line.
4. Prepare the first-frame icons, show the window and let GTK allocate/draw the
   complete layout. `layout_ready()` gates the first-paint screenshot milestone.
5. After that draw, warm the command palette at LOW idle priority. Realisation
   and measurement proceed in slices, one native widget operation per dispatch;
   `OverlayHost::cache_prompt` retains the hidden prompt for fast reopening.
   The idle source removes itself when finished or the window closes.

6. Five seconds after the window was made, take the day's look for a newer version if it is due
   (`updates.rs`). Its thread starts with that first look; the popup is built when it is first
   opened. Tests and QA runs have no updater and never use the network.

Expensive features are lazy: quick-switcher enumeration starts on demand,
syntect loads syntax data in a worker on first use, graph workers start on graph
open, and Git pages share a WebKit process created on first use. The skeleton
and required preference wiring are synchronous; background results and optional
work arrive through channels or bounded idle slices.

### First-frame icons

`crates/impro-ui/assets/icons` contains exact raw RGBA pixels at 1x and 2x for
startup symbolic icons. `impro_ui::icons` supplies these directly for supported
palette/state/scale combinations. Native GTK rendering remains the fallback for
other themes, colours and translucent states. This avoids the first-show SVG
loader's process and file-loading costs without changing the captured pixels.
The application registers a small CSS rule preventing GTK from dimming the
already coloured raw icons twice. `startup_icons.rs` prepares tree cells and
window decoration render points while preserving semantic icon names.

## CSS registry and theme flow

`impro::style::init()` calls every feature's `init()` once, before applying the
first theme. Each registers a named CSS builder in `impro-ui`; the shared layer
never imports features. Builders expose `css(&UiColors) -> String`, render their
own templates and are assembled in registry name order with shared base CSS.
Stable names make repeat registration harmless and avoid dependency cycles.

`impro_ui::render_css` resolves palette expressions in templates.
`style::{TOKENS,build_css,build_overrides,with_accent}` build shared geometry and
overrides. `apply_theme(theme, accent, ui_font, editor_font)` validates CSS before
replacing the shared provider and GTK dark preference. Strings are cached by
full palette/font contents and invalidated when builders register. Existing
widgets update through that provider. Syntax tags, terminal ANSI colours and
Git/native graph styles also receive explicit theme/font updates from the host.
`current_theme()` supplies the effective palette after accent overrides.
See [design-tokens.md](design-tokens.md) for geometry and motion constants.

On Windows Pango finds no replacement font by itself, so every font list ends with the fonts for the
other scripts (`impro_core::platform::with_fallbacks`). Pango would load such a list again for each
piece of text, ten times the cost of the layout; `impro-ui/src/fontsets.rs` remembers the loaded fonts
instead. Without it, large files take twice as long to measure.

## Data, settings and Markdown

`impro-core` contains pure themes, validation, note transformations and filesystem
helpers. Themes have UI, syntax, terminal and chrome maps; syntax uses 26 token
roles. Editor highlighting maps syntect scopes to these roles off-thread.
Filesystem operations return structured errors, protect project/filesystem roots,
and do not silently replace a failed trash operation with permanent deletion.

The last and recent folders, the workplace, and when impro last looked for updates and what it
found, are kept apart from settings in `state.json` next to `settings.json` (see `launch.rs`), so
the settings schema is untouched. The workplace (`session.rs`) is written two seconds after files or
panes open and close, when the folder changes and when the window closes; a run that was started
with files, and a QA run, keep only the size of the window.

`impro-core/src/textfile.rs` turns the bytes of a file into text and back. It keeps the encoding,
the byte order mark and, in a file that mixes them, the line end of every line; the editor and the
search share it.
Settings resolve to `$XDG_CONFIG_HOME/impro/settings.json`, or
`~/.config/impro/settings.json`. Defaults, ranges and choices are embedded in
`crates/impro-core/src/{defaults,limits,choices}.json`. Invalid input falls back
to defaults or clamps to bounds. Saves preserve unknown keys and atomically
replace a 0600 temporary file after flush/fsync; the parent directory is synced
best-effort. Changes apply immediately in memory; write failures produce notices.
`graph` and `gitgraph` blobs have feature-owned normalization; the settings dialog
also exposes validated `gitgraph_*` keys. Graph controls synchronize across views.

Notes live in `.impro/Notes`, created lazily. Editor and Markdown offsets count
Unicode characters, matching GtkTextBuffer rather than UTF-8 bytes. Live Markdown
renders around the active source line; source remains the authoritative document
for saving, find, copy, undo and cursor reporting. Find (`impro-editor/src/find.rs`) lists all
matches but marks only those around the caret, and the tab strip (`strip.rs`) is impro's own around
a GTK notebook, whose arrows would change the open tab. Source mode is available through
Ctrl+Shift+M. Table grids are built lazily through `TableHost`, retain stable block
marks, forward history to the editor and fill visible cells between loop yields. GTK measures all
cells of a grid whenever one is added, so a table with more than 600 cells has widgets only for the
rows near the viewport. The others are measured with a cell that is never shown, exactly, so that
nothing moves when their widgets come.
Slash commands and the selection toolbar share pure note-edit commands from core.

## Scrolling

The wheel glides in the editor and in the long lists (`impro-ui/src/glide.rs`): it moves a goal, and
the view follows, one step for each refresh of the screen. `refresh.rs` tells of the refreshes. On
Linux that is GTK's frame clock. On Windows this clock is a timer of its own, so a thread waits for
the compositor instead, and the picture is painted right after the step.

GTK 3 paints with the processor. For a scrolled text that means the whole view each time, which
takes longer than a refresh on a large screen. On Windows the picture of a text therefore lies on a
sheet in front of the window while it moves (`layer.rs`, DirectComposition). The graphics card moves
the sheet, and only what came into view or changed is painted. The invalidate handlers of GDK tell
what changed. When the text rests, GTK paints it in the window as usual, and the sheet goes away.
Without such a compositor all of this stays away, and GTK scrolls as before.

To keep that fast:

- What makes GTK invalidate a whole view during a scroll costs a full picture. `show`, `hide`, and
  adding or removing a child of a container do. Use `set_child_visible`, and wrap the rest in
  `glide::quietly` where nothing else changes.
- Widgets on the text of a note lie in its text window, each in a holder with a window of its own
  (`livemd/layout.rs`). GTK moves them together with the text. Their place on the line is remembered
  and looked up again only when the line, the width or the style changes.
- `gtk_text_view_set_tabs`, another font and another width make GTK measure the whole text again.
  A tab that is not seen takes over a new font or theme when it is shown
  (`EditorTab::update_look`).

## Updates

`impro_update::Updater` goes from a look at GitHub's latest release to an installed version, one
`Step` at a time, on a thread of its own. The network, the clock, the installer and the state file
come with its `Setup`, so tests give it canned answers. Rules to keep when you change it:

- Run nothing that is not proven: with a missing or wrong size or SHA-256 the file is deleted. An
  installer is checked again right before it starts, and held so that nobody can replace it.
- Take the installer only from this repository's release address over HTTPS. GitHub redirects from
  there to its file store; every step stays HTTPS, and the system checks the certificates.
- Download and start nothing until the person clicks.
- Never work on GTK's thread, and let a closing window go at once, also in the middle of a download
  or while the installer is open.
- No tests on the network. A safeguard gets a test that fails without it.
- The names are a contract with every installed copy; see
  [Publishing a release](packaging.md#publishing-a-release).

## Threading, borrows and safety

Only GTK's main thread creates or updates GTK objects or uses the thread-local
CSS registry. Owned paths, text, theme/settings data and search/index results can
cross workers. Use `std::thread` and GLib main-context channels/invoke, cooperative
cancellation and epochs. Directory/file I/O, Git commands, search, graph indexing
and syntax lexing belong on workers. Apply results in small slices: the design
budget is at most 4 ms of application work per batch. A slice does not bound GTK's
subsequent allocation/paint time. The text of a file is the exception: it goes into the editor in one
piece (a fraction of a second for the largest file), because GTK measures and paints again after every
piece, which made large files read-only for up to a minute.

Search in Files and the quick switcher leave out what Git ignores (`impro-core/src/walk.rs`).
The walk reads the rules itself, folder by folder, and starts no `git` program. The search reads the
files with several threads, because a virus scanner looks into each file when it is opened for the
first time. Their results are put into the order of the list.

The commit page gets the lines of its files with their colours at once only for a small commit. For
a large one it gets the list (`diff::overview`) and asks for the lines of a file when that is opened.

The native graph currently advances allocation-free layout steps in bounded
frame-clock callbacks on GTK's thread; indexing/building and preference writes
are off-thread. It reuses flat arrays and a Barnes–Hut tree, and caps catch-up
steps. Keep these steps bounded; do not describe them as a background layout
worker. See [graph-view.md](graph-view.md) for the renderer and idle lifecycle.

Never retain a `RefCell` borrow across GTK calls, signal emissions, callback
invocation or builder invocation. Copy, clone or take the state out first:
selection changes, CSS reloads and widget removal can synchronously re-enter.
Use `Cell` for scalar flags, weak owners for callbacks and `try_borrow*` where
re-entry is expected. User documents, paths and JSON must return errors rather
than panic. The binary installs a logging panic hook.

Idle has no recurring application timers: on the days after the start, the look for updates comes
when the window gets the focus. Open files are compared with the disk at the same moment, at a tab
switch, at the first edit, and when the explorer's watcher reports the current file
(`impro-editor/src/disk.rs`). Reuse that watcher rather than adding another one: on Windows an open
folder watcher keeps the folders above it from being renamed. Debounce sources exist only for
pending changes; animation uses a shared frame-clock callback only while active. Unmapping or
destroying a widget cancels its animation. A hidden graph pauses; a settled graph detaches its tick
callback. VTE or WebKit may perform their own housekeeping.
Reduce motion, `IMPRO_REDUCE_MOTION=1`, or disabled GTK animations finish new tweens
immediately. Notice lifetimes use one-shot timers while notices are visible.

## Platform backends

The feature crates are platform-neutral GTK 3 code. Two things differ per platform and
sit behind seams chosen with `cfg`:

| Concern | Linux | Windows |
| --- | --- | --- |
| Terminal (`impro-vte`) | `unix.rs`: safe wrapper over libvte-2.91 (`impro-vte-sys`) | `windows/`: ConPTY pseudo console (`conpty.rs`), a terminal emulator (`emu/`) and a GTK widget (`widget.rs`) behind the same `Terminal`/`Pty` API |
| Window frame | CSD `GtkHeaderBar` set with `set_titlebar` (menus and impro's window buttons in one bar) | Native frame without its caption; the same bar is docked at the top of the content (`TitleBar::new_docked`) and `win/` removes the caption and makes the bar act as one. Settings does the same with `titled_bar`; dialogs (`frame_dialog`) use a CSD bar on both platforms |
| Updates (`impro-update`) | libsoup, which WebKitGTK brings along; a newer version is pointed out and its page opened, as there is no installer to start | WinHTTP; the installer is downloaded, checked against GitHub's size and SHA-256, and started |
| Git pages (`impro-gitviews`) | `gitviews.rs`: WebKitGTK hosts | `gitviews_windows.rs`: WebView2 host, with `windows_policy.rs` (navigation policy), `windows_diag.rs` (diagnostics) and `notice.rs` (fallback page when WebView2 is unavailable) |

The page assets, protocol and Git data code are shared. `impro-vte` also has a
`stub-backend` feature (`stub.rs`) with the same API and no process behind it.

`impro-core` keeps the remaining differences out of the feature crates, without GTK:
`platform` (per-user directories: XDG on Unix, `%APPDATA%` on Windows), `process`
(child spawning that behaves the same everywhere, for example no console window for
children on Windows) and `exec` (executable discovery, including `PATHEXT` on Windows).
`crates/impro/build.rs` embeds the icon, version info and manifest on Windows and does
nothing on Linux. Windows setup, packaging and the Linux `.deb` are described in
[windows.md](windows.md) and [packaging.md](packaging.md).

## Build and test

```sh
cargo build --workspace
G_DEBUG=fatal-criticals bash scripts/test.sh
G_DEBUG=fatal-criticals bash scripts/test.sh -p impro-core
cargo fmt --check
cargo clippy --workspace -- -D warnings
node crates/impro-gitviews/tests/js/index.js
bash scripts/test-install.sh
```

`scripts/test.sh` exports `GDK_BACKEND=x11 GIO_USE_VFS=local` and runs
`xvfb-run -a dbus-run-session -- cargo test`. It defaults to `--workspace`;
`-p`/`--package` selects individual crates. Pure core tests also work without a
display. GTK suites serialize UI closures onto their dedicated GTK thread;
WebKit integration runs in separate process hosts. Feature `VERIFICATION.md`
files document test groups and composition contracts; the final window's host
cases are in `crates/impro/tests` and `window_qa`.

## QA helpers

Use release binaries for timing. Create screenshot parent directories first;
PNG encoding is excluded from `first-paint-ms`. The screenshot helper captures
only after the complete-layout draw has flushed and exits nonzero on failure.
`IMPRO_QA_TIMING=1` prints phase timings; `IMPRO_QA_TRACE=1` traces to stderr.

```sh
cargo build --release -p impro
mkdir -p .ceo/qa
IMPRO_QA_SCREENSHOT=.ceo/qa/window.png IMPRO_QA_TIMING=1 GDK_BACKEND=x11 xvfb-run -a dbus-run-session -- target/release/impro /tmp
cargo build --release -p impro --example window_qa --example startup_floor
G_DEBUG=fatal-criticals GDK_BACKEND=x11 xvfb-run -a dbus-run-session -- target/release/examples/window_qa performance
```

`window_qa` supports `git` (default, repository integration), `performance`,
`capture` and `controls`. `IMPRO_QA_CONTROLS_DIR` chooses control-state capture
output; `IMPRO_QA_QUIET_FOCUS` controls capture focus handling. Inspect the example's
arguments before automating captures. `startup_floor` supports `empty`, `style`,
`chrome`, `glyphs`, `native` and `decorations`; supply `IMPRO_QA_SCREENSHOT`.

`crates/impro/examples/startup_bench.py` interleaves ten or more fresh release
processes for before/after workspace, empty-window and chrome comparisons.
`--before` is a saved baseline directory containing `impro` and `startup_floor`;
`--after` defaults to `target/release` with `examples/startup_floor`. For example,
after preparing that baseline under `.ceo/qa/before`:

```sh
GDK_BACKEND=x11 xvfb-run -a dbus-run-session -- python3 crates/impro/examples/startup_bench.py --before .ceo/qa/before --after target/release --root /tmp --runs 10 --output .ceo/qa/startup.json
```

It records a separate initial session-service warmup and excludes PNG encoding.
Fresh processes do not mean a cold filesystem cache. Preserve identical project,
settings, fonts, display scale and window dimensions for comparisons.
`scripts/startup-bench.py` is a separate process-launch-to-X11-map harness with an
optional read-only Python reference root; mapping and completed paint are different
milestones. Run it under Xvfb/D-Bus, with `--runs 10 --output .ceo/qa/map.json`.

| Feature | QA examples (Cargo package / example) |
| --- | --- |
| Graph | `impro-graph` / `graph_demo`, `graph_bench` |
| Whole window: speed of typing, scrolling, resizing, tabs, large files | `impro` / `perf_qa` |
| Chrome | `impro-chrome` / `chrome_demo` |
| Markdown tables | `impro-markdown` / `table_demo` |
| Editor and Markdown host | `impro-editor` / `editor_demo`, `editor_perf` |
| Explorer | `impro-explorer` / `explorer_demo`, `perf` |
| Terminal | `impro-terminal` / `dock_demo` |
| Settings | `impro-settings-ui` / `settings_demo` |
| Git pages | `impro-gitviews` / `git_demo`, `git_perf`, `webkit_host_qa` |

For example, `cargo run -p impro-graph --example graph_demo -- --vault /tmp` opens a native
graph demo on a display. `table_demo` accepts a theme id and optional PNG path;
`editor_demo` accepts `IMPRO_DEMO_THEME`, `IMPRO_DEMO_FIXTURES` and
`IMPRO_QA_SCREENSHOT`. Graph benchmark image output uses `IMPRO_GRAPH_BENCH_IMAGES`;
chrome's cache benchmark uses `IMPRO_CHROME_BENCH_CACHE=1` with its ignored prompt
benchmark test. These are QA controls, not user renderer switches.

Measured startup/input/terminal/graph results and the scope of the pixel comparison
are in the README's Performance section. They are recorded results from the
four-core VM, not timings inferred from unit-test execution.
