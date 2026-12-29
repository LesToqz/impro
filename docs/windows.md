# impro on Windows

impro builds and runs on Windows with the same GTK 3 code base as on Linux. The
Windows build targets `x86_64-pc-windows-gnu` with GTK 3 from MSYS2 UCRT64. The
content of the window (themes, layout, start page, command-line paths) is shared with
Linux; the window frame, installer and system integration are Windows-specific, and
the Linux window frame is unchanged.

**Status:** the 1.0.0-rc2 installer and the application it installs were tested in a
Windows 11 virtual machine (build 26300): the wizard and a silent install for the current
user, everything the installer registers, opening a folder, a terminal, the Git graph,
installing again over it, and the uninstall. 1.0.0-rc3 was installed over it in the same machine,
and its update icon, a terminal and the Git graph were tried in the packaged application. The
program packaged in 1.0.0 was tried there as well, but not its installer. No workflow builds or
tests impro on Windows.

Much of this page was written earlier, against a GitHub Actions workflow that has since
been removed. It built, installed and launched the application on Windows Server 2025
(build 26100) and read the real window back. That run confirmed a native captioned,
resizable frame (caption, system menu, minimise and maximise boxes), the caption
`<folder> - impro`, a caption colour equal to the docked bar's colour at the sampled
points, rounded corners (impro asks for square ones since), and a light theme chosen on
first run because the runner used Windows' light mode. Items marked *not yet verified*
below were confirmed by neither.
A development build (not the installed package) has also been run on a Windows 11 PC
(build 26300, 2560 x 1440 at 150 percent): the display scaling, fonts and Windows PowerShell
behaviour described under [Behaviour as a Windows application](#behaviour-as-a-windows-application)
were checked there, and `crates/impro-terminal/tests/windows_powershell.rs` runs a real Windows
PowerShell in a terminal pane.

## Supported systems

Windows 10 version 1809 or newer, and Windows 11, 64-bit x86 only. Arm64 and 32-bit
Windows are not built.

## Packages

| File | Contents |
| --- | --- |
| `impro-<version>-x64-setup.exe` | Inno Setup installer. Per-user by default; no administrator rights needed. |
| `impro-<version>-x64-portable.zip` | The same tree without installer: unzip anywhere and run `impro.exe`. |
| `SHA256SUMS.txt` | SHA-256 of the packages. |

Both contain `impro.exe`, the GTK/GLib/Pango/Cairo DLLs it imports, GLib schemas,
gdk-pixbuf loaders, the Adwaita and hicolor icons, `WebView2Loader.dll`, the licences
and `bundle-manifest.txt`. The layout and the reason it is flat are in
[docs/packaging.md](packaging.md), with the steps to build the packages by hand. The
1.0.0 release has the installer and its checksum, not the portable zip.

## Requirements

| Feature | Needs | Without it |
| --- | --- | --- |
| Git graph, commit pages, explorer Git status | Git for Windows (found on `PATH`) | Git features are unavailable; the editor, notes, graph view and terminal work. |
| Git graph and commit pages (rendering) | Microsoft Edge WebView2 Evergreen runtime (preinstalled on Windows 11 and current Windows 10) | The pages show a notice instead; everything else works. |
| Terminal docks | One of PowerShell 7, Windows PowerShell or `cmd.exe` | A shell is chosen in that order unless one is configured in the settings. |

## Install, uninstall, portable use

- **Install:** run the setup executable. It installs for the current user (the
  dialog on the first page can switch to all users) and adds a Start Menu entry.
  Silent install with the default tasks:
  `impro-<version>-x64-setup.exe /CURRENTUSER /VERYSILENT`. Add the desktop icon on
  top of the defaults with `/MERGETASKS=desktopicon`; `/TASKS=...` instead selects
  exactly the tasks it lists.
- **Tasks:**

  | Task | Default | Effect |
  | --- | --- | --- |
  | `desktopicon` | off | Desktop shortcut |
  | `contextmenu` | on | "Open folder in impro" on folders and folder backgrounds in Explorer |
  | `filecontextmenu` | on | "Open with impro" on every file in Explorer |
  | `addtopath` | on | Adds the install directory to the `PATH` (user, or system for an all-users install) |

- **Always registered:** the Start Menu shortcut, which starts in your user profile
  folder and carries the taskbar identity `dev.impro.impro`; an App Paths entry, so
  `Win+R`, then `impro` works without a `PATH` entry; and impro in the "Open with"
  list for common text and source files. impro never becomes the default program for
  any file type.
- **Update:** click the update icon beside the minimise button ([manual](MANUAL.md#updates)), or
  run a newer installer over the installed version. Both keep your settings and the tasks chosen
  before. Versions up to 1.0.0-rc2 have no such icon: install the next one over them by hand once.
  The icon's downloads are in `%LOCALAPPDATA%\impro\updates`; the daily look removes an installer
  once its version runs. A portable copy is not replaced: the installer installs impro beside it.
- **Uninstall:** Settings, Apps, or `unins000.exe` in the install directory. The
  uninstaller removes the files, shortcuts, registry entries above and the `PATH` entry.
  Settings and recent folders under `%APPDATA%\impro`, and downloads and caches under
  `%LOCALAPPDATA%\impro`, are not touched.
- **Portable:** unzip and run `impro.exe [path ...]`. Settings are stored per user as described under Settings; the font cache is
  created by the GTK stack.

## Behaviour as a Windows application

- **Window frame.** The main window keeps the native Windows frame (resize borders,
  shadow, snapping, the system menu on `Alt+Space` or a right click on
  the bar) but not its caption: `crates/impro/src/win` subclasses the window, gives the
  caption's rows to the client area (`WM_NCCALCSIZE`) and answers `WM_NCHITTEST` so that
  impro's bar acts as the caption. That bar holds the File/View/Notes menus, the update icon and
  impro's own minimise, maximise/restore and close buttons; its empty part moves the window,
  a double click maximises it, and its top edge resizes it as the native caption's did.
  Windows 11's Snap Layouts pop-up on the maximise button is not offered (Win+Z still
  works). The window title, shown in the taskbar, reads `<folder> - impro`. The Settings
  window is framed the same way; dialogs draw their own frame and bar.
- **Colours.** The frame follows the theme. On Windows 10 (1809 and newer) it is dark or
  light to match the theme's brightness. On Windows 11 (build 22000 and newer) the border
  colour is set to the theme's and the corners are square. Anything the running Windows
  does not support is skipped without an error.
- **Taskbar.** The process and the shortcuts share the AppUserModelID
  `dev.impro.impro`, so a pinned shortcut and the running window group together.
- **First run.** With no `settings.json` yet, impro starts in a light theme when
  Windows apps use the light mode and in `impro-dark` otherwise. A saved theme is
  never overridden. Windows' "animation effects" switch turns on Reduce motion unless
  you set it explicitly.
- **Starting.** Launched from the Start Menu or a desktop shortcut, impro reopens the
  last folder you used instead of its own install directory; see
  [Opening projects](../README.md#opening-projects). `impro.exe [path ...]` accepts
  folders and files, which is what the Explorer entries use. Files open in the window that
  is already there; a folder gets a window of its own.
- **Open Folder** is the system folder picker.
- **Display scaling.** The executable declares system DPI awareness, so Windows never
  stretches (and blurs) the window, and impro scales its own interface to the Windows display
  scale (Settings, System, Display, Scale). GTK 3 only scales whole windows in whole steps: at
  125, 150 or 175 percent it keeps the window at 1x and enlarges only text sized in points,
  which left the menus, headers, buttons and icons at their 100 percent size next to text half
  as large again. impro applies the same ratio (the font resolution divided by 96 dpi, 1.5 at
  150 percent) to every pixel length in its style sheets, to icon images, to the default window
  and sidebar size, to the start page and Settings layout, and to the graph controls panel (its
  width, switches and icon buttons; at a fixed 100 percent width the larger title ran under the
  panel's buttons). Interface glyphs (window buttons, explorer and tab icons)
  are drawn as vectors at the scaled size, so they need no icon theme. At 200 percent and above GDK
  scales the window itself and impro's own factor is 1. `IMPRO_UI_SCALE` overrides the factor
  (`1` turns it off). The factor is read once at startup.
- **Fonts.** The interface uses Segoe UI. Terminals and the editor use Cascadia Mono where it
  is installed and Consolas otherwise (Pango's generic `Monospace` is Courier New on Windows);
  notes use Segoe UI instead of Arial.
- **Terminal shells.** A shell starts in the plain spelling of the folder (`C:\Users\...`),
  never in the `\\?\C:\...` form Rust's `canonicalize` returns: Windows PowerShell showed its
  prompt as `PS Microsoft.PowerShell.Core\FileSystem::\\?\C:\...` there. Paths the application
  shows and stores use the plain form too, except paths longer than `MAX_PATH` or with names
  Win32 would reinterpret (`CON`, a trailing dot), which keep the prefix. Terminal tabs are
  named plainly after the shell, `PowerShell` (PowerShell 7 or Windows PowerShell) or
  `Command Prompt`, and numbered from the second pane on (`PowerShell 2`).
- **Programs in the terminals.** Before it quits, impro asks about programs that still run below a
  shell. Git's `bin\bash.exe` starts a second `bash.exe`, which counts as the shell. The programs
  that come with Git Bash itself, such as `less`, cut the tie to their shell, so impro does not
  see them.

The default window is 1200 x 790 pixels of client area. Windows only trims an oversized
window to a little more than the screen, so on a small or heavily scaled display it
would still reach under the taskbar or past the bottom edge. Right after the window is
first shown, impro therefore resizes it once to fit the usable area (taskbar excluded) of
the monitor it is on, allowing for the native frame and never going below 640 x 420; a
maximised window is left alone. On the former CI runner (1024 x 768, usable area 1024 x 720) the
window became 1000 x 664 client pixels and its visible frame sat inside the usable area,
with a normal first paint on every launch. `IMPRO_QA_TIMING=1` prints the decision
(`impro: fit: work_area=... current=... fitted=...`).

The smallest window is 640 x 420, and wider when more is open side by side: the sidebar, the
editor with the panes below it, and the right dock keep a usable width. It never needs more than
half of the usable area, so the window still fits when it is snapped to a side.

This is done after the first map, on purpose: a first attempt that changed the default
size and asked for the monitor while the window was being built left the first paint
blank on the runner. That was reverted and its cause was not found; the current approach
does not touch the initial layout.

Not yet verified: Windows 10 (the dark caption and its fallback attribute), Snap
Layouts and the system menu in use, taskbar grouping through the AppUserModelID (the
probe can only read the per-window property, which is empty by design), the caption icon
at each DPI scale, mixed-DPI monitors, and the system folder picker.

The installer is not code-signed. Windows SmartScreen may warn on first run
("More info", then "Run anyway"). Compare the file against `SHA256SUMS.txt` first.

## First launch

The first start after installing builds a font cache and is slower than later ones.
On the former CI runner (`windows-2025`) the measurements were roughly 4-9 s cold and
about 1 s warm. These are runner measurements, not a promise for other machines. The
`first-paint-ms` value can be printed with `IMPRO_QA_TIMING=1`. The experiment
that investigated the one-time cost there is described in
[packaging/windows/README.md](../packaging/windows/README.md#startup-lab); the
cause is not confirmed in this documentation.

## Settings

`%APPDATA%\impro\settings.json` (the roaming profile; the fallback is
`%USERPROFILE%\AppData\Roaming`). On Linux the file is under `XDG_CONFIG_HOME` or
`~/.config`. The format is identical. The last folder, the recent folders and what the last look
for updates found are in `state.json` next to it.

## Where the Windows-specific code lives

| Part | Location |
| --- | --- |
| Native window frame (caption removal and hit-testing, DWM colours, taskbar identity, first-run theme and reduce-motion from the system) | `crates/impro/src/win` (pure decisions in `policy.rs`, OS calls in `sys.rs` and `frame.rs`), docked bar in `crates/impro-chrome/src/titlebar.rs` |
| Launch resolution, recent folders, start page | `crates/impro/src/launch.rs`, `crates/impro/src/welcome.rs` |
| ConPTY terminal (pseudo console plus a terminal emulator and GTK widget) | `crates/impro-vte/src/windows`, `crates/impro-vte/src/emu` |
| WebView2 Git pages | `crates/impro-gitviews/src/gitviews_windows.rs` (navigation policy `windows_policy.rs`, diagnostics `windows_diag.rs`) |
| Updates: HTTPS through WinHTTP, starting the installer, opening the browser | `crates/impro-update/src/platform/windows.rs` |
| Popup of the update icon above the WebView2 pages, which are native child windows | `OverlayHost::show_popup` in `crates/impro-chrome/src/overlay.rs` |
| Executable resources (icon, version info, manifest) | `crates/impro/build.rs`, `crates/impro/windows/` |
| Platform directories, plain-path `canonicalize`, default font families, process spawning, executable lookup | `crates/impro-core/src/{platform,process,exec}.rs` |
| Display scaling (style sheet pixels, icon images, sizes in code) | `crates/impro-ui/src/scale.rs` |
| Bundling, installer, smoke tests | `packaging/windows`, `scripts/package/windows` |

See [Architecture](ARCHITECTURE.md#platform-backends) for the seams.

## Environment variables

| Variable | Effect |
| --- | --- |
| `IMPRO_GIT_PAGES=notice` | Do not create a WebView2 host; show the notice page instead. |
| `IMPRO_GIT_DEVTOOLS` | Controls WebView2 developer tools for the Git pages (see `crates/impro-gitviews/src/windows_policy.rs` for accepted values). |
| `IMPRO_GIT_DEBUG=1` | Print Git page diagnostics and one stderr line per failed git invocation. |
| `IMPRO_GIT_DIAG=1` | Echo the Git page diagnostics timeline to stderr (also used by the test harness). |
| `IMPRO_QA_TIMING=1` | Print startup phases and `first-paint-ms` (with the screenshot helper). |
| `IMPRO_QA_SCREENSHOT=path.png` | Capture the first complete paint to a PNG and exit. |
| `IMPRO_UPDATE_VERSION=1.0.0-rc1` | Debug builds only: the version the updater takes for the running one, to try an update with the releases on GitHub. |
| `IMPRO_UI_SCALE` | Interface scale factor, 0.5 to 4 (`1` turns impro's own scaling off). Default: the Windows display scale. With `IMPRO_QA_TIMING=1` the chosen factor is printed (`impro: ui-scale=...`). |

`impro.exe` is a GUI-subsystem program; it re-attaches to the parent console for
`--help`, `--version` and usage errors, so the output appears in `cmd` and PowerShell.

## Known limitations

- The installer and `impro.exe` are unsigned.
- The fit to the screen (see above) was verified on a 1024 x 768 runner only. Windows
  placed on a second monitor, mixed-DPI setups and unusual taskbar positions have not
  been tried. The size is remembered between launches, the position is not.
- Several shortcuts use Ctrl+Alt (local graph Ctrl+Shift+Alt+G, Git graph Ctrl+Alt+H, the
  right dock Ctrl+Alt+`). On keyboard layouts where AltGr produces characters,
  Windows reports AltGr as Ctrl+Alt, so these can collide with typing. They have not
  been audited for this yet.
- Display scaling covers impro's style sheets, icon images and the sizes listed above. Parts
  drawn by GTK's built-in theme keep their 100 percent size: the icon inside entries (the
  search field), tree expander arrows, check and radio marks. The project graph canvas is not
  scaled (it has its own zoom). A window moved to a monitor with a different scale is stretched
  by Windows, as for any system-aware application; the scale is fixed at startup.
- The "terminal below" toggle shows a `▭` glyph instead of an icon: `panel-bottom-symbolic` is
  not part of the Adwaita theme that is bundled on Windows.
- `IMPRO_QA_SCREENSHOT` captures a blank image when a file is opened from the command line
  (`gtk_widget_draw: assertion '!widget->priv->alloc_needed' failed`); without a file argument
  it works.
- No primary-selection clipboard: `copy_primary` and `paste_primary` in the terminal
  are no-ops on Windows. The normal clipboard works.
- Windows behaviour has been checked mainly in a Windows 11 virtual machine, through the
  former CI workflow and by cross type-checking from Linux. Not yet verified: mixed-DPI
  monitor moves, non-ASCII, UNC and long paths, and symlink or junction saves.
- Several test targets are Linux-only (XTest divider dragging, FIFO and symlink
  tests, POSIX CPU-timer performance examples, WebKitGTK QA hosts). No workflow runs the
  others on Windows: run them by hand in the Windows virtual machine.
- The GUI test harness needs an interactive desktop. The former CI runner had none, so
  GTK did not start and most GUI test targets failed there.
- Dependency policy (`deny.toml`) is checked for the Linux target only.

## Troubleshooting

| Symptom | Likely cause and fix |
| --- | --- |
| SmartScreen warning | The installer is unsigned. Verify `SHA256SUMS.txt`, then "Run anyway". |
| Git pages show a notice | WebView2 runtime missing or failed to start. Install the Evergreen runtime, or check the reason with `IMPRO_GIT_DEBUG=1` run from a console. |
| Notice appears although WebView2 is installed | `IMPRO_GIT_PAGES=notice` is set in the environment. |
| Git graph empty or git features unavailable | Install Git for Windows and restart impro so it sees the new `PATH`. |
| Terminal opens the wrong shell | Set the shell in the settings, otherwise the order is PowerShell 7, Windows PowerShell, `cmd.exe`. |
| The update icon says that GitHub did not answer | No internet connection, or a proxy or firewall blocks `api.github.com`. impro uses the Windows proxy settings. Try again, or download the installer from the [releases](https://github.com/LesToqz/impro/releases). |
| "Windows could not start the installer" | Smart App Control and similar policies block unsigned installers. The installer is in `%LOCALAPPDATA%\impro\updates`. |
| Slow first start | One-time font cache; later starts are faster (see First launch). |
| impro opens the wrong folder from a shortcut | A shortcut that starts in your user profile, the install directory or the Windows directory reopens the last folder you used. Start `impro.exe C:\path\to\folder` (or use "Open folder in impro") to choose a folder explicitly. |
| "Open with impro" does nothing | Needs the build that accepts file arguments (`impro [path ...]`); older builds reject a file path and exit with status 2. |
| `impro` not found in a console | The `addtopath` task was not selected; open a new console after enabling it, or use the full path. |
| Nothing printed by `impro --version` in a script | Output is attached to the parent console; when redirecting, check both streams. Not yet verified on all shells. |
