# Bug report: Impro 1.0.0-rc3 on Windows

Tested on 24 December 2026 by Claude, with mouse and keyboard, like a normal user.
Speed and smoothness have their own report: [performance-report.md](performance-report.md).

## In short

I went through every part of Impro for about an hour: menus, explorer, search, editor, notes, terminal,
graph, Git pages, settings, themes and updates.

- **Impro never crashed.** It also closed cleanly and left no program behind.
- I found **74 problems: 14 serious, 20 medium and 40 small.**
- **All 14 serious bugs are fixed in Impro 1.0.0**, and number 18 with them. 1.0.0-rc3 still has them.
- **The other 19 medium bugs and all small ones are fixed after 1.0.0.** The next version will have these
  fixes; 1.0.0 still has the bugs.
- Numbers 1 to 6 were the worst: they can delete or damage what people write.
- Number 73 is serious too. It was found late, like number 74, so both come after the small ones.

"Cause" below means that I found the reason in the code. "Likely cause" means that it is not proven yet.
Line numbers belong to the code of 24 December 2026, with these fixes in it.

### The 14 serious bugs

| # | Bug | Part |
| --- | --- | --- |
| 1 | Tab on selected lines deletes them **(fixed)** | Editor |
| 2 | Open files do not notice changes made by other programs **(fixed)** | Editor |
| 3 | The same file opens twice, and the two copies do not match **(fixed)** | Links, Git pages |
| 4 | Special characters in names: notes that cannot be saved, files outside the project **(fixed)** | Notes, Explorer |
| 5 | Emptying a note leaves a hidden `# ` in the file **(fixed)** | Notes |
| 6 | Quotes and brackets appear that you did not type **(fixed)** | Editor |
| 7 | The Command Palette ignores the mouse **(fixed)** | Palette |
| 8 | After closing Find with Esc the keyboard does nothing **(fixed)** | Editor |
| 9 | Changing the theme or accent breaks the code font **(fixed)** | Settings |
| 10 | impro Light: some terminal text cannot be seen **(fixed)** | Terminal |
| 11 | Search results show cut-off line numbers **(fixed)** | Search |
| 12 | Quick Switcher and Search are full of build files **(fixed)** | Search |
| 13 | Big files: typing is lost while the file loads **(fixed)** | Editor |
| 73 | After a click into a Git page you cannot type anywhere else **(fixed)** | Git pages |

---

## Serious: can delete or damage your work

### 1. Tab on selected lines deletes them (fixed)

**Do this:** open a code file, select several lines, press Tab.

**What happens:** the lines are gone. Only one indent (4 spaces) is left. Ctrl+Z brings them back.

**Should be:** the lines move to the right. Shift+Tab already moves them to the left.

![Four selected lines, and the same place after pressing Tab: the lines are gone](bug-report/tab-deletes-lines.png)

