# Impro manual

How to use Impro, feature by feature. Building, tests and the project layout are in
[DEVELOPMENT.md](DEVELOPMENT.md); Windows specifics are in [windows.md](windows.md).

## Opening projects

`impro [path ...]` takes folders and files. A folder is the project root (with
several, the first wins); files open in the editor in argument order, and with no
folder the first file's parent is the root. `file://` URIs are accepted, so a
desktop entry can pass `%F` or `%U`.

While impro runs, a launch that names only files opens them in its window (the one used last), and
its project stays as it is. A launch that names a folder opens its own window. A plain `impro`
focuses the running window on Linux and opens another one on Windows.

With no path, impro opens the current directory, except when the launch is
*ambient*, meaning nobody chose that directory. Then it reopens the last folder
you used (falling back to your home directory, or Documents on Windows):

| Platform | The working directory is ambient when it is |
| --- | --- |
| Windows | inside impro's install directory, inside the Windows directory, or your user profile (what a Start Menu or desktop shortcut starts in) |
| Linux | `$HOME` (what a desktop launcher starts in) |

Any other directory, such as a terminal inside a project, is used as is. The last
folder and the ten most recent folders are kept in `state.json` next to
`settings.json`.

impro comes back as you left it: the size of the window and, for each of the recent
folders, the open files, the docks with their panes and the explorer. Terminals start
anew. This is written to `state.json` too, a moment after a change and when the window
closes. A launch that names files opens only those and leaves what is remembered alone.
Text you have not saved is not kept; impro asks about it before it closes.

With no file open, the editor shows a start page with Open Folder,
Quick Switcher, Command Palette, New Note and Settings (each with its shortcut) and
the recent folders; **File → Open Recent** lists the same folders. Open Folder uses
the system folder picker.

On Linux, runtime requires GTK3 and VTE 2.91 (native VTE version 0.72 or newer).
WebKit2GTK 4.1 supplies the Git pages: no WebKit process starts until a Git graph
or commit page opens. The binary links the WebKit library, so the library must
be installed even when those pages are unused; the lazy boundary is page/process
creation, not availability of the shared library. The native project graph needs
no WebKit process. Git must be available for repository features; shells run locally.

Install the desktop launcher, executable and icon for your user with:

```sh
bash packaging/install.sh
bash packaging/install.sh --uninstall
```

