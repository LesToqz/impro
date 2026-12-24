# Performance report: how smooth is Impro 1.0.0-rc3 on Windows?

Tested on 24 December 2026 by Claude, with the installed release build and with real-sized projects. Bugs
have their own report: [bug-report.md](bug-report.md).

## In short

Impro is quick where most of the daily work happens: typing in normal source files, terminals, the explorer
with 10,000 entries, the palettes and the project graph. When you do nothing, it uses almost no processor
time.

It is **not** smooth with large files, and long lines are a problem in every file. Fix these first:

- **Number 1 (fixed in the code since 24 December):** while a file loads you cannot type. That takes about
  half a second for every 1,000 lines.
- **Number 2:** every click between editor and terminal, and every tab switch, makes GTK measure the whole
  file again. With a 1.4 MB file that is 10 to 15 seconds of full load each time. The cause is one repeated
  call that changes nothing, so this is the best fix for the least work.
- **Number 3:** one coloured line with 20,000 characters makes the window stand still for 1.3 seconds at
  every key.
- **Number 4:** typing past the right edge of the editor is slow in every file. Everybody meets it.

Rare, but bad: a note with a table of 1,000 rows was still not ready after 18 minutes (number 9).

I found no memory leak that matters, and Impro did not freeze for good in any test.

### How to read the numbers

- "Middle" is the median of all runs, "worst" is the slowest run.
- A "picture" is one repaint of the window. 60 pictures a second look perfectly smooth.
- **Smooth** = a new picture within 16 ms. **Uneven** = over 50 ms, you can see it. **Lag** = over 100 ms.
  **Freeze** = over 250 ms without an answer.
- "Proven" means that a profile, or an experiment that changes only one thing, showed the cause. "Likely"
  means that it is not proven.
- The window was maximised (2560x1368 pixels) unless a line says otherwise. Line numbers belong to the code
  of 24 December 2026, with the fixes for bugs 1 to 6 in it.

### The problems, worst first

Sorted by how long you wait and how often you meet it.

| # | Where | What it feels like | Measured | How bad |
| --- | --- | --- | --- | --- |
| 1 | Opening files of 0.5 MB and more **(fixed)** | You see the text but cannot type, and letters get lost | 1 MB: 9 to 13 s, 3.3 MB: 29 s, 4.9 MB: 43 s | Blocked |
| 2 | Click between editor and terminal, or switch tabs, with a large file open | The computer works hard for seconds, and letters come late | 1.4 MB file: 10 s of full load after a click, 15 s after a tab switch | Heavy load |
| 3 | A coloured line with 5,000 to 20,000 characters | The window stands still at every key | 1.3 s for each key, 3.3 s to open the file | Freeze |
| 4 | Typing past the right edge of the editor | Letters come late, the text jerks | 58 ms for a letter, worst 161 ms. When the line fits: 18 ms | Uneven, at times lag |
| 5 | Switching tabs | A short wait each time | 129 to 216 ms, worst 387 ms | Lag |
| 6 | Find in a large file | The window stops at every search | 0.38 s with 1.4 MB, 0.66 s with 4.9 MB | Freeze |
| 7 | Typing in a large file after the project graph was opened | Every letter comes late, even when the graph is hidden | 110 ms, worst 245 ms. Without a graph: 8 ms | Lag |
| 8 | Search in Files | Slow the first time, and it looks finished while it still works | 801 files: 13 s the first time, 0.6 s later | Slow, but you can go on working |
| 9 | Markdown notes | Scrolling is uneven, large tables take very long | 21 pictures a second. Table with 200 rows: 12 s until calm, with 1,000 rows: not ready after 18 minutes | Uneven. Blocked with very large tables |
| 10 | Resizing the window, moving or hiding the explorer | Jerky | 8 to 12 pictures a second | Lag |
| 11 | Opening a commit with very many files | "Loading commit..." stays for a long time | 250 files: 11 s | Slow, but you can go on working |
| 12 | Zoom or theme change with many tabs | The change comes late, then the window hangs again and again | 40 tabs: 0.3 to 2.5 s, and 3 to 9 s of work | Freeze |
| 13 | Pasting 1 MB | One long stop | 2.1 s | Freeze, but rare |
| 14 | Starting Impro | The window comes later than needed | 1.3 to 1.5 s, of which 0.3 s or more are needless | Small |
| 15 | Folder picker | Nothing happens for a moment | First time: usable after 1.7 s | Small, mostly Windows |
| 16 | Switching tabs in a large Git project | Nothing to see, only load | 6 `git` programs, 2.2 s of work | Small |
| 17 | Smaller things | | See the list | Small |

