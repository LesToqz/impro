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
| `impro-update` | In-app updates from the GitHub releases and the popup of the update icon |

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

## Development environment
Impro is built and tested **inside two virtual machines, not on the host
laptop**. Because Impro targets both Linux and Windows, each OS has its own VM;
a change is only verified once it builds and passes tests in the VM for every
platform it could affect. Do not assume the host has a working Rust/GTK
toolchain, and do not report a build or test result from the host.

| Machine | Role | Specs |
| --- | --- | --- |
| Host laptop (Lenovo LOQ, Windows 11 Pro) | Editing, git, running the VMs | AMD Ryzen 7 8845HS (8 cores / 16 threads, up to 5.1 GHz), 16 GB DDR5-5600, 512 GB PCIe Gen4 SSD + WD_Black SN7100 500 GB NVMe, NVIDIA RTX 4050 6 GB (not used by the VMs) |
| Windows 11 VM | Windows build, MSYS2 UCRT64 + GTK 3, `x86_64-pc-windows-gnu` target, installer/portable zip | 8 GB RAM, 8 vCPUs (1 processor x 8 cores), 90 GB disk, NAT networking |
| Ubuntu VM | Linux build (VTE 2.91, WebKit2GTK 4.1), `xvfb-run` GUI tests, `.deb`/`install.sh` packaging | 8 GB RAM, 8 vCPUs (1 processor x 8 cores), 90 GB disk, NAT networking |

Resource notes for agents:
- Both VMs are sized at 8 GB each on a 16 GB host, so running both at once
  leaves the host short on memory. Prefer one VM building at a time, and avoid
  starting a second heavy build while one is running.
- Release builds of the gtk-rs workspace are memory-hungry. If a build is
  killed or the VM starts swapping, cap parallelism (`cargo build -j 4` or
  `CARGO_BUILD_JOBS=4`) instead of retrying at full parallelism.
- 90 GB disks hold the OS, toolchain and `target/`. Check free space before a
  full rebuild and run `cargo clean` rather than letting `target/` grow
  unbounded; keep `target/` on the VM's local disk, not a host shared folder.
- NAT networking means the VMs reach the internet (crates.io, apt, MSYS2
  mirrors) but are not directly reachable from outside; do not rely on inbound
  connections to a VM.

## Build and test
- Run every command in this section inside the relevant VM (see above).
- Build: `cargo build --release -p impro`; run: `cargo run --release -p impro -- [path ...]`.
- Unit tests are inline `#[cfg(test)]` modules; integration tests live in each
  crate's `tests/` directory.
- Run: `bash scripts/ci/run-tests.sh unit|integration|doc|js|all`. GUI tests need
  a display; on Linux `scripts/test.sh` wraps them in `xvfb-run` and
  `dbus-run-session`.
- The only GitHub Actions workflow is **Website** (`.github/workflows/pages.yml`),
  which publishes `website/` to GitHub Pages on pushes to `main`; nothing runs
  tests automatically. Run them in the VM(s) before reporting work as done: Ubuntu
  for Linux behaviour, Windows 11 for anything touching `src/win/`, ConPTY,
  `#[cfg(windows)]` code or the Windows packaging, and both for shared code.

## Git workflow
- Work on a branch; do not push directly to `main` unless the user asks.
- Commit messages: `<type>(<scope>): <summary>`, type is one of
  feat|fix|test|docs|refactor|chore.
- Commit with the GitHub noreply email configured for this repo; GitHub rejects
  pushes that expose a private address.

## Releases and in-app updates
- Installed copies find updates by this repository's address, the tag `v<version>` and the file name
  `impro-<version>-x64-setup.exe`. Never change one of them, and never put another installer under a
  published version. The steps are in `docs/packaging.md`, "Publishing a release"; publish only when
  the user asks for it.
- The rules for the updater's code are in `docs/ARCHITECTURE.md`, "Updates". Its tests use canned
  answers, never the network.

## Licensing
- Impro is MIT. Do not copy code from other projects without checking its
  license. Zed's editor code is GPL-3.0 (incompatible with MIT); only
  Apache-2.0/MIT code may be copied, with notices in `THIRD_PARTY_NOTICES.md`.
