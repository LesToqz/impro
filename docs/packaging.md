# Packaging

impro ships as a Debian package for Linux and as an installer plus a portable zip
for Windows. They are built by hand, each in the virtual machine of its system: no
GitHub Actions workflow builds, tests or publishes a package. Windows usage is in
[docs/windows.md](windows.md).

## Linux `.deb`

Built by `scripts/package/build-deb.sh` from a release binary:

```sh
cargo build --release --locked -p impro --bin impro
scripts/package/build-deb.sh target/release/impro [--version X.Y.Z] [--out DIR]
```

Output: `impro_<version>_<arch>.deb` in `dist/` by default. The version defaults to the
workspace version (a Debian native package, so the changelog is `changelog.gz`).

### Contents

| Path | Notes |
| --- | --- |
| `/usr/bin/impro` | 0755 |
| `/usr/share/applications/impro.desktop` | from `packaging/impro.desktop` (`Exec=impro %F`, `MimeType` for common text and source files so impro is offered in "Open With"; never a default handler; `StartupWMClass=impro`, the class GTK really sets) |
| `/usr/share/metainfo/dev.impro.impro.metainfo.xml` | AppStream data from `packaging/dev.impro.impro.metainfo.xml`; the licence expression lists the bundled icon licences (see `THIRD_PARTY_NOTICES.md`) |
| `DEBIAN/md5sums` | checksums of the installed files |
| `/usr/share/icons/hicolor/<N>x<N>/apps/impro.png`, `scalable/apps/impro.svg` | 16 to 512 |
| `/usr/share/doc/impro/` | `copyright`, `changelog.gz`, `README.md.gz`, `THIRD_PARTY_NOTICES.md` |
| `/usr/share/man/man1/impro.1.gz` | from `packaging/debian/impro.1` |

All files are `root:root`, data 0644, directories 0755, xz-compressed, no maintainer
scripts. Control data comes from `packaging/debian/control.in`; the licence file is
`packaging/debian/copyright` (DEP-5).

### Depends and Recommends

`Depends` is derived from the binary's direct `NEEDED` entries (not the transitive
`ldd` closure): each soname is resolved with `ldd`, mapped with `dpkg -S`, and the
`t64` renames use an explicit table with `new | old` alternatives (for example
`libgtk-3-0t64 | libgtk-3-0`). GTK, GLib, ATK, Pango, Cairo, gdk-pixbuf, WebKitGTK
4.1, JavaScriptCore, VTE 2.91 and libgcc/libc are covered that way. Four packages are
added because they are needed at run time but not linked: `librsvg2-common`,
`adwaita-icon-theme`, `gsettings-desktop-schemas`, `shared-mime-info`.
`Recommends: git`. No version constraints are written, deliberately looser than
`dpkg-shlibdeps` (whose constraints would exclude Debian 12).

### Reproducibility

The archive is deterministic: `SOURCE_DATE_EPOCH` (default: HEAD commit time) is the mtime of all files. Two builds of the same binary gave the same SHA-256
when checked locally.

### Checks

No workflow builds or tests the package; the one that did, `package-linux.yml`, was
removed. Check a new package by hand in the Ubuntu VM: inspect it, run
`lintian --fail-on error`, install it, check the installed files, smoke-test
`/usr/bin/impro`, remove the package and make sure that no file remains. Lintian
findings may still need fixes in `packaging/debian/*`. Debian 12 and 13 are covered by
the alternative package names only.

## Windows

### Layout of the bundle (`packaging/windows/bundle.py`)

`bundle.py` (standard library only) builds one self-contained tree from the release
`impro.exe` and the MSYS2 UCRT64 prefix: the DLL import closure (resolved with
`objdump`; Windows system DLLs are never bundled), compiled GLib schemas, gdk-pixbuf
loaders with a `loaders.cache` using bundle-relative paths, icons, licences and
`bundle-manifest.txt` (sha256, size, path; a size guard fails an unexpectedly large
bundle).

```
impro.exe  *.dll
share/glib-2.0/schemas/gschemas.compiled
lib/gdk-pixbuf-2.0/2.10.0/loaders/*.dll  loaders.cache
share/icons/{Adwaita,hicolor}
licenses/  LICENSE  THIRD_PARTY_NOTICES.md  bundle-manifest.txt
```