---

## The problems one by one

### 1. You cannot type while a file loads

**Fixed in the code since 24 December.** The numbers below are those of 1.0.0-rc3.

**Do this:** click a text file of some megabytes in the explorer and type at once. (This is bug 13 in the
[bug report](bug-report.md).)

**Measured:** time until you can type. 5 runs each, always in a new process.

| File | Lines | Middle | Worst |
| --- | --- | --- | --- |
| Source code, 30 KB | 1,193 | 0.4 s | 0.6 s |
| Text, 0.5 MB | 9,092 | 4.3 s | 4.4 s |
| Text, 1 MB | 18,183 | 8.9 s | 9.4 s |
| Source code, 1 MB | 27,818 | 12.6 s | 13.4 s |
| Source code, 1.4 MB | 39,810 | 17.5 s | 18.1 s |
| Text, 3.3 MB | 60,005 | 29.4 s | 31.1 s |
| Text, 4.9 MB | 89,098 | 42.9 s | 43.3 s |
| JSON, 1 MB in one single line (3 runs) | 1 | 87 s | 88 s |

You see the first lines after 0.15 s. But the tab is read-only until everything is loaded, letters typed
before that are lost without a sign, and Ctrl+End stops at the part that is there. One processor core is
about 80 percent busy the whole time. With the one-line file the window also stutters: it stops about 360
times for more than 0.1 s.

**Should be:** ready to type in under 1 second, also with 5 MB.

