# AGENTS.md — Impro

Guidance for AI coding agents and contributors working in this repository.

## Project overview
Impro is a small, **cross-platform IDE for Linux and Windows 10 1809+/11 (x64)**,
written in Rust (MIT licensed, Rust 1.88+, edition 2021) with GTK 3 (gtk-rs),
syntect for highlighting and WebKit2GTK for web content. It has a project
explorer and search, tabbed editor with live Markdown notes, terminal docks, a
native project graph, read-only Git history, palettes and settings.
See `README.md` for install and usage.

## Layout (Cargo workspace, `crates/*`)
| Crate | Role |
| --- | --- |
| `impro` | Binary: app, CLI, launch, window; Windows-only code in `src/win/` |
| `impro-core` | Shared logic: settings, process/exec, filesystem ops, `platform.rs` |
| `impro-ui`, `impro-chrome` | Shared UI widgets and window chrome |
| `impro-editor`, `impro-markdown` | Editor tabs and Markdown rendering |
| `impro-explorer` | File explorer and search |
| `impro-graph` | Project graph (link parsing, index, layout, view) |
| `impro-gitviews` | Read-only Git history pages |
| `impro-terminal`, `impro-vte` | Terminal: VTE 2.91 on Linux, ConPTY on Windows |
| `impro-settings-ui` | Settings dialog |

Other folders: `packaging/` (Linux `.desktop`, metainfo, Debian files,
`install.sh`; `packaging/windows/` for the Windows installer and portable zip),
`scripts/` (test, CI, parity, benchmark and Windows helpers), `docs/`.

## Cross-platform rules
- Linux and Windows are both first-class. A change must not break either one.
- Keep platform code isolated: use `#[cfg(windows)]` / `#[cfg(unix)]` /
  `#[cfg(target_os = ...)]` and per-target dependency tables in `Cargo.toml`
  (`[target.'cfg(windows)'.dependencies]`), as the existing crates do. Put shared
  behaviour in `impro-core` and OS differences in `platform.rs`, `process.rs`,
  `exec.rs`, `fsops.rs` or `src/win/`.
- Use `std::path` APIs, never hard-coded `/` or `\` separators or home/config
  locations; go through the settings/platform helpers.
- Do not add a dependency that only builds on one OS without gating it by target.
- Linux build deps (Debian/Ubuntu): `build-essential pkg-config libgtk-3-dev
  libvte-2.91-dev libwebkit2gtk-4.1-dev`. Windows builds use MSYS2 UCRT64 with
  GTK 3 and the `x86_64-pc-windows-gnu` target (see `docs/windows.md`).

## Build and test
- Build: `cargo build --release -p impro`; run: `cargo run --release -p impro -- [path ...]`.
- Unit tests are inline `#[cfg(test)]` modules; integration tests live in each
  crate's `tests/` directory.
- Run: `bash scripts/ci/run-tests.sh unit|integration|doc|js|all`. GUI tests need
  a display; on Linux `scripts/test.sh` wraps them in `xvfb-run` and
  `dbus-run-session`.
- There are currently no GitHub Actions workflows, so nothing runs tests
  automatically. Run them locally before reporting work as done.

## Git workflow
- Work on a branch; do not push directly to `main` unless the user asks.
- Commit messages: `<type>(<scope>): <summary>`, type is one of
  feat|fix|test|docs|refactor|chore.
- Commit with the GitHub noreply email configured for this repo; GitHub rejects
  pushes that expose a private address.

## Licensing
- Impro is MIT. Do not copy code from other projects without checking its
  license. Zed's editor code is GPL-3.0 (incompatible with MIT); only
  Apache-2.0/MIT code may be copied, with notices in `THIRD_PARTY_NOTICES.md`.
