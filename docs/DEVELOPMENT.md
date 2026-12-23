# Developing Impro

Building from source, the website, tests, performance and the project layout. Using Impro is
described in [MANUAL.md](MANUAL.md).

## Build from source on Linux

Build requirements: **Rust 1.88 or newer**. A C toolchain,
pkg-config and GTK3, VTE and WebKit2GTK development libraries are also required.
On Debian/Ubuntu:

```sh
sudo apt install build-essential pkg-config libgtk-3-dev libvte-2.91-dev libwebkit2gtk-4.1-dev
cargo build --release -p impro
cargo run --release -p impro -- [path ...]
```

The repository caps parallel compile jobs at 3 to bound memory on small machines;
`CARGO_BUILD_JOBS=N cargo build --release -p impro` overrides this limit.

`[path ...]` denotes optional folders and files; see [Opening projects](MANUAL.md#opening-projects).
The executable is `target/release/impro`. For command-line information:

```sh
cargo run --release -p impro -- --version
cargo run --release -p impro -- --help
```

Help begins `usage: impro [-h] [--version] [path ...]`. Bad arguments and paths that
do not exist exit with status 2; help and version need no display.

## Build on Windows

Windows builds use MSYS2 UCRT64 with GTK 3 and the `x86_64-pc-windows-gnu` target; see
[windows.md](windows.md). Installers and packages are described in [packaging.md](packaging.md).

## Website

The site at <https://lestoqz.github.io/impro/> is the static `website/` folder: no build step, no
framework, and nothing loaded from elsewhere. Open `website/index.html` in a browser to preview it.
Every push to `main` that changes `website/` is published by the **Website** workflow
(`.github/workflows/pages.yml`); it can also be run by hand from the Actions tab.

| File | What it is |
| --- | --- |
| `index.html`, `style.css` | The page and its look, which follows [design-tokens.md](design-tokens.md): flat square boxes, one-pixel lines |
| `impro.js` | The Impro window on the page: explorer, tabs, editor, notes, search, terminal, both graphs, menus and palette |
| `orbit.js` | The small project in that window, with its Git history. Its code really runs, in a worker |
| `themes.js` | The IDE's 14 themes. `python scripts/website-themes.py` writes them after a change to `themes.json` |
| `impro-window.webp`, `card.png` | A picture of the real IDE, also the fallback without JavaScript, and the card that links to the site show |

The window copies the interface by hand, so a visible change to the IDE needs one here too. A theme,
a colour or an edited file stays in the visitor's browser; only a click on the update icon asks
GitHub for the newest version, as in the IDE.

## Tests and limitations

Install Xvfb and D-Bus session support, then run:

```sh
bash scripts/test.sh
bash scripts/test.sh -p impro-core
bash scripts/test-install.sh
```

The test wrapper runs Cargo under Xvfb and a private D-Bus session. Without a
package selector it tests the workspace; `-p` selects just that crate. The install
test uses a temporary HOME and a release binary when present, or a small executable
fixture when absent; `IMPRO_INSTALL_BINARY` overrides the source executable.
It checks desktop metadata, repeated install/uninstall, copied contents, modes,
and help from outside the repository, without building. Run the GTK suites with
`G_DEBUG=fatal-criticals` for strict diagnostics, as shown in the architecture guide.

No GtkSourceView, persisted window geometry/layout/session, or Wayland-specific
testing. GTK3 CSS has no tree indent guides, and a GtkPopover always keeps room for
its arrow, which impro does not draw. Ctrl+P in the explorer opens the
Quick Switcher. Ctrl+Q quits even with terminal focus. Search uses Rust regex
syntax rather than Python regex syntax.

## Running all tests

There are no GitHub Actions test workflows; run the suites in the Linux and Windows VMs:

```sh
bash scripts/ci/run-tests.sh unit|integration|doc|js|all
```

See [ci.md](ci.md) for the test map and maintenance notes.

## Performance

These measurements were supplied from release builds on a four-core VM under
Xvfb. Startup used ten fresh processes (fresh process startup, not a flushed OS
page cache); times are medians unless a range or percentile is given. They are
measurements of those fixtures and that machine, rather than universal guarantees.

| Measurement | Result |
| --- | --- |
| Main entry to completed first paint of the full window | **201 ms**, 174–225 ms across ten processes |
| Python original, same startup comparison | 620 ms; impro before the icon work was 396 ms |
| Empty GTK window floor | about 45 ms |
| Keyboard to completed draw: open file / switch tab / toggle dock | 16 / 16 / 15 ms |
| Idle over ten seconds | one CPU tick; no recurring application timers |
| New terminal pane first paint | 14 ms median; 28 ms worst in a six-pane burst |
| Settled graph draw, 3,000 nodes, zoomed in | 3.3 ms median / 6.5 ms p95 |
| Graph open to first frame, 600 files | 36–55 ms |
| Layout tick, 3,000 nodes | 1.7 ms |
| Explorer search row application | 2 ms per slice |
| Full-window pixel comparison | zero changed pixels across dark/light, 1x/2x and normal/hover/pressed/insensitive captures |

The design rule is to keep GTK's main thread responsive: cancellable background
I/O, search and lexing, small result batches, lazy syntect loading, graph workers
only when the graph opens, and no WebKit process until a Git page opens. Animation
callbacks detach when settled. Raw first-frame icons avoid synchronous SVG loader
startup. Settled graph measurements depend on surface caching and label detail;
they do not measure every moving scene. Full-window parity captures do not imply
that every document, graph or Git page has been compared. For reproduction, see
[ARCHITECTURE.md QA helpers](ARCHITECTURE.md#qa-helpers).

## Environment variables

| Variable                                    | Purpose                                                                       |
| ------------------------------------------- | ----------------------------------------------------------------------------- |
| `IMPRO_REDUCE_MOTION=1`                     | Finish interface animations immediately                                       |
| `IMPRO_QA_SCREENSHOT=path.png`              | Capture the first complete window paint and exit; parent directory must exist |
| `IMPRO_QA_TIMING=1`                         | Print startup phases and `first-paint-ms` with the screenshot helper          |
| `IMPRO_QA_TRACE=1`                          | Trace startup phases to stderr                                                |
| `IMPRO_EDITOR_TRACE=1`                      | Print editor/highlighting diagnostic timings                                  |
| `IMPRO_UPDATE_VERSION=1.0.0-rc1`            | Debug builds: take this for the running version, to try an in-app update      |
| `IMPRO_INSTALL_BINARY=/absolute/path/impro` | Install an existing executable without rebuilding                             |

QA examples also accept capture and fixture variables documented in
[Architecture](ARCHITECTURE.md#qa-helpers). Graph-related identity constants
are reserved for diagnostics; they are not renderer-selection options. Graph view
always uses its native renderer.

## Project layout

| Path                       | Responsibility                                                       |
| -------------------------- | -------------------------------------------------------------------- |
| `crates/impro`             | Binary and application/window integration                            |
| `crates/impro-core`        | Settings, themes, filesystem and note logic; no GTK                  |
| `crates/impro-ui`          | Shared widgets, CSS registry, motion, icons and note toolbar         |
| `crates/impro-vte`         | GTK3-compatible VTE wrapper and local sys binding                    |
| `crates/impro-explorer`    | File tree, notes list, project search and Git status                 |
| `crates/impro-editor`      | Tabs, source editing, gutters and syntect highlighting               |
| `crates/impro-markdown`    | Live Markdown, block/table editing, slash menu and selection toolbar |
| `crates/impro-terminal`    | Bottom/right terminal panes, splits and resize handling              |
| `crates/impro-chrome`      | Titlebar, palettes, overlay and notices                              |
| `crates/impro-settings-ui` | Searchable settings dialog and hotkeys                               |
| `crates/impro-graph`       | Native graph engine, layout, renderer and controls                   |
| `crates/impro-gitviews`    | Git history/diff data and embedded WebKit pages                      |
| `crates/impro-update`      | In-app updates from the GitHub releases, and their popup             |
| `docs`                     | Architecture, Windows, packaging, CI, graph behaviour, design tokens |
| `packaging`                | Linux user installer, `.deb` metadata, Windows installer, icons      |
| `scripts`                  | Test wrappers and startup measurement helper                         |

See [Architecture](ARCHITECTURE.md) for dependency direction and QA helpers,
and [Design tokens](design-tokens.md) for shared geometry, colour and motion.