**Cause:** the Tab command first deletes the selection and then types the spaces
([panel.rs:1998](../crates/impro-editor/src/panel.rs#L1998)).

**Fix idea:** if more than one line is selected, indent each line instead.

### 2. Open files do not notice changes made by other programs (fixed)

**Do this:** open a file in Impro. Change it with another program (`git pull`, a formatter, another
editor). Go back to Impro.

**What happens:** Impro still shows the old text and says nothing. If you then edit and save, it asks
"File changed on disk. Overwrite?". You can only choose Overwrite (already selected, so Enter takes it)
or Cancel. Overwrite deletes the other change.

**Should be:** a file you have not edited loads again by itself. A file you have edited shows a notice
with "Reload" and "Keep mine".

![The question has only Overwrite and Cancel](bug-report/changed-on-disk.png)

**Cause:** the editor only compares the file when you save. The question is in
[panel.rs:509](../crates/impro-editor/src/panel.rs#L509).

### 3. The same file opens twice (fixed)

**Do this:** open `docs/Guide.md`. Then open `README.md` and click its link to the guide. Clicking a file
name on a commit page does the same.

**What happens:** the guide opens in a second tab. What you write in one tab is not in the other. The
explorer does not show the second one.

![Two tabs for the same Guide.md](bug-report/same-file-twice.png)

**Cause:** the link opens the file as `\\?\C:\...`, the explorer opens it as `C:\...`. Impro thinks these
are two files. Three places use Rust's own `canonicalize()`:
[mdview.rs:724](../crates/impro-markdown/src/mdview.rs#L724),
[mdview.rs:790](../crates/impro-markdown/src/mdview.rs#L790) and
[gitviews.rs:797](../crates/impro-gitviews/src/gitviews.rs#L797).

**Fix idea:** use `impro_core::platform::canonicalize` there. It was made for exactly this problem.

### 4. Special characters in names (fixed)

| What you do | What happens |
| --- | --- |
| New note "Meeting: Monday" | The note opens but is never in the Notes list. Saving fails with "The parameter is incorrect. (os error 87)". There is no Save As, so you can only copy the text out by hand. An empty file `Meeting` stays behind. |
| New File `..\escaped.txt` | The file is made **outside the project**, without a message. |
| New File `bad:name.txt` | You get an empty file called `bad`. |
| New File `dotted.` | You get `dotted`. |
| New File `what?.txt` | You see a raw system message with "os error 123". |

**Should be:** a clear message, such as "A file name can't contain `:`", before anything is created.

**Cause:** the name check knows only the Linux rule, "no `/`"
([fsops.rs:28](../crates/impro-core/src/fsops.rs#L28), [notes.rs:29](../crates/impro-core/src/notes.rs#L29)).

**Fix idea:** on Windows also refuse `\ : * ? " < > |` and names that end with a dot or a space.

### 5. Emptying a note leaves a hidden `# ` in the file (fixed)

**Do this:** open a note that starts with a heading. Press Ctrl+A, then Delete.

**What happens:** the page looks empty, but the file still contains `# `. If you now type `# Plan`, the
file says `# # Plan`. Copying has the same problem: Ctrl+A, Ctrl+C leaves out the first `# `, so the
heading is normal text where you paste it.

**Cause:** the cursor is kept out of hidden Markdown marks, so "select all" starts after the first `# `
([layout.rs:28](../crates/impro-markdown/src/livemd/layout.rs#L28)).

### 6. Quotes and brackets appear that you did not type (fixed)

| You type | You get |
| --- | --- |
| `don't stop` | `don't stop'` (in comments and notes too) |
| `(` before the word `foo` | `bar()foo` |
| `(` and then Backspace | `)` stays |
| `"""` | four quotes |

**Cause:** every quote and opening bracket gets a partner, always
([panel.rs:1912](../crates/impro-editor/src/panel.rs#L1912)).

**Fix idea:** no partner for `'` after a letter, and none if a letter follows. Backspace between a new
pair should remove both.

---

## Serious: gets in your way

### 7. The Command Palette ignores the mouse (fixed)

**Do this:** press Ctrl+Shift+P and click a command.

**What happens:** the palette closes and the command does not run. Rows do not light up under the mouse,
and the wheel does not scroll. The keyboard works. The Quick Switcher looks the same and works with the
mouse.

**Cause:** the palette is built early. The invisible layer that catches clicks outside the palette is
added later, so it lies on top of the palette
([overlay.rs:197](../crates/impro-chrome/src/overlay.rs#L197) and
[overlay.rs:256](../crates/impro-chrome/src/overlay.rs#L256)).

**Fix idea:** move the palette to the top each time it opens.

### 8. After closing Find with Esc the keyboard does nothing (fixed)

**Do this:** press Ctrl+F, search for a word, press Esc. Then type, use the arrow keys or press Ctrl+F.

**What happens:** nothing, until you click into the text.

**Cause:** opening Find gives it the keyboard ([find.rs:101](../crates/impro-editor/src/find.rs#L101)).
Nothing gives the keyboard back to the text when Find closes.

### 9. Changing the theme or accent breaks the code font (fixed)

**Do this:** open some code, then choose another theme or accent colour in Settings.

**What happens:** all open files change to a normal text font, so columns no longer line up. New tabs are
right. The old ones stay wrong until you open them again or restart Impro.

![Code in a normal text font after a theme change](bug-report/theme-breaks-code-font.png)

**Cause:** open tabs get an empty font name ([panel.rs:1754](../crates/impro-editor/src/panel.rs#L1754)).
The setting itself is checked for "empty" one line earlier, but the unchecked name goes to the tabs.

### 10. impro Light: some terminal text cannot be seen (fixed)

**Do this:** use the theme impro Light and type `echo one two` in the terminal.

**What happens:** "one two" is almost invisible. PowerShell writes arguments and numbers in the "white"
colours, and in this theme those are as light as the background.

**This matters because** Impro picks this theme by itself on the first start if Windows is in light mode.
impro Paper has a similar fault: its "black" is the same colour as the background.

!["one two" and the bar cannot be read](bug-report/light-terminal-invisible-text.png)

**Cause:** colours 7 (`#dfe8e3`) and 15 (`#f4f7f5`) of 16, on the background `#f4f7f5`
([themes.json:3348](../crates/impro-core/src/themes.json#L3348)).

### 11. Search results show cut-off line numbers (fixed)

**Do this:** search for a word that is in a long file.

**What happens:** line 228 shows as "22", line 998 as "99", line 14 as "1".

![Many different lines show the same two digits](bug-report/search-line-numbers-cut.png)

**Cause:** the number column takes its width from the first results and never grows
([searchpanel.rs:280](../crates/impro-explorer/src/searchpanel.rs#L280)).

### 12. Quick Switcher and Search are full of build files (fixed)

I opened the Impro project itself in Impro.

- **Quick Switcher:** `website/index.html` cannot be found. The project folder has 43,970 files and the
  list stops at 20,000. Of these, 17,399 come from `target`. All 11 files of `website` are missing.
- **Search in Files:** one search takes about 14 seconds, and nothing tells you that it is still working.
  Copies of the project come first.
- You cannot help yourself: the list of ignored folders in Settings cannot be changed.

![The search for "website index" finds only a copy in another folder](bug-report/quick-switcher-wrong-file.png)

**Cause:** the ignored folders do not include `target`, `dist` or `build`
([walk.rs:10](../crates/impro-core/src/walk.rs#L10)), and `.gitignore` is not used. The limit is
in [commands.rs:548](../crates/impro/src/commands.rs#L548).

**Fix idea:** follow `.gitignore`. Say "searching..." while it works, and say so when a list is cut.

**Good to know after the fix:** in a Git repository, files that `.gitignore` names no longer appear in Search
and the Quick Switcher, also small ones such as `.env`. The explorer still shows them.

### 13. Big files: typing is lost while the file loads (fixed)

**Do this:** open a file with 60,000 lines (3.3 MB) and type at once.

**What happens:** the text is there quickly, but for about 30 seconds you cannot edit it. Nothing tells
you. What you type is lost, and Ctrl+End stops at the part that is loaded. The performance report has the
times for other file sizes.

**Cause:** the file goes into the editor in small pieces, for 2 milliseconds at a time, and is locked
until the end ([tab.rs:405](../crates/impro-editor/src/tab.rs#L405)).

**Fix idea:** load faster, and show "Loading..." until it is ready.

**What is left after the fix:** you can type at once, at the top and at the end. But GTK still measures a file
of 60,000 lines for about half a minute. If you go to the end in this time and then scroll up with the wheel,
the view jumps to another part of the file.

### 73. After a click into a Git page you cannot type anywhere else (fixed)

**Do this:** open the Git graph (Ctrl+Alt+H) and click into it. Then click into the editor or the terminal
and type. Or press Ctrl+Shift+P and type a command.

**What happens:** nothing appears, because the letters still go to the Git page. The palette opens, but its
text field stays empty. After you open another window, such as Settings, and close it, typing works again.

**How sure is this:** it happened every time on a hidden test desktop with simulated clicks and keys, and
again with a real mouse and keyboard.

**Cause:** on Windows a Git page is a window of its own. Impro gives it the keyboard
([gitviews_windows.rs:1275](../crates/impro-gitviews/src/gitviews_windows.rs#L1275)), but no code takes the
keyboard back.

**Fix idea:** give the keyboard back to the main window (`SetFocus`) when another part of Impro gets the
focus or a palette opens.

---

## Medium

**14. Many text files cannot be opened (fixed).** Only UTF-8 works. Files in Windows-1252 or UTF-16 are refused,
even files you made with `>` in Impro's own PowerShell. The message does not name the file.
([file.rs:72](../crates/impro-editor/src/file.rs#L72))
Now the editor and the search also read UTF-16 with a byte order mark and Windows-1252, and a file is saved
the way it was. Other old encodings, Japanese or Russian ones for example, are still not known: such a file
opens with wrong letters, but saving it does not damage it.

**15. Some languages show as boxes (fixed).** Hindi and Tamil everywhere, Korean and Thai in the code editor,
Japanese in the terminal. Windows has the fonts. Likely cause: the text library does not find a
replacement font.

![Hindi and Tamil as boxes in a note](bug-report/missing-scripts.png)

**16. Saving can change lines you did not touch (fixed).** If a file has mixed line endings, every line becomes
CRLF, and Git shows them all as changed. ([file.rs:43](../crates/impro-editor/src/file.rs#L43))

**17. Undo is slow to use (fixed).** It takes back one letter at a time
([history.rs:148](../crates/impro-editor/src/history.rs#L148)). If the change is in another part of the
file, the view does not move there, so you do not see what was undone
([history.rs:266](../crates/impro-editor/src/history.rs#L266)).

**18. Shift+Tab and Ctrl+/ lose your selection (fixed).** Press them a second time, and only the last line changes.

**19. Ctrl+/ does nothing in most languages (fixed).** It works only in Python, shell, TOML, YAML and `.conf`
files. In JavaScript nothing happens, and there is no message.
Now it works in nearly every language, and in other files a message says why nothing happens.
([panel.rs:1977](../crates/impro-editor/src/panel.rs#L1977))

**20. The sidebar covers your work in a half-screen window (fixed).** It happens when something is docked on the
right. The left part of the editor, start page and terminal is hidden.
Now the right dock gets narrower instead, and takes its width back in a wider window.

![The sidebar covers the start page](bug-report/half-screen-overlap.png)

**21. A Git tag is drawn at the wrong commit (fixed).** In the horizontal Git graph, tag v0.2.0 belongs to the
merge commit but is drawn under the commit before it. The vertical view is right.
([gitgraph_core.js:574](../crates/impro-gitviews/web/gitgraph/gitgraph_core.js#L574))

![The tag v0.2.0 is one commit too far left](bug-report/git-tag-wrong-commit.png)

**22. Search leaves files out without telling you (fixed).** Text in files over 1 MB gives "No results". "File
names" does not find images: "logo" does not find `images/logo.png`.
([search.rs:552](../crates/impro-explorer/src/search.rs#L552))

**23. The Shell setting refuses names (fixed).** It asks for a "name or path", but `cmd.exe` is refused; only the
full path works. It also checks after every letter, so you get five messages.
([preferences.rs:270](../crates/impro/src/preferences.rs#L270); `exec::find_executable` could do this)

![Five messages while typing cmd.exe](bug-report/shell-field-errors.png)

**24. New File does not open the new file (fixed).** The box also does not say in which folder it will be.

**25. New note: the cursor is before the title (fixed).** Your first words land in front of the title.

**26. "Code block" inside a table cell breaks the table (fixed).** A cell cannot hold a block, so the button
makes inline code there now.

**27. Markdown files in the project cannot be edited in the preview (fixed).** Nothing tells you to switch to the
code view first. The manual says the opposite ("type directly into the document"). In the graph, a click
on a missing file quietly makes an empty file in the project folder and opens it as a blank page like
this. ([tab.rs:1045](../crates/impro-editor/src/tab.rs#L1045), [views.rs:256](../crates/impro/src/views.rs#L256))
Now you can type into the preview of every Markdown file, and the graph asks before it makes a file.

**28. `[[Links]]` often do nothing (fixed).** They work only for files in the main folder, the same folder or the
notes folder. For other files nothing happens on a click, although the graph finds them. The part after
`#` is ignored. ([mdview.rs:716](../crates/impro-markdown/src/mdview.rs#L716))

**29. Ctrl+Alt+G does not open the graph on this PC (fixed).** Google Drive for desktop uses the same keys and
opens its own search. This can happen to everybody who has that program.
Now Ctrl+Shift+G opens the graph, and Ctrl+Alt+G still does where it is free.

**30. After the start the terminal has the keyboard, even if you opened a file (fixed).** Start Impro with a file
and type: your words go to PowerShell, not into the file (10 of 10 starts). On the start page Ctrl+P types
`^P` into the terminal, although the page advertises this key for the Quick Switcher. Every new terminal
takes the keyboard, also the first one. ([panel.rs:897](../crates/impro-terminal/src/panel.rs#L897))

**31. Two graph menu entries do not do what they say (fixed).** "Open in right pane" and "Open another tab" both
open a normal tab. ([views.rs:136](../crates/impro/src/views.rs#L136) ignores which one you chose)
Impro has one group of tabs, so "Open in right pane" is gone. "Open file" now uses the preview tab, and "Open
another tab" makes one that stays.

**32. Impro forgets your workplace (fixed).** After a restart the window size, open files and docks are gone (the
docs list this as a known limit). "Open Folder" does the opposite: the old project's tabs and terminals
stay open.
Now each folder gets its files and docks back, and the window its size. "Open Folder" closes the files of
the old project (it asks about unsaved ones) and starts its idle terminals again in the new folder. Text you
did not save is not kept, and a terminal starts empty.

**74. You cannot rename a folder while a file deeper inside it is open (fixed).** Example: `src\utils\deep.py` is
open and you rename `src`. Impro only says "Permission denied". The reason: Impro watches the folder of the
open file for changes, and Windows does not rename a folder above a watched one. An unfolded folder deeper
inside is watched too, so it probably does the same. Fix idea: stop watching for the moment of the rename.
([gitdeco.rs:277](../crates/impro-explorer/src/explorer/gitdeco.rs#L277),
[watch.rs:147](../crates/impro-explorer/src/explorer/watch.rs#L147))

---

## Small

| # | Part | Problem |
| --- | --- | --- |
| 33 | Menus | Menus say `Shift+Ctrl+P`, the start page and palette say `Ctrl+Shift+P`. **(fixed)** |
| 34 | Window | Right-click on the title bar shows no system menu. [windows.md:94](../docs/windows.md#L94) says it does. Alt+Space works. **(fixed)** |
| 35 | Window | The tip "Check for updates" covers the close button of the open update box. **(fixed)** |
| 36 | Window | The window can get so small (about 550 × 420) that the editor is cut off and buttons overlap. **(fixed)** |
| 37 | Window | Starting Impro with a file always opens a new window, even if Impro is already open. **(fixed)** A start with a folder still gets its own window. |
| 38 | Window | The question when you quit does not name the unsaved files. It also does not warn about programs that still run in the terminals. **(fixed)** |
| 39 | Window | The first "Open Folder" window needs about 2 seconds, longer on a busy PC, without any sign. **(fixed)** It still takes this time, but a notice says that it is coming. |
| 40 | Messages | Long paths break right after `C:`. Some messages start with "cannot", others with "Cannot". **(fixed)** |
| 41 | Explorer | The selected file loses its Git colour. **(fixed)** |
| 42 | Explorer | In the menu of the empty area "Delete" cannot be used but is bright red. "Rename" is grey, as it should be. **(fixed)** |
| 43 | Explorer | Right-click does nothing in a thin strip under the file list ([mod.rs:430](../crates/impro-explorer/src/explorer/mod.rs#L430)). **(fixed)** |
| 44 | Explorer | Delete a file that is open, then close its tab: Impro asks "Save changes?". Enter brings the deleted file back. **(fixed)** |
| 45 | Search | "1 file name results" should be "1 file name result". **(fixed)** |
| 46 | Find | No number of hits, other hits are not marked, and no sign when nothing is found. Shift+Enter and F3 do nothing. **(fixed)** |
| 47 | Tabs | No right-click menu. The wheel does nothing. The small arrows change the file instead of moving the tabs. **(fixed)** |
| 48 | Editor | Zoom changes the text but not the line numbers. **(fixed)** |
| 49 | Editor | Switching a Markdown file between preview and code loses your place. **(fixed)** |
| 50 | Notes | The time in the notes list is cut off ("1 min agc"). **(fixed)** |
| 51 | Notes | The Table button puts the cursor in the last cell, not in the first. **(fixed)** |
| 52 | Notes | You cannot leave a table at the end of a note by clicking below it. The Down key works. **(fixed)** |
| 53 | Notes | The Link button in a table removes the space before it. **(fixed)** |
| 54 | Notes | The Table and Link icons are hard to recognise. **(fixed)** |
| 55 | Notes | The small toolbar above selected text jumps to the side after a click. **(fixed)** |
| 56 | Terminal | Double-click does not select a word. **(fixed)** |
| 57 | Terminal | Selected text has the same blue in every theme. **(fixed)** |
| 58 | Terminal | Ctrl+V pastes only in PowerShell. `cmd` shows `^V`, Node does nothing. **(fixed)** Now it pastes in all of them. Full-screen programs such as editors keep the key. |
| 59 | Terminal | Ctrl+Shift+0 (normal text size) never works. Making it bigger and smaller works. **(fixed)** |
| 60 | Terminal | Open the `+` menu and press Esc: the keyboard stays on the `+` button, and what you type is lost. **(fixed)** |
| 61 | Terminal | A turn of the wheel is always 3 lines, however fast you turn. From the code, touchpads probably scroll too fast ([widget.rs:1388](../crates/impro-vte/src/windows/widget.rs#L1388)); I could not try one. **(fixed)** Now a fast turn goes further. The touchpad is still not tried. |
| 62 | Terminal | After you close one pane, the others have different sizes. **(fixed)** |
| 63 | Graph | Names have no file ending, so there are three "config", two "main" and two "app". **(fixed)** |
| 64 | Graph | The first colour rule gets nearly the same blue as the normal colour. **(fixed)** |
| 65 | Graph | The filter keeps "missing" files that do not match. **(fixed)** |
| 66 | Git pages | "Show next 20 lines" at the end of a file shows nothing. **(fixed)** |
| 67 | Git pages | New files say "mode 000000 → 100644" instead of "new file". **(fixed)** |
| 68 | Git pages | Next to several terminals the Git graph is very narrow, and its buttons cover it. **(fixed)** Now it gets the room of two terminals, and the buttons stand above it. |
| 69 | Settings | Half of the theme list is empty space, and 7 of the 14 themes are hidden above a small arrow. **(fixed)** |
| 70 | Settings | Windows texts name Linux things: "login shell" ([pages.rs:904](../crates/impro-settings-ui/src/pages.rs#L904)), VTE and WebKitGTK ([pages.rs:19](../crates/impro-settings-ui/src/pages.rs#L19)). **(fixed)** |
| 71 | Settings | Only "Indent width" has no reset arrow. **(fixed)** |
| 72 | Manual | It mentioned a "status language label" that is not shown, and a green accent for impro Dark, which is blue now **(fixed)**. |

## Seen once

In a half-screen window I put the graph on full screen, played the replay and closed its controls. The
three buttons at the top did not appear. Leaving full screen changed nothing until I resized the window.
I tried it four more times, and it did not happen again.

## Not there yet

These are not bugs, but I missed them as a normal user:

- **Editor:** Replace, Go to line, word wrap, the current line and column, files over 5 MB
- **Menus:** New File, Open File, Save As and Close in the File menu, and an Edit menu
- **Explorer:** "Show in File Explorer", drag and drop
- **Pictures** cannot be opened
- **Git:** you cannot see what you changed before you commit
- **Screen readers** get nothing from Impro on Windows

## What works well

- **Files:** create, rename and delete work, also with the file open. Double names and `/` are refused.
  Delete can use the Recycle Bin.
- **Search and Quick Switcher:** regex, exact case, keyboard and mouse
- **Notes:** slash menu, tasks, lists, bold, tables with Tab, the Copy button on code
- **Terminal:** colours, Ctrl+C, long pages, splitting, full screen, resizing
- **Graph:** zoom, move, filter, local graph, replay
- **Git pages:** keyboard, vertical view, side-by-side view, copying the commit number. New commits show up
  after about 3 to 6 seconds.
- **Settings:** all pages, turning parts of Impro on and off, all 14 themes
- **Window:** maximise, minimise, moving, snapping
- **Updates:** the check says that Impro is up to date.
- **Command line:** help, version, wrong options, paths with spaces

## Not tested

- Linux
- Installing a real update, the installer, and "Open with" in Windows
- Ctrl + mouse wheel, touchpad and touch screen
- Two monitors or another screen scaling
- Pictures and Mermaid drawings in notes

## Test setup

- Impro 1.0.0-rc3, the installed version
- Windows 11 virtual machine with 8 processors and 8 GB memory
- Screen 2560 × 1440 at 150 %, US keyboard
- Separate settings and small demo projects, plus the Impro project itself for number 12
- Number 73 and the start with a file (number 30): on a hidden desktop, with simulated clicks and keys
- Log: three size warnings when the window was very small, one "critical" message from GTK without a
  visible effect, and font warnings from number 9