The exe and DLLs are flat because GLib and GTK derive their prefix from the directory
of their own DLL, so no environment variables or wrapper are needed. Extra files go
next to the exe with `--extra`: `impro.exe` needs `WebView2Loader.dll` there, found by
`scripts/package/windows/find-webview2-loader.sh`.

### Installer, zip, checksums

| Step | Tool |
| --- | --- |
| Bundle | `scripts/package/windows/bundle.sh` (bundle, `imports-report.txt`, manifest) |
| Installer | `packaging/windows/impro.iss`, compiled by `scripts/package/windows/build-installer.ps1` (Inno Setup 6 or 7) |
| Portable zip | `scripts/package/windows/make-portable-zip.sh` |
| Checksums | `scripts/package/windows/write-checksums.sh` (`SHA256SUMS.txt`) |

`impro.iss` installs per user (`PrivilegesRequired=lowest`, overridable in the dialog)
and defines the tasks `desktopicon` (off by default), `contextmenu`, `filecontextmenu`
and `addtopath` (on by default). It also registers the Start Menu shortcut (working
directory: the user profile; AppUserModelID `dev.impro.impro`), an App Paths entry and
the "Open with" list entry. The full table is in `packaging/windows/README.md`.
File names: `impro-<version>-x64-setup.exe`, `impro-<version>-x64-portable.zip` and
`SHA256SUMS.txt`. The 1.0.0-rc2 release has the installer and its checksum only.

### Smoke test

`packaging/windows/smoke.ps1` installs the setup executable silently, checks the
installed tree and registry keys, launches `impro.exe` twice (cold and warm) with
`IMPRO_QA_SCREENSHOT` and `IMPRO_QA_TIMING`, fails on a blank screenshot (decode-based
pixel check), uninstalls and checks nothing is left; then the same for the portable
zip. Helper scripts and their tests are listed in `packaging/windows/README.md`.

No workflow runs it any more. It was written for a throwaway runner with PowerShell 7:
in installer mode it stops every running impro and puts a marker file into the real
`%APPDATA%\impro`, so do not run it unchanged on a machine where you use impro.

### Temporary stand-in jobs

The removed `windows.yml` also had the jobs `package-standin` and `smoke-standin`, which
packaged a small GTK example (`crates/impro-ui/examples/packaging_standin.rs`) as
`impro.exe`, to separate packaging problems from application problems. The real binary
packages now, so what is left of the stand-in can go too:

- `crates/impro-ui/examples/packaging_standin.rs`;
- the startup lab (`packaging/windows/startup-lab.ps1`), which was also temporary;
- their sections in `packaging/windows/README.md` and `reports/windows/win-ci.md`;
- the checks that read them in `test_iss.py` and `test_window_probe.py`.

`--exe-name`, the shared scripts and `-RequireFiles` stay.

### Building a package locally

On Windows, in an MSYS2 UCRT64 shell. The packages, once:

```sh
pacman -S --needed zip mingw-w64-ucrt-x86_64-{gcc,pkgconf,rust,gtk3,gdk-pixbuf2,librsvg,adwaita-icon-theme,shared-mime-info,python}
```

Build impro and bundle it with the GTK runtime. `impro.exe` does not start without
`WebView2Loader.dll`, so pass it along:

```sh
cargo build --release --locked -p impro
loader=$(scripts/package/windows/find-webview2-loader.sh target/release/build)
scripts/package/windows/bundle.sh target/release/impro.exe impro.exe dist/impro dist/out "$loader"
```

Then make the installer from PowerShell, in the repository root, with Inno Setup 6 or 7
installed:

```powershell
scripts\package\windows\build-installer.ps1 -Version <version> -BundleDir dist\impro -OutDir dist\out
```

Back in the MSYS2 shell, `make-portable-zip.sh dist/impro <version> dist/out` makes the
portable zip and `write-checksums.sh dist/out <version>` the checksums of both files. For
an installer without the zip, write `SHA256SUMS.txt` with `sha256sum`.

The 1.0.0-rc2 installer was built with these steps on Windows 11 (build 26300) with Rust
1.100.0 and GTK 3.24.52 from MSYS2, Inno Setup 7.1.1 and Windows PowerShell 5.1. The
portable zip has not been built this way yet.

Unit tests that run on Linux: `python3 -m unittest discover -s packaging/windows -p 'test_*.py' -v`.