Installation builds release and copies these files under `~/.local`: `bin/impro`,
`share/applications/impro.desktop`, `share/metainfo/dev.impro.impro.metainfo.xml`,
`share/icons/hicolor/scalable/apps/impro.svg` and
`share/icons/hicolor/<N>x<N>/apps/impro.png` (N = 16, 24, 32, 48, 64, 128, 256, 512).
It then refreshes the desktop database and icon cache when those tools exist, so impro
appears in software centres and in "Open With" for common text and source files (it is
never made anyone's default application).
Ensure `~/.local/bin` is on PATH. Uninstall removes those files, preserves settings
and documents, and can be repeated. Installation also supports a prebuilt binary:

```sh
IMPRO_INSTALL_BINARY="$PWD/target/release/impro" bash packaging/install.sh
```

`HOME` selects the user installation root, including for uninstall. No elevated
privileges, prefix option or staging-directory variable are needed for isolation.

## Layout and editing

impro is drawn as flat boxes: square corners, thin dividing lines and one adjustable accent
colour, without shadows. Hover and selection feedback is instant, and motion is used only
where something moves (sliding toggles, notices, terminal panes).

One top bar holds the File, View and Notes menus on the left, and the update icon
([Updates](#updates)) beside impro's own minimise, maximise and close buttons on the right;
nothing else. Drag its empty part to move the
window and double-click it to maximise. On Windows this bar takes the place of the native
title bar, while the window keeps its native borders, shadow, snapping and system menu
(Alt+Space). The Settings window and the dialogs have the same bar, with their name in it.
Settings are under File → Settings… (Ctrl+,); the docks are toggled from the
View menu (Terminal Below, Ctrl+`; Terminal on Right, Ctrl+Alt+`; Toggle Explorer Sidebar,
Ctrl+B). The explorer sidebar starts 300 px wide.

Only the editor shows scrollbars: square lanes beside the text and along its bottom edge.
The explorer, terminals and every other pane scroll with the wheel, the touchpad and the
keyboard, without a scrollbar.
In the editor, the explorer, search results and the settings the wheel glides: a notch moves as many
lines as in other programs (three, unless you changed that in Windows), and a turning wheel makes one
even movement. *Reduce motion* turns the gliding off.

The explorer's header names the project folder (in its Git colour) and ends with a search
button that puts the search box in the header's place. The explorer has a collapsible Notes
section below the file tree, with a draggable divider; Notes → Show notes and Hide notes open
and close it, and the tree stays visible above it. New File, New Folder and Refresh are in the
tree's context menu.
The file tree is laid out like Zed's project panel: full-width rows indented 20 px per
level, a closed or open folder glyph instead of a disclosure triangle, a file-type glyph
before each name, indent guides (the one of the selected entry's folder brighter), and a
border around the selected row while the tree has the keyboard focus. While you scroll into
a folder, the folders holding the first visible row stay pinned at the top; click one to
scroll back to it. A single click on a folder expands or collapses it; a single click on a
file opens it in a preview tab (italic title) and leaves the keyboard in the tree. The next
preview replaces that tab until you edit the file, double-click its tab or double-click the
file in the tree, which opens it for editing.
The explorer supports searching (see Search in Files), creating
files/folders, renaming, deleting and refreshing. The box that asks for the name of a new file
says in which folder it will be, and the new file opens at once. Renames retarget open files;
deletions mark affected tabs deleted.
On Windows, names with `\ / : * ? " < > |`, names that end with a dot or a space, and device
names such as `con` are refused, with the reason. The same goes for notes.
File → Open Folder and the recent folders go to another project: impro asks about unsaved
files, closes the files of this one and brings back those that were open in the other one.
Terminals that only wait for a command start again in the new folder. One in which a program
runs stays as it is. The system's folder picker can take seconds to appear for the first time;
a notice says that it is on its way. Deletion is permanent by default; Settings →
File explorer can move deleted items to the system trash instead.

Git colours in the explorer mark untracked and staged new files green, modified
and renamed files orange, and conflicts red. Folders inherit their strongest
descendant status, including while collapsed.
Decorations follow the theme and refresh after saves, file operations and window focus. After a
change of tabs they do so only if they are more than half a minute old.

The editor has tabs, line numbers, current-line and matching-bracket highlights,
undo/redo, indentation, comments and zoom via Ctrl+Plus/Minus or Ctrl+wheel;
Ctrl+0 resets to the editor text size chosen in Settings (11 pt by default).
Undo takes back typed text word by word and shows where it did so. Ctrl+/ makes the selected
lines comments and back, in the way of the language: `#`, `//`, `--` and so on, and around the
line in CSS (`/* */`), HTML and Markdown (`<!-- -->`). In a file without comments, such as JSON, or
of a kind that impro does not know, a notice says so.
Ctrl+F opens the in-file find bar (case-insensitive). It marks every match and says how many there
are and which one you are at. Enter or F3 goes to the next match, Shift+Enter or Shift+F3 to the
one before; F3 also works in the text, and after the bar is closed. The bar comes back when there is
nothing to find.
Unsaved files prompt on close/quit. Quitting also asks when a program, such as a server or a build,
still runs in a terminal, and names it.
Tab and Shift+Tab move the selected lines to the right and left and keep them selected.
An opening quote or bracket gets its closing partner where there is room for it, so not in
front of a word and not for an apostrophe. Backspace between the two removes both.

**Files that other programs change:** impro compares open files with the disk when its window
gets the focus, when you switch to a tab, at the first edit, and when something changes the
file on screen, such as a command in the terminal. A file without unsaved changes shows the
new text at once, and Undo goes back to the old one. A file with unsaved changes keeps them,
and a bar below the editor offers **Reload** (show the version on disk) and **Keep mine**.
A file that another program removed is marked "(deleted)"; saving it writes it again.

The tab strip follows Zed's: tabs as wide as their title on a 32 px bar, the active tab in
the editor colour and open towards the text, edges between the tabs, muted titles on the
inactive ones, a dot before the title while a file has unsaved changes, and a close button
that shows while the pointer is over a tab. When the tabs need more room than there is, arrows
appear beside them; these and the wheel move the strip and leave the open file open. Drag a tab to
put it elsewhere. A right click on a tab offers Close, Close Others, Close Tabs to the Right,
Close All and Copy Path.
A Markdown tab of a project file switches between preview and code with the eye and `</>` buttons
at its top right, and both show the same place of the file.
Syntax highlighting detects filenames and shebangs: examples include Python,
JavaScript/TypeScript/JSX/TSX, HTML/XML, CSS, JSON, YAML, TOML, shell, C/C++, Rust,
Go, Java, SQL, Markdown, Dockerfile and Makefile through syntect.
Highlighting is skipped above 1.5 MB and for lines longer than 2,000 characters.

**Encodings and line ends:** the editor opens text files up to 5 MB. It knows UTF-8, UTF-16 with a
byte order mark and, for files that are neither, Windows-1252 (the usual one of older Western
files). A file is saved the way it was: in its encoding, with or without its byte order mark, and
with its line ends. Where a file mixes Windows and Unix line ends, each line keeps its own. If
you type a letter that the encoding of the file lacks, impro asks before it saves the file as
UTF-8.

## Graph view

Graph view draws the project's notes and source files as an interactive network.
Open it from either dock's **+ → Graph view** chooser, **View → Graph view**,
**Ctrl+Shift+G** (or Ctrl+Alt+G, which some other programs take for themselves), or the
command palette's **Graph view: Open graph view** command.
The menu/shortcut/palette reuse the graph in the right dock. Each dock supports
one graph alongside terminals; pane focus, fullscreen and dock toggling also work
with graph panes. Ctrl+P/Ctrl+O, Ctrl+Shift+P and Ctrl+, remain available while the
graph has focus.

The index understands wikilinks, aliases, heading/block link targets, embeds,
relative Markdown links, inline/frontmatter tags, referenced attachments,
unresolved targets and supported code imports. Heading/block targets connect to
the containing file. Click a file node to open it in the editor or a tag to search
files. A click on an unresolved node offers to create that note in the project root;
nothing is created before you say so. The context menu opens the file in the preview
tab or in a tab of its own, reveals it in the explorer and copies its path.

Notes are shown by their title, other files by their full name.

The controls panel has **Filters / Groups / Display / Forces** sections. Filters
remove non-matching nodes, also the missing ones; **Hide missing targets** hides all
unresolved targets.
Tags and attachments start hidden, orphans and source files start visible.
Groups use the first matching non-empty query. Display adjusts labels, node/line
sizes and arrows; Forces adjusts attraction, repulsion and link distance.
Panel state, zoom, groups and graph preferences persist in the `graph` object
of the settings file. The graph follows the current theme, accent and Reduce motion
setting, and the active editor file is highlighted. Saved files, unsaved note/code
edits (after 400 ms), explorer operations and Open Folder update the graph live.

**View → Local graph**, **Ctrl+Shift+Alt+G**, or **Graph view: Open local graph**
shows the active file and its neighbors one link away. It follows editor tab
changes; the panel adjusts depth and incoming/outgoing links. Open Graph view
again to return to the global graph. The palette also provides
**Graph view: Rebuild graph** and **Graph view: Reset camera**. Reset camera
recentres at zoom 1 and restarts the layout.

The graph is a native GTK DrawingArea with software rasterised connections,
cached Cairo surfaces and Pango labels. Indexing and graph building run on workers;
the frame clock stops when settled and pauses while hidden. The view caps large
graphs at 3,000 nodes and reports truncation. Note-only mode is also available.
The app's Local graph command starts at one hop; the panel supports depths 1–6
and the engine's default preference is two hops.

Drag the background to pan, drag nodes to move them, and scroll to zoom around
the pointer. The toolbar offers fitting, reset and **Replay project history**:
files appear in timestamp order followed by their outgoing references.
See [Graph view](graph-view.md) for indexing, queries, controls and persistence.
Group drag-reordering, touch pinch and hover document previews are not provided.

## Git graph

Git graph draws the repository's history with Horizontal / Vertical view icons to switch the timeline direction. Open it from
either dock's **+ → Git graph** chooser, **View → Git graph**, **Ctrl+Alt+H**,
or **Git graph: Open git graph** in the command palette. The menu, shortcut and
palette focus an existing Git graph, or open one below the editor (on the right
if the bottom dock is full). Each dock permits one Git graph
alongside Graph view and terminals. The shortcut also works from a terminal.
Next to several terminals a graph gets the room of two. Where it is still narrow, its buttons
stand in a strip above it.

The default branch has a main line, with coloured branch lanes and labels,
merge callouts, a HEAD pointer, tag and remote chips, and a dashed tail showing
the number of uncommitted changes. Tags stand at their commit; one that finds no room there
has a line to it, and where many commits are crowded together some show only in the box of
their commit. Deleted branch names are inferred from merge
messages when possible. Hover a commit dot for its hash, message, tags and time;
click it to open a read-only commit tab at the right end of the editor tabs.
Opening the same commit again selects its tab. Parent chips open more commit
tabs; file names open the working-tree file when it still exists. The active
commit tab is selected in every Git graph, and tabs can outlive their graph pane.

Drag to pan, scroll to zoom (horizontal scrolling pans), and use the toolbar's
**Fit**, **HEAD**, **Refresh**, **Tags** and **Remote** controls. Arrow keys move
between commits and lanes, **Home/End** go to the oldest commit/HEAD, **Enter**
opens the focused commit, and **Esc** dismisses its tooltip. The palette also
provides **Git graph: Refresh**, **Git graph: Jump to HEAD**, and
**Git graph: Close commit tabs**. Commit tabs have file collapse/expand, unified
and split diff controls, syntax colours, and expandable hidden context. A commit with more than 40
files or 4,000 lines shows the list of its files at first, and the lines of a file when you open it.

Repository monitors refresh history after Git changes; returning focus to the
window also refreshes it. Refresh preserves open commit tabs. Open Folder closes
the old repository's commit tabs and updates the graph. Both pages follow the
current theme, accent, fonts and Reduce motion setting; hidden graphs pause.

History defaults to 1,500 commits (configurable from 100 to 10,000). All Git operations are read-only and local:
there is no network access, fetch, checkout, staging or commit creation. A plain
folder or repository without commits shows a friendly empty state. The Git graph and commit pages use WebKit2GTK 4.1 and share a lazily created
web process. Closing the final page shuts down that process.

## Search in Files

The search box takes the place of the explorer's header. Press **Ctrl+Shift+F** (or
View → Search in Files, or the header's search button) to show and focus it: this shows the
explorer if it is hidden and leaves terminal fullscreen first. **Esc**, or a click on the
magnifier before the text, clears the box and brings the header back. If the editor has
a non-empty, single-line selection of at most 200 characters, it is copied into the
box and searched at once; otherwise the previous query stays, selected.

Typing replaces the file tree with results after a short pause; the search runs in
the background, so the UI stays responsive. Clearing the box or pressing **Esc**
restores the tree and returns focus to the active editor tab (or to the tree when
no tab is open). Enter searches immediately and moves to the results; Down moves
from the box to the results.

- **Current file first.** Matches in the file of the active editor tab are listed
  first (marked "current file"), then the other files in path order, then a
  **File names** group with files whose name contains the query. Switching tabs
  re-sorts the list.
- **Unsaved edits are searched**, not just the saved text on disk.
- **Click or Enter** on a result opens (or focuses) the file, selects the match,
  scrolls it to roughly the middle and focuses the editor. A Markdown tab showing
  the preview is switched to its source first. Clicking a file header collapses it.
- **Aa** toggles match case (off: case-insensitive); **.\*** toggles Rust regular
  expressions (an invalid pattern shows its error; empty matches are ignored). File
  name matching is always a plain, case-insensitive substring. Look-around and
  back-references are unsupported; use `\z` for end-of-input.
- **Limits.** At most 200 matches per file and 1000 in total (the search ends there, and the
  summary reads "Showing the first N results"). While files are still being read, the summary says
  "searching…". The text of files up to 5 MB is searched, in the
  encodings that the editor opens; the summary says how many larger ones were left out.
  Binary files (a NUL byte in the first 8 KB) are found by their name only, and symlinks
  are skipped. Previews of very long lines are cut to 200 characters around the match.
- **Ignored folders:** `.git .hg .svn __pycache__ node_modules .venv venv .mypy_cache
  .pytest_cache .tox .idea .ceo`. In a Git repository, everything that `.gitignore` names is
  skipped as well (build output, for example). Other hidden files are searched.
- Results follow File → Open Folder, and are re-run after refresh, rename, delete
  and create, so they never point at files that are gone. While the box or results
  have focus, the explorer's F2 / Delete / F5 / Ctrl+Shift+N do nothing to the tree.

## Quick Switcher and Command Palette

Both open as a box near the top of the window (no dimming; click outside or press
**Esc** to close, which returns focus to where it was). Type to filter with fuzzy
matching (matched letters are bold); **Up/Down** move, **Enter** chooses.

- **Quick Switcher** — **Ctrl+P** or **Ctrl+O** (File → Quick Switcher…). Lists the
  files of the open folder (what Search in Files ignores is skipped here too; hidden
  files follow *Show hidden files*; at most 20,000 files). With an empty query the
  recently active and open files come first. Enter opens the file in the editor.
- **Command Palette** — **Ctrl+Shift+P** (View → Command Palette…). Every File and
  View menu action plus Open settings, Show hotkeys, Next theme, Toggle Markdown
  preview, Check for updates and editor zoom in/out/reset, each with its shortcut.
  Recently run commands are listed first.

Ctrl+P, Ctrl+O and F1 are left to a focused terminal (readline, vim, mc and htop
use them); Ctrl+Shift+P works everywhere. Notices (small toasts at the top right)
appear only for things with no other feedback, such as a settings file that could
not be written; click one to dismiss it.

## Settings

File → Settings… or **Ctrl+,** opens the Settings window; **F1** opens it on the
Hotkeys page. It is non-modal: changes apply
immediately to open tabs, the explorer and both terminal docks, and are saved at
once. Search the left pane to filter settings across pages; Esc clears the search,
then closes the window.

Pages are Appearance, Editor, File explorer, Notes, Terminal, Graph view, Git graph,
Hotkeys and About. Each feature page begins with an Enable switch; switching it
off dims its remaining settings. Notes includes live Markdown preview, slash commands,
toolbar and sorting. Terminal includes a shell override and a per-dock pane limit
(default 6, range 1–8), counting terminals, graph and Git graph panes together.
Graph view includes display preferences; Git graph includes orientation, history
limits, branch visibility and timestamp formatting. About names the running version and
switches the daily look for a newer one ([Updates](#updates)).

| Key | Default | Values / bounds |
| --- | --- | --- |
| `theme` | `"impro-dark"` | theme id (default: impro Dark) |
| `terminal_font_size` | `11` | 7–32 |
| `editor_font_size` | `11` | 7–32 |
| `explorer_font_size` | `10` | 8–24 |
| `feature_explorer` | `true` | boolean |
| `feature_terminal` | `true` | boolean |
| `feature_graph` | `true` | boolean |
| `feature_gitgraph` | `true` | boolean |
| `feature_notes` | `true` | boolean |
| `explorer_git_colors` | `true` | boolean |
| `explorer_folders_first` | `true` | boolean |
| `explorer_compact` | `false` | boolean |
| `explorer_auto_fold` | `true` | boolean |
| `terminal_max_panes` | `6` | 1–8 |
| `terminal_shell` | `""` | name of a program on the PATH, or its path; empty = default shell |
| `terminal_copy_on_select` | `false` | boolean |
| `terminal_bell` | `false` | boolean |
| `graph_default_type` | `"global"` | `global`, `local`, `note` |
| `gitgraph_orientation` | `"horizontal"` | `horizontal`, `vertical` |
| `gitgraph_max_commits` | `1500` | 100–10000 |
| `gitgraph_show_remotes` | `true` | boolean |
| `gitgraph_show_tags` | `true` | boolean |
| `gitgraph_time_format` | `"relative"` | `relative`, `absolute` |
| `notes_slash_commands` | `true` | boolean |
| `notes_toolbar` | `true` | boolean |
| `notes_selection_toolbar` | `true` | boolean |
| `notes_sort` | `"name"` | `name`, `modified` |
| `notes_open_after_create` | `true` | boolean |
| `accent` | `null` | hex colour or null |
| `reduce_motion` | `false` | boolean |
| `ui_font` | `""` | font family; empty = default |
| `editor_font` | `""` | font family; empty = default |
| `line_numbers` | `true` | boolean |
| `highlight_line` | `true` | boolean |
| `md_live_preview` | `true` | boolean |
| `md_readable_width` | `true` | boolean |
| `indent_tabs` | `false` | boolean |
| `indent_width` | `4` | 2–8 |
| `auto_pair` | `true` | boolean |
| `show_hidden` | `true` | boolean |
| `confirm_delete` | `true` | boolean |
| `delete_mode` | `"permanent"` | `trash`, `permanent` |
| `terminal_cursor` | `"block"` | `block`, `ibeam`, `underline` |
| `terminal_blink` | `true` | boolean |
| `terminal_scrollback` | `10000` | 1000–100000 |
| `terminal_autostart` | `true` | boolean |
| `update_check` | `true` | boolean |

Graph display, forces, filters, groups and zoom are stored in the `graph` object;
see [Graph view](graph-view.md). The embedded defaults and validation rules
are in `crates/impro-core/src/{defaults,limits,choices}.json`.

Settings are stored as JSON in `~/.config/impro/settings.json`
(`$XDG_CONFIG_HOME/impro/settings.json` when set), written atomically with mode
0600; unknown keys are preserved. A missing, unreadable or invalid file falls back
to defaults; invalid values use their default and numbers are clamped. If the file
cannot be written, the change still applies for the session and an error notice
says so. Zooming with Ctrl+Plus/Minus/wheel is temporary: the saved size is what
Ctrl+0 returns to and what new sessions start with.

**Reduce motion** (or `IMPRO_REDUCE_MOTION=1`, or GTK's *enable animations* turned
off) makes toggles, notices and terminal pane changes instant, and the wheel jumps instead of
gliding.

## Updates

The icon beside the minimise button is for updates. While it shows two arrows in a circle, no
newer version is known: click it to look for one now. The box below it then says that you are
up to date, with the version you have, or offers the newer one. **What's new** opens the newest
version's page on GitHub in the browser, and **Try again** looks once more. A click on the icon,
on the cross or anywhere else in the window closes the box, and so does **Esc** unless a terminal
has the keyboard. From the keyboard, **Updates: Check for updates** in the Command Palette opens
it.

impro also looks by itself, at most once a day: shortly after it starts, and when you come back
to a window that stayed open. When there is a newer version, the icon turns into a download arrow
in the accent colour and stays so until that version is installed.

Either way impro asks GitHub (`api.github.com`). The question holds nothing about you or your
files; GitHub sees the internet address it comes from, as any website does. **Check for updates
daily** in Settings → About switches the daily look off; a click on the icon still works. Without
an internet connection the daily look says nothing and is made up for later; a click says that it
did not work. When impro last looked, and what it found, is kept in `state.json`.

To update on Windows, click the lit icon:

1. The box names the new version. **What's new** tells what is in it.
2. **Update now** downloads the installer (about 20 MB) and shows the progress; **Cancel** stops
   it. You can close the box and go on working: a notice says when the installer is there. It is
   kept only when its size and SHA-256 are the ones GitHub gives for the release.
3. Save your files and click **Start installer**.
4. When the installer is open, close impro and go on in the installer. Then open impro again. If
   you closed the installer before it was done, click the icon and start it again: it is not
   downloaded a second time.

Nothing is downloaded or installed until you say so. On Linux there is no installer to start: the
box opens the release's page, which says how to get the new version.

## Markdown live preview

Files ending in `.md` or `.markdown` open in one editable live preview: type directly into the document, with Markdown markers revealed on the caret's line. Headings, lists, clickable tasks, quotes, local images, links, highlighted code with Copy buttons, and pipe tables render around your edits; tables reveal their source when entered. Save, undo, find, and line/column positions use the exact Markdown source. Use **Ctrl+Shift+M**, the buttons at the top right, or **Markdown: Toggle source mode** in the command palette for plain source with line numbers. Readable width centres a 700 px column. Files larger than 1 MiB open in source mode.

A click on a link opens it. `[[note]]` finds the file by its name anywhere in the project (the nearest
one, if there are several), and `[[note#heading]]`, `[[#heading]]` or `[text](file.md#heading)` go to
the heading. When there is no such file, a notice says so.

In a table, the code button makes inline code of the selected text or of a new word, because a cell
cannot hold a block. Headings and lists do not fit into a table either, and a notice says so.

## Terminal docks

In a new project the bottom terminal dock is open, with side-by-side panes, and the
right dock is hidden; it stacks its panes vertically. Afterwards both are as you left
them. Terminals that open by themselves leave the keyboard to the editor. Both docks can be open together. Drag the
bottom divider to the very top or the right divider to the far left to collapse
the editor area. In a narrow window it is the right dock that gives way, not the editor. The more is
open side by side, the wider the smallest window is, up to half the screen.
Hiding a dock preserves its shells; showing an empty dock
starts a new shell.

- Drag between panes to resize them left/right in the bottom dock or up/down in
  the right dock; double-click a divider to restore equal sizes (a graph gets the room of two
  terminals). When a pane closes, the others share its room and keep their proportions.
- Drag over text to select it; double-click selects a word and triple-click a line. The
  selection has the colours of the theme, as in the editor.
- The wheel scrolls three lines per notch, and a touchpad as far as the fingers move.
- On Windows Ctrl+V pastes. PowerShell does that by itself, and full-screen programs such as
  editors get the key for their own use; Ctrl+Shift+V pastes everywhere.

Each terminal has its own header, labelled bash1…bash6 in order (or the selected
shell's name), with fullscreen and delete icons. The **+** in the dock's top-right
corner opens a chooser for a terminal, graph view or Git graph. Each dock allows
six panes by default, configurable from 1 to 8 in Settings → Terminal. All pane
kinds share this limit; adding a seventh shows **Cannot add (limit 6)**.
Adding/deleting terminals animates them;
closing the last hides the dock. Split inserts after the focused pane.
Right-click offers Copy, Paste, Select All, Clear, Split Terminal and Kill Terminal.

**Turning features off:** Settings lets you switch the file explorer, terminal,
graph view, Git graph and notes off independently. Changes apply immediately.
Disabling a pane feature closes its panes and stops its shells or web views;
re-enabling restores those panes. The chooser only offers enabled features.
Turning off the explorer also hides its notes and file search panels. Turning
off notes removes note insert toolbars while keeping open documents editable.

A header's fullscreen icon, or View → Toggle Terminal Fullscreen, fills the whole
window content area with that terminal, keeping the top bar visible. Toggle again
to restore the layout. The menu command uses the focused visible dock, otherwise
the bottom, otherwise the right; if both are hidden it opens the bottom dock.
Layout commands restore fullscreen first. Esc is intentionally not bound to
terminal fullscreen. Resizing is applied once a drag settles. Output already on
screen is not re-flowed, preventing duplicated prompts.

## Note commands

In live notes under `.impro/Notes`, type `/` at a line start or after a space to
open the command menu. Filter by typing, choose with arrows and Enter or Tab,
and dismiss with Esc. Commands include plain text, headings 1–3, bullet and
numbered lists, to-do lists, quotes, dividers, code and Mermaid blocks, tables,
links, today's ISO date, callouts, and images. A command is one undoable edit;
slash commands can be switched off in Notes settings.

## Themes

Pick a theme in Settings → Appearance for a live switch, or press **Ctrl+Alt+T**
(also a Command Palette entry) to cycle to the next one, wrapping after the last.
The accent colour setting recolours the accent of any theme.
Editor syntax, chrome, the explorer and both terminal docks change without restarting
shells; new tabs and terminals inherit the theme. The selection is saved in the
settings file described above. Fresh installs, and missing, invalid or unreadable
settings, use **impro Dark**; a theme you saved before is kept.

- **impro Dark** — blue-grey surfaces with a blue accent; the default.
- **impro Light** — the light counterpart: green-tinted paper with darker ink.
- **Dark+** — charcoal with familiar blue and purple syntax accents.
- **Light+** — white editor with blue and purple accents.
- **Monokai** — warm dark grey with bright pink, green and yellow syntax.
- **Dracula** — purple-grey with pastel pink, purple and green.
- **Solarized Dark** — deep teal with restrained Solarized accents.
- **Solarized Light** — cream with Solarized accents.
- **Nord** — cool blue-grey with icy blue accents.
- **One Dark** — charcoal-blue with muted colourful syntax.
- **GitHub Dark** — near-black with blue accents.
- **impro Midnight** — deep navy with cyan accents.
- **impro Ember** — warm brown with amber accents.
- **impro Paper** — warm paper with teal accents.

## Shortcuts

These are app bindings; GTK text editing and shell bindings also apply.

| Shortcut | Command / focus |
| --- | --- |
| Ctrl+S | Save current file; terminal focus forwards Ctrl+S to the shell (XOFF) |
| Ctrl+Shift+S | Save all files |
| Ctrl+Q | Quit the app |
| Ctrl+P / Ctrl+O | Quick Switcher (not while a terminal has focus) |
| Ctrl+Shift+P | Command Palette (everywhere, terminals included) |
| Ctrl+, | Open Settings |
| F1 | Open Settings on the Hotkeys page (not while a terminal has focus) |
| Ctrl+B | Toggle explorer |
| Ctrl+Shift+F | Search in Files: focus the explorer search box, pre-filled from a one-line selection |
| Ctrl+` | Toggle bottom terminal dock and focus it when shown |
| Ctrl+Alt+` | Toggle right terminal dock and focus it when shown |
| Ctrl+Shift+5 | Split terminal in focused dock, otherwise bottom |
| Ctrl+Shift+F11 | Toggle whole-window terminal fullscreen |
| Ctrl+Alt+T | Next theme, wrapping after the last |
| Ctrl+Shift+G (or Ctrl+Alt+G) / Ctrl+Shift+Alt+G | Open global / local project graph |
| Ctrl+Alt+H | Open or focus Git graph |
| Ctrl+W | Close tab (editor) |
| Ctrl+Z / Ctrl+Shift+Z | Undo / redo (editor) |
| Ctrl+F | Find in the current file (editor) |
| Enter or F3 / Shift+Enter or Shift+F3 | Next / previous match (F3 also in the text) |
| Ctrl+Shift+M | Toggle Markdown live preview / source (`.md`, `.markdown` tabs) |
| Esc | Close the Quick Switcher / Command Palette / update box; in the explorer search box or results: clear the query, back to the editor |
| Ctrl+Tab / Ctrl+Shift+Tab | Next / previous editor tab |
| Ctrl+PageDown / Ctrl+PageUp | Next / previous editor tab |
| Ctrl+/ | Make the selected lines comments and back, in the way of the language |
| Tab / Shift+Tab | Indent / unindent (editor) |
| Enter | Newline with automatic indentation (editor) |
| Ctrl+Plus (or Ctrl+=) / Ctrl+Minus / Ctrl+0 | Increase / decrease / reset editor font to the size set in Settings |
| Ctrl+wheel | Zoom editor |
| Ctrl+Shift+T | Split terminal (terminal focus) |
| Ctrl+Shift+W | Kill focused terminal (terminal focus) |
| Ctrl+Alt+Left / Right | Previous / next terminal, wrapping within its dock |
| Ctrl+Alt+Up / Down | Previous / next terminal in the stacked right dock |
| Ctrl+Shift+C / V | Copy / paste (terminal focus; the editor uses Ctrl+Shift+M for Markdown source mode) |
| Ctrl+V | Paste (terminal focus, on Windows) |
| Ctrl+Shift+Plus (or Ctrl+Shift+=) / Minus / 0 | Increase / decrease / reset terminal font (hold Ctrl+Shift for each) |
| F2 / Delete / F5 | Rename / delete / refresh (explorer tree; ignored while the search box has focus) |
| Enter / Space / Backspace | Rename / open (a file as a preview, a folder expands or collapses) / delete (explorer tree) |
| Left / Right | Collapse the selected folder or the folder holding the selection / expand the selected folder, or move into it when open (explorer tree) |
| Ctrl+Left | Collapse every folder except the root (explorer tree) |
| Ctrl+N / Alt+N / Ctrl+Shift+N | New file / new folder / new folder (explorer tree) |
| Shift+Alt+C | Copy the selected path (explorer tree) |