**Cause (proven):** the loader adds the text in pieces of 4 KB, for at most 2 ms at a time, and only when
GTK has nothing else to do ([tab.rs:398](../crates/impro-editor/src/tab.rs#L398),
[panel.rs:589](../crates/impro-editor/src/panel.rs#L589)). After every piece GTK measures the new lines and
paints the window again, about 33 times a second. In the profile of a 1 MB file, Impro's own loading is 1
percent of the time. Measuring lines is 33 percent, and most of the rest is painting.

**Fix idea:** put the whole text in at once and let people type at once. GTK can measure the lines later. I
tried this in the running program: 1 MB was in after 0.05 s and 4.9 MB after 0.24 s (5 runs each). I typed
20 letters right after that. All of them arrived. A letter was visible after 24 ms (worst 63 ms).

### 2. Every change of the keyboard focus measures the whole file again

**Do this:** open a large source file and click into the terminal. Look at the processor load. Or go to
another tab with Ctrl+Page Down.

**Measured:** how long the main thread is fully busy after one click or one tab switch.

| Open file | Now, middle / worst | Without the repeated call | Runs |
| --- | --- | --- | --- |
| 144 lines, click from editor to terminal | 0.09 / 0.10 s | 0.06 s | 5 |
| 1,193 lines, click from editor to terminal | 0.33 / 0.34 s | 0.06 s | 5 |
| 39,810 lines (1.4 MB), click from editor to terminal | 10.0 / 10.2 s | 0.07 s | 5 |
| 39,810 lines (1.4 MB), click back into the editor | 10.0 / 10.2 s | 0.06 s | 5 |
| Switch between two tabs of about 750 lines | 0.53 / 0.62 s | 0.15 s | 6 |
| Switch between two tabs of 1 MB and 1.4 MB | 15.5 / 15.5 s | 0.15 s | 5 |

![Load of the main thread around one click: 100 percent for nine seconds as it is, almost nothing without the repeated call](performance/one-click.png)

The window still answers during this time, because GTK works in small steps. But letters typed right after
the click come later (29 ms instead of 5 ms in the terminal), and on a laptop the fan and the battery notice
it.

**Should be:** under 0.1 s of work for a click.

**Cause (proven):** the style sheet gives everything that has the focus another outline colour
([style.css:20](../crates/impro-ui/src/style.css#L20)). So GTK tells the text view "your style has changed"
whenever it gets or loses the focus. The editor answers by setting its tab width again
([tab.rs:366](../crates/impro-editor/src/tab.rs#L366),
[tab.rs:787](../crates/impro-editor/src/tab.rs#L787)). The width is always the same, but GTK throws away the
measurements of the whole file and starts from the first line. At a tab switch this happens twice, for the
old and for the new tab.

**Fix idea:** remember the last tab width, and call `set_tabs` only when it is different.

### 3. Coloured lines with thousands of characters freeze the window

**Do this:** open a JavaScript or JSON file that has one line of 5,000 to 20,000 characters. Type a letter
in that line.

**Measured:** the longest time without any answer. 3 runs each, with hardly any difference between them.

| Longest line | Open the file | One letter | One arrow key |
| --- | --- | --- | --- |
| 5,000 characters, coloured | 0.20 s | 0.16 s | 0.14 s |
| 19,900 characters, coloured | 3.3 s | 1.3 s | 1.3 s |
| The same 19,900 characters, not coloured | 0.08 s | 0.02 s | 0.01 s |
| 100,000 characters, not coloured | 0.08 s | 0.04 s | 0.03 s |

After a letter the window stands still twice, so it is busy for 2.7 s. When I held the Right arrow for 1.5
s, the window was still busy 170 s later. I stopped waiting then.

**Should be:** under 0.05 s per key.

**Cause (proven):** Impro colours lines up to 20,000 characters
([highlight.rs:20](../crates/impro-editor/src/highlight.rs#L20)). Such a line consists of thousands of small
coloured parts. After every letter Impro takes all colours of the line away and puts them on again
([highlight.rs:1852](../crates/impro-editor/src/highlight.rs#L1852), 40 percent of the time). Then GTK lays
out all parts again (59 percent). The table shows the proof: the same text under a name that Impro does not
colour (`.txt`) is about 90 times quicker.

**Fix idea:** lower the limit to 1,000 or 2,000 characters, and leave only that line without colours. Today
one line over the limit switches off the colours of the whole file.

### 4. Typing past the right edge of the editor

**Do this:** write a line that is longer than the editor is wide. That is about 155 characters in a
maximised window and about 98 in the default window, with the explorer open.

**Measured:** 5 runs each, 8 letters a second.

| | Work per letter | Letter visible after: middle | worst |
| --- | --- | --- | --- |
| Maximised, line fits | 27 ms | 18 ms | 62 ms |
| Maximised, past the edge | 124 ms | 58 ms | 161 ms |
| Default window, line fits | 16 ms | 9 ms | 20 ms |
| Default window, past the edge (2 series) | 86 and 119 ms | 31 and 44 ms | 118 ms |

Past the edge the main thread never rests while you type, and the text jerks sideways.

**Should be:** visible within 50 ms, like in short lines.

**Cause (proven):** every letter scrolls the text sideways by one letter, and GTK turns each of these small
scrolls into an animation of 0.2 s. One single letter led to 8 or 9 full repaints of the editor (181 to 189
ms of work). With the animation switched off, the work per letter fell from 128 to 53 ms in the maximised
window and from 119 to 35 ms in the default window (5 runs each). Every full repaint is expensive because
GTK 3 remembers the layout of one line only and lays out all visible lines again.

**Fix idea:** when the caret reaches the edge, jump sideways by 20 or 30 letters at once and without
animation. Then most letters need no scrolling at all.

### 5. Switching tabs

**Do this:** press Ctrl+Page Down or click another tab in a maximised window.

**Measured:** with 5 open tabs the new text is there after 129 ms (worst 172 ms, 6 runs). With 40 open tabs
and a switch every 0.3 s, the first change shows after 216 ms (worst 387 ms, 5 runs of 10 switches). If you
hold the keys (12 switches a second), Impro falls behind by 365 ms, at worst by 1.1 s.

**Should be:** under 100 ms.

**Cause (proven):** two thirds of the work is problem 2 (0.53 s of work for each switch, 0.16 s without the
repeated call). With 40 tabs this work is still going on when you switch again. The rest is one full repaint
of the window, which GTK does without the graphics card. Without the repeated call the new text was there
after 104 to 120 ms, and the work after it was gone.

**Fix idea:** fix number 2 first, then measure again.

### 6. Find stops the window in large files

**Do this:** open a large file, press Ctrl+F and type a word that is not in the file.

**Measured:** 5 runs of 4 letters, one letter every 0.7 s. The window stands still at each letter for 0.38 s
(worst 0.40 s) in a 1.4 MB file and for 0.66 s (worst 0.67 s) in a 4.9 MB file. A 30 KB file needs 14 ms. A
word that exists nearby is found at once in all sizes. If you type fast, there is one stop at the end,
because the search field waits 0.15 s after the last letter.

**Should be:** under 0.05 s.

**Cause (from the code, and it fits the numbers):** the search runs on the main thread, up to the end of the
text and then once more from the start ([panel.rs:1566](../crates/impro-editor/src/panel.rs#L1566)).

**Fix idea:** search in small steps and stop when a new letter arrives. The second pass only needs to go up
to the caret.

### 7. After opening the project graph, typing in large files gets slow

**Do this:** open the graph (Ctrl+Alt+G), go back to a large file and type. Hiding the dock with the graph
does not help.

**Measured:** 5 runs each, 8 letters a second. The first number is the time until the letter is visible, the
second the work per letter.

| File | No graph | Graph visible | Graph in a hidden dock |
| --- | --- | --- | --- |
| 30 KB | 9 ms, 18 ms | 10 ms, 19 ms | 11 ms, 20 ms |
| 1.4 MB | 8 ms, 19 ms | 110 ms, 105 ms | 107 ms, 105 ms |

The slowest letter in the 1.4 MB file came after 245 ms.

**Should be:** no difference.

**Cause (proven):** at every letter Impro copies the whole text of the file for the graph, once for each
open graph, also when it is hidden ([window.rs:500](../crates/impro/src/window.rs#L500)). In the profile
this copy is 78 percent of the work. The graph uses the text only 0.4 s after the last letter, so nearly all
copies are thrown away.

**Fix idea:** tell the graph only that the file has changed. Copy the text once, when the 0.4 s are over.

### 8. Search in Files is slow the first time, and does not show that it is still working

**Do this:** open a project, press Ctrl+Shift+F and type a word.

**Measured:** time until all files were read.

| Project | First search ever | Later searches, middle / worst |
| --- | --- | --- |
| Copy of the Impro repository, 801 files | 13.0 / 16.0 s (5 runs, each on a fresh copy) | 0.6 / 0.6 s (5 runs) |
| Test project with 30,000 small files | about 6 minutes (1 run) | 11.3 / 11.7 s (12 runs) |
| The real Impro repository with its build folders, 222 MB | not measured, it had been searched before | 13.9 / 14.5 s (15 runs) |

- The first hits come after 1.3 s. In the real repository the line then said "277 results in 64 files" from
  second 4 to second 14, and nothing showed that the search was still running.
- Hits in file names appear only at the very end.
- A common word reaches the limit of 1,000 results after 1.3 s. Impro still reads all other files for 12.5 s
  more, with one core at full load, for nothing.
- The window stays usable. Its longest stop was 71 ms.

**Should be:** 1 to 2 s for 1,000 files, also the first time, and a sign while it works.

**Cause (proven, except for the virus scanner):** all files are opened and read one after the other
([search.rs:554](../crates/impro-explorer/src/search.rs#L554)). The first time a file is opened, Windows
needs about 15 ms for it. This is very likely the virus scanner, but I could not switch it off to prove it.
A small test program that read the same files needed just as long with one thread (12.3 s), but only 2.1 s
with eight threads (5 runs each). The loop does not stop at the limit. The folders to skip are a fixed list
([search.rs:16](../crates/impro-explorer/src/search.rs#L16)), so build folders are searched too (bug 12 in
the bug report). "Searching…" is shown only as long as there is no result
([searchpanel.rs:1075](../crates/impro-explorer/src/searchpanel.rs#L1075)).

**Fix idea:** read with several threads, stop at the limit, skip what `.gitignore` names, and keep "still
searching" in the line until the last file is read.

### 9. Markdown notes: uneven scrolling, and large tables

**Do this:** open a note in `.impro/Notes` and turn the mouse wheel. Then open a note with a large table.

**Measured:** 5 runs each, 25 wheel steps a second.

| Note | Pictures a second | Work per wheel step | Busy after opening, middle / worst |
| --- | --- | --- | --- |
| 20 KB, mixed content | 21 | 55 ms | 1.2 / 1.3 s |
| 100 KB, mixed content | 21 | 54 ms | 4.4 / 4.5 s |
| 400 KB, mixed content | 22 | 54 ms | 16.0 / 16.4 s |
| 150 code blocks, 110 KB | 29 | 34 ms | 5.8 / 6.1 s |
| 36 pictures | 34 | 32 ms | 0.9 / 0.9 s |
| One table with 200 rows and 6 columns, 17 KB | 22 | 44 ms | 11.5 / 11.7 s |
| One table with 1,000 rows and 8 columns, 110 KB | 12 | 57 ms | not ready after 18 minutes (1 run) |
| For comparison: a 30 KB source file | 36 | 20 ms | 0.8 / 1.0 s |

Typing feels quick (a letter is visible after 9 to 16 ms, and after 31 ms next to the 200-row table), but
each letter costs up to 84 ms of work, five times as much as in a source file.

The note with the 1,000-row table never got ready. I stopped waiting after 18 minutes. All that time one
core was at full load, and the window stopped 4,267 times for more than 0.1 s. A letter then needs 140 ms
(worst 242 ms), and the first switch between source and preview froze the window for 5.1 s. The time grows
much faster than the table: 100 rows need 4.8 s (5 runs), 200 rows 11.5 s, 400 rows 55 s (3 runs).

**Should be:** 20 ms of work per wheel step, as in source files, and a table with 200 rows ready within 1 s.

**Cause of the uneven scrolling (proven):** after every picture Impro places the buttons, cards and other
parts of all blocks again, up to 72 blocks above and 72 below the visible ones
([layout.rs:434](../crates/impro-markdown/src/livemd/layout.rs#L434),
[structure.rs:175](../crates/impro-markdown/src/livemd/structure.rs#L175)). For each of them GTK lays out a
paragraph. That is 30 percent of the time while scrolling and 40 percent while typing.

**Cause of the slow tables (proven):** the cells are built in steps of 4 ms
([layout.rs:234](../crates/impro-markdown/src/livemd/layout.rs#L234)). This is only 8 percent of the time.
After each step GTK measures the whole table again and paints the window (45 percent).

**Fix idea:** place only the blocks that you can see, and remember their positions until the text or the
width changes. Build a table completely before showing it.

### 10. Changing the width: window edge, explorer, divider

**Do this:** resize the window, drag the divider next to the explorer, or press Ctrl+B.

**Measured:** 5 runs each.

| Action | Pictures a second | One picture takes | Worst picture |
| --- | --- | --- | --- |
| Resize the window in 60 steps | 8.5 | 86 ms | 197 ms |
| Resize it with six terminals open (4 runs) | 8 | 84 ms | 161 ms |
| Drag the divider of the explorer | 11.5 | 71 ms | 114 ms |
| For comparison: drag the divider above the terminal | 31 | 23 ms | 79 ms |

Ctrl+B hides or shows the explorer after 94 ms (worst 145 ms). With a 1.4 MB file open, 10.6 s of full load
follow each time (4 runs). Hiding the terminal below, which changes only the height, costs 0.02 s.

**Should be:** 30 pictures a second while you drag.

**Cause (proven):** at every step the whole window is painted again (62 percent of the time). When the width
of the editor changes, GTK also throws away the measurements of the whole file, even though lines are not
wrapped.

**Fix idea:** while somebody drags, give the editor its new width only every 0.1 s and once at the end.

### 11. Large commits: a long wait for the page

**Do this:** open the Git graph and open a commit that changes many files.

**Measured:** 5 runs each, time until the page and Impro are at rest.

| Commit | At rest after, middle / worst | Work in Impro |
| --- | --- | --- |
| 250 source files, 59,750 new lines | 10.7 / 10.9 s | 8.9 s |
| The same content in `.txt` files | 3.0 / 3.1 s | 0.5 s |
| 25 source files, 5,975 new lines | 3.1 / 3.2 s | 1.0 s |
| An ordinary commit, 1 file | 1.3 / 3.0 s | 0.2 s |

With the largest commit the page says "Loading commit..." for about 11 s, and then everything appears at
once. The window itself stays usable. Its longest stop was 0.1 s.

**Should be:** the list of files within 1 second.

**Cause (proven):** Impro colours the changes of all files, one file after the other, before it sends
anything to the page ([diff.rs:391](../crates/impro-gitviews/src/diff.rs#L391)). It does this although a
page with more than 40 files shows them all closed at first
([commit.js:328](../crates/impro-gitviews/web/commit/commit.js#L328)). Text files are not coloured, and with
them the wait is gone.

**Fix idea:** send the list of files first. Colour a file when somebody opens it.

### 12. Zoom and theme changes with many open tabs

**Do this:** open 40 files, then press Ctrl+Plus or Ctrl+Alt+T.

**Measured:** 6 runs each. The first time is when you see the change, the second when the work behind it
ends.

| Open tabs | One zoom step | Next theme |
| --- | --- | --- |
| 1 | 0.05 s, 0.5 s | 0.15 s, 0.4 s |
| 10 | 0.13 s, 1.0 s | 0.23 s, 0.8 s |
| 40 | 0.27 s, 4.1 s | 0.39 s, 2.8 s |

It gets worse when you have looked at all 40 tabs before (5 runs): four zoom steps in a row show after 1.8 s
(worst 2.5 s). A theme change shows after 0.8 s (worst 1.6 s) and needs 8.7 s of work.

**Should be:** under 0.2 s, no matter how many tabs are open.

**Cause (from the code, and the time grows with the tabs):** Impro changes all open tabs at once, also those
that nobody sees ([panel.rs:1486](../crates/impro-editor/src/panel.rs#L1486) for the zoom,
[panel.rs:1464](../crates/impro-editor/src/panel.rs#L1464) and
[panel.rs:1471](../crates/impro-editor/src/panel.rs#L1471) for the theme). GTK then measures every changed
file again.

**Fix idea:** change only the visible tab. Mark the others, and change them when they are shown.

### 13. Pasting a very large text

**Do this:** paste 1 MB of text into the editor.

**Measured:** the text is in after 0.09 s (worst 0.12 s). Then the window freezes for 2.1 s (worst 2.3 s),
and GTK works on for about 15 s in the background (5 runs). Undo and redo do not freeze (0.07 and 0.09 s),
but after a redo GTK works for 12 s in the background.

**Cause (proven):** the freeze is one single picture. GTK wants to paint lines that it has not measured yet,
and lays out thousands of them for it.

**Fix idea:** this is rare, so it can wait. When I put the same 1 MB in below the visible part, there was no
freeze (0.06 s at most, 5 runs). So the freeze comes from jumping to the end of the new text.

### 14. The start could be 0.3 s shorter

**Do this:** start Impro.

**Measured:** the first picture comes after 1.3 to 1.5 s, and you can use Impro at once. The size of the
project makes no difference: 1.47 s with the Impro repository, 1.43 s with 30,000 files, 1.48 s with an
empty profile (6 runs each, worst 1.54 s). In a second series it was 1.31 s (6 runs).

**Cause (proven):** before the window shows, the terminal bars ask GTK whether an icon exists
([terminal_bar.rs:186](../crates/impro-terminal/src/terminal_bar.rs#L186)). For this GTK loads its icon
theme. The theme has a cache file, but GTK never uses it in the installed program: the installer keeps the
old date of the file (20 November), the folder gets the date of the installation, and GTK ignores a cache
that is older than its folder. So GTK looks through all icon folders at every start.

In a private copy of the installed program I changed only the date of the two cache files. The slow step
fell from 0.31 s to 0.02 s, and the first picture came after 0.80 s instead of 1.07 s (8 runs each). In the
real installation folder the same step takes even longer, 0.55 s (6 runs).

**Fix idea:** give both `icon-theme.cache` files a new date as the last step of the installation
([impro.iss:105](../packaging/windows/impro.iss#L105)). The `touch` option of Inno Setup is not enough: it
uses the date of the build, which is still older than the folder.

Impro then uses about 4 s of processor time in the background until second 6. This is GTK's own library,
which looks for installed programs. The project knows this already ([perf-fix.md](windows/perf-fix.md)).

### 15. The folder picker opens late

**Do this:** choose File, Open Folder… for the first time after the start.

**Measured:**

| | Impro | A small test program with the same picker |
| --- | --- | --- |
| First time (5 runs) | visible after 0.9 s, usable after 1.7 s (worst 1.9 s) | visible after 0.6 s, usable after 1.2 s |
| Later (10 runs) | visible after 0.7 s, usable after 1.4 s (worst 1.5 s) | visible after 0.3 s, usable after 0.8 s |

On a busy computer the first time took more than 2.5 s. Nothing shows that the picker is coming.

**Cause (likely):** most of this time is Windows loading its own picker. Impro adds 0.3 to 0.6 s. I did not
find out where.

**Fix idea:** show the busy pointer until the picker is there.

### 16. Git runs after every tab switch

**Do this:** switch tabs in a large Git project.

**Measured:** in a project with 30,000 files every tab switch starts 6 `git` programs. Together they work
for 2.2 s and end after 1.1 s (5 runs). The window does not wait for them, so you only notice the load.

**Cause (from the code):** the Git colours are read again whenever another file becomes the current one
([window.rs:487](../crates/impro/src/window.rs#L487)), although a tab switch changes no file.

**Fix idea:** read them after saving, after a Git command and when the window gets the focus.

### 17. Smaller things

| Where | Measured | Note |
| --- | --- | --- |
| Scrolling source files | 34 to 38 pictures a second with wheel, touchpad or held arrow key (5 runs each); one picture costs 12 to 15 ms | GTK 3 paints without the graphics card. A part is waiting for the virtual machine, see below. |
| Typing while a build writes 400 files into an open folder with 5,000 entries | letter visible after 46 ms instead of 14 ms (worst 150 ms, 5 runs) | The same when 400 files are deleted: 51 ms (worst 127 ms). |
| Holding the arrow key in the Quick Switcher, 30,000 files | the selection is 0.19 s behind (worst 0.54 s, 5 runs) | One picture costs 40 ms. |
| Scrolling the results of Search in Files | 24 pictures a second (5 runs) | One picture costs 39 ms. |
| First opening of the Settings | the window stands still for 0.28 s (worst 0.34 s, 5 runs) | Later openings need 26 ms. |
| Memory of one terminal | 25 MB with the normal setting of 10,000 lines, 370 MB with the highest setting of 100,000 lines | No leak: it stops at the limit, and closing the terminal gives everything back. |
| Changing the theme | about 5 Windows drawing objects are not given back at each change (14 changes) | Windows allows 10,000 for each program, so this is harmless. |

---

## What is already smooth

Maximised window. Middle and worst of 5 runs unless a line says otherwise.

| What | Measured |
| --- | --- |
| Typing in source files | a letter is visible after 8 ms in small files and after 9 ms in a loaded 1.4 MB file (worst 44 ms) |
| Holding a letter key, 30 a second | visible after 12 to 14 ms (worst 93 ms) |
| Enter, undo, select all, save | Enter 4 to 13 ms, undo of 1 MB 0.07 s, select all in 1.4 MB 0.06 s, saving 23 ms (worst 38 ms) |
| Typing in the terminal | visible after 4 ms (worst 26 ms), the same with one or six terminals open |
| Terminal output | 100,000 lines in 2.3 s, 30,000 coloured lines in 1.1 s, no stop over 44 ms |
| Full-screen programs in the terminal | 30 redraws a second, no stop over 23 ms, a fifth of one core |
| Typing in the editor while a build prints | visible after 20 ms (worst 49 ms) with 255 lines a second; after 29 ms (worst 50 ms, 4 runs) with six terminals printing |
| Scrolling back in the terminal | one picture for every wheel step, 4 ms each |
| Opening folders in the explorer | first rows after 12 to 17 ms, complete after 0.09 s (1,000 entries) to 0.13 s (10,000 entries, 0.36 s the first time) |
| Typing in the project with 30,000 files | visible after 6 ms (worst 21 ms) |
| Quick Switcher, 30,000 files | opens after 60 ms (worst 112 ms), new results 55 ms after a letter (worst 106 ms) |
| Command Palette | opens after 34 ms (worst 78 ms), new results 38 ms after a letter |
| Project graph | 600 nodes: 44 to 48 pictures a second. 3,000 nodes: 42 to 46 while you move or drag, 30 to 45 while you zoom. First picture after 0.15 s, no load when it is at rest or hidden |
| Git graph with 1,500 and 10,000 commits | page ready after about 0.8 s; a new commit appears without a stop over 21 ms |
| Menus, terminal below, full-screen terminal | menu 23 ms (worst 48 ms), terminal below 18 ms, full-screen terminal 68 ms (worst 108 ms) |
| Doing nothing for 30 s | 0.0 percent of one core with the editor in front, 0.2 percent with a terminal (3 runs each). With 11 files, two terminals, the project graph and the Git graph open: 0.0 percent for Impro, 0.6 percent together with its web pages (5 runs) |

**Memory.** Impro starts with about 100 MB of its own memory. I repeated the same actions many times. The
memory levels off every time, so I see no leak:

| Repeated action | Memory at the start | After 2 rounds | At the end |
| --- | --- | --- | --- |
| Open and close 5 source files, 8 rounds | 96 MB | 124 MB | 130 MB |
| Open and close 3 notes with pictures and tables, 14 rounds | 93 MB | 113 MB | 141 MB, the same in the last 5 rounds |
| Open and close 3 terminals, 8 rounds | 113 MB | 99 MB | 96 MB |
| Open and close the project graph, 6 rounds | 113 MB | 114 MB | 110 MB |
| Open and close the Settings, 10 rounds | 113 MB | 117 MB | 104 MB |
| Open the Quick Switcher and search, 12 rounds | 115 MB | 117 MB | 117 MB |
| Change the theme, 14 times | 144 MB | 147 MB | 150 MB |
| Open and close the Git graph, 5 rounds | 114 MB | 100 MB | 97 MB |

---

## What I did not or could not test

- **The visible desktop.** My copy of Impro ran on a hidden desktop and got its keys and mouse steps as
  messages. So I cannot say what the Windows desktop, a real screen, keyboard and mouse add. Real delays are
  probably a little longer.
- **A real computer.** Everything ran in a virtual machine without a real graphics card. There, copying a
  finished picture to the window sometimes waits 10 to 25 ms. A small test program without GTK waits just as
  long, so this is not Impro. On a real computer, scrolling and dragging are probably better than here.
- **Pasting from the clipboard.** The clipboard is shared with the desktop in use, so I put the text in
  through GTK.
- **Scrolling inside the Git pages.** They run in a browser process that I could not watch picture by
  picture.
- **Dragging the window edge with the mouse.** I changed the size in steps from outside.
- **The first start after a reboot,** with nothing in the file cache of Windows.
- **Linux.** This is Windows only.
- **Keys while a Git page has the focus.** My measuring tool cannot send them: it passes keys to Impro's own
  window loop, but such a page belongs to another process. Impro ended when I tried (5 of 5 times). That was
  my tool and not Impro: the address where it ended belongs to the browser process, and the installed
  program without my tool survived the same steps 21 of 21 times. Typing after a click into a Git page has
  a problem of its own, see number 73 in the [bug report](bug-report.md).

## How I measured

- A small observer inside my own copy of Impro wrote down when the main thread was busy, when GTK painted
  and when a picture reached the window. Impro itself was the unchanged installed program, with its own
  empty profile and without network. In the experiments the observer changed one single thing in the running
  program, for example it skipped the repeated call of number 2.
- "Visible after" counts from the moment a key or mouse step was due until the picture with the result was
  in the window. "Work" is processor time of the main thread.
- Computer: Windows 11 in a virtual machine with 8 cores and 8 GB of memory, screen 2560x1440 at 150
  percent.
- Other programs used less than 15 percent of the computer in most runs. Noisier runs were thrown away and
  repeated. A few quoted results still contain single runs with up to 21 percent.
- After each test I checked, by the number of letters, the caret, the open tabs or a picture, that the
  action had really happened. Some of my first tests failed this check and were done again.
- Two ideas turned out to be wrong: a finer Windows timer does not make scrolling smoother (41 instead of 40
  pictures a second), and the first letter after saving is not slow.
