<p align="center">
  <a href="https://lestoqz.github.io/impro/"><img src="website/impro.png" alt="Impro logo" width="128"></a>
</p>

<h1 align="center">Impro</h1>

<p align="center">
  <b>Download</b>: <a href="https://github.com/LesToqz/impro/releases/tag/v1.0.0-rc1">Impro 1.0.0-rc1 (source)</a>
  &nbsp;|&nbsp;
  <b>Website</b>: <a href="https://lestoqz.github.io/impro/">lestoqz.github.io/impro</a>
  &nbsp;|&nbsp;
  <b>User manual</b>: <a href="docs/MANUAL.md">docs/MANUAL.md</a>
</p>

<p align="center">Impro 1.0.0-rc1 · <a href="https://github.com/LesToqz/impro/releases/tag/v1.0.0-rc1">Release notes</a> · <a href="https://github.com/LesToqz/impro/releases">All versions</a></p>

> [!WARNING]
> **Release candidate, source only.** There is no installer yet: build Impro from source as shown below.
> Please [report](https://github.com/LesToqz/impro/issues) what does not work before 1.0.0.

<h3 align="center">A small IDE for Linux and Windows, written in Rust</h3>

<p align="center"><b>Editor · Live Markdown notes · Terminal docks · Project graph · Git history</b></p>

<p align="center">Keep notes, a terminal and a map of your project beside your code, in one fast GTK 3 window.</p>

## What is in it

- A tabbed editor with syntax highlighting for 20+ languages, find, bracket matching and
  zoom; Markdown files edit as a live preview.
- A project explorer with Git status colours, pinned parent folders while you scroll, file
  operations and Search in Files (match case, regular expressions).
- Notes in `.impro/Notes` with slash commands for headings, lists, to-dos, tables, code and
  Mermaid blocks.
- Terminal docks at the bottom and the right, up to eight panes each: VTE on Linux, ConPTY on
  Windows.
- A native project graph of notes, links, tags and code imports, with a local graph of the
  current file.
- A read-only Git graph with commit pages and unified or split diffs.
- Quick Switcher (Ctrl+P), Command Palette (Ctrl+Shift+P), 14 themes and a searchable
  Settings window.

## Install

Linux: build Impro (below), then `bash packaging/install.sh` installs it for your user under
`~/.local`, with an app menu entry, icons and "Open With" for text and source files;
`--uninstall` removes it and keeps your settings. Windows: build it in MSYS2 UCRT64 as
described in [docs/windows.md](docs/windows.md). The `.deb`, the Windows installer and the
portable zip are built with the scripts in [docs/packaging.md](docs/packaging.md).

## Documents

- [docs/MANUAL.md](docs/MANUAL.md): using Impro, feature by feature, with every shortcut and setting.
- [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md): building, tests, performance and the project layout.
- [docs/windows.md](docs/windows.md): building and running on Windows.
- [docs/packaging.md](docs/packaging.md): the `.deb`, the Windows installer and the portable zip.
- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md), [docs/graph-view.md](docs/graph-view.md) and
  [docs/design-tokens.md](docs/design-tokens.md): for development.

## Build from source

Rust 1.88 or newer. On Debian or Ubuntu:

```sh
sudo apt install build-essential pkg-config libgtk-3-dev libvte-2.91-dev libwebkit2gtk-4.1-dev
cargo build --release -p impro            # the program is target/release/impro
cargo run --release -p impro -- [path ...]
bash packaging/install.sh                 # install for your user
```

On Windows 10 1809+ or 11, x64, set up GTK 3 in MSYS2 UCRT64 and the Rust
`x86_64-pc-windows-gnu` toolchain ([docs/windows.md](docs/windows.md)), then:

```sh
cargo run --release --target x86_64-pc-windows-gnu -p impro -- .
```

## Licence

Impro is free software under the MIT licence ([LICENSE](LICENSE)). Bundled icons keep their
own licences, listed in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
