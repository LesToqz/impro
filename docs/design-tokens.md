# impro design tokens

impro chooses its own GTK geometry, palettes and motion. These tokens support
compact workspaces with quiet surfaces, readable text and restrained movement.
The default is impro Dark; impro Light uses the same geometry and motion.
Existing catalogue themes continue to supply their own colors to these controls.

The authoritative values live in `crates/impro-ui/src/style.rs` (`TOKENS`, backed by `tokens.json`),
`crates/impro-ui/src/motion.rs` (`DURATIONS`, `EASING_POINTS`, backed by `durations.json` / `easings.json`), and
`crates/impro-core/src/themes.rs` (palettes in `themes.json`). Dimensions below are pixels and times are
milliseconds. Names describe their purpose within impro.

## Geometry and typography

A three-pixel spacing rhythm distinguishes close controls from sections and
workspace boundaries. Everything is a flat box: square corners and 1-pixel lines
in the `border` colour, without shadows, gradients or glows. The first rule of
`style.css` squares GTK's stock controls, dialogs and popups as well; only radio
marks stay round, which tells them from check boxes.

| Group | Token | Value |
| --- | --- | --- |
| Spacing | tight | 3 |
| Spacing | compact | 6 |
| Spacing | control | 9 |
| Spacing | section | 15 |
| Spacing | panel | 21 |
| Spacing | canvas | 33 |
| Geometry | button_content | 22 |
| Geometry | entry_content | 20 |
| Geometry | border | 1 |
| Geometry | focus_ring | 1 |
| Geometry | scrollbar_thumb | 6 |
| Geometry | scrollbar_margin | 2 |
| Geometry | terminal_scrollbar_margin | 1 |
| Geometry | scrollbar_length | 34 |
| Geometry | separator | 1 |
| Geometry | separator_hit_padding | 3 |
| Typography | control | 14 |
| Typography | menu | 13 |
| Typography | tooltip | 12 |

Only the editor shows scrollbars. Every other pane (explorer, search results,
notes, terminals, graph controls, settings, palettes, Git pages) scrolls with the
wheel, the touchpad and the keyboard alone: `impro_ui::widgets::hide_scrollbars`
sets GTK's `External` policy, which keeps scrolling and drops the bar. The
terminal keeps an 8-pixel lane at its right edge instead of a scrollbar.

The editor's scrollbars are classic lanes (no overlay indicators), styled in
`editor.css`: a 12-pixel track on the editor background, ruled off from the text
by a 1-pixel `border` line, with a square thumb in the `sidebar_bg` colour edged
by `border` lines at both ends. The 34-pixel minimum length keeps the thumb
discoverable. The tokens above still style any other GTK scrollbar.

Pane dividers are plain 1-pixel lines and the panels on both sides run up to them. The
pointer finds a divider from `separator_hit_padding` pixels beside the line too: the
handle has that much transparent padding, and a negative margin of the same size gives
the room back to the panels, so no strip of another colour shows. Layout code must
measure the divider's CSS allocation rather than GTK's deprecated `handle-size` style
property, which can report a different thickness.

Menus, popovers, palettes and dialogs are boxes in the `sidebar_bg` colour with a
1-pixel `border` line. They have no padding of their own: rows run from line to line,
like the file tree's. `impro_ui::widgets::menu` and `popover` build them without GTK's
blank check-mark column and arrow, and `impro_chrome::frame_dialog` gives a GTK dialog
impro's bar and a row of full-width buttons.

## Compositing

| Token | Value |
| --- | --- |
| hover | 0.09 |
| disabled | 0.48 |
| selection_dark | 0.26 |
| selection_light | 0.19 |
| scrollbar | 0.21 |
| scrollbar_hover | 0.36 |

Hover overlays use white on dark surfaces and black on light surfaces.
Selection uses the accent; a `border` line separates popups from the workspace.
The lower selection alpha on light surfaces avoids muddying text backgrounds.

## Motion

Feedback is brief; entrances have more time to settle. Hover backgrounds switch
immediately. Entry borders and resize handles use the `state` duration with
the `smooth` curve. Terminal glyph hover uses `state` with `balanced` easing.

| Duration | Value | Intended use |
| --- | --- | --- |
| instant | 0 | Immediate changes |
| feedback | 96 | Brief feedback |
| state | 128 | State transitions and notice exit |
| travel | 224 | Entrances and layout movement |
| settle | 352 | Longer settling |
| pause | 640 | Deliberate delay |
| notice_hold | 3840 | Notice auto-hide timer |

The notice timer starts at popup, including entrance. Repeated popups restart
that timer. Entrance takes `travel`; exit takes `state`.

Existing callers can still resolve these duration aliases:

| Alias | impro duration |
| --- | --- |
| none | instant |
| superfast | feedback |
| fast, collapse, toggle, notice_out, notice_exit, resize_handle, clickable_icon_opacity | state |
| moderate, notice_in, notice_enter, reflow, tab_close_reflow | travel |
| slow | settle |
| notice_hover_grace | pause |
| notice_autohide | notice_hold |

The component keys are public caller contracts. Tab-close layout movement uses
`travel` (224 ms); clickable-icon opacity uses `state` (128 ms). These keys
resolve to impro's durations and respect the same reduced-motion preferences.
After leaving a hovered notice, `notice_hover_grace` allows a deliberate
`pause` (640 ms) before dismissal, capped by the notice's own timeout.

Each curve is a CSS cubic Bézier `(x1, y1, x2, y2)`:

| Curve | Control points | Intent |
| --- | --- | --- |
| linear | (0, 0, 1, 1) | Constant progression |
| smooth | (0.24, 0.08, 0.28, 1) | Responsive start, gentle finish |
| arrive | (0.18, 0.66, 0.26, 1) | Early arrival, quiet settling |
| depart | (0.48, 0, 0.82, 0.42) | Gradual departure |
| balanced | (0.38, 0, 0.62, 1) | Symmetric state change |
| jumpy | (0.32, -0.18, 0.42, 1.16) | Optional overshoot; never the default |

Existing easing aliases resolve to impro curves: `ease` and `reflow` use
`smooth`; `ease_out`, `backdrop_fade_in` and `backdrop` use `arrive`;
`ease_in`, `delay`, `collapse`, `slide_out`, `sheet_dismiss` and `sheet` use
`depart`; `ease_in_out`, `swing` and `loading_icon` use `balanced`.

The application reduce-motion preference, `IMPRO_REDUCE_MOTION=1`, or GTK's
disabled animation setting makes new tweens finish immediately. Token changes
do not alter this behavior, cancellation, or completion callbacks.

## impro palettes

impro Dark uses neutral One Dark surfaces: the editor, the title bar and the
terminal on `#282c34`, the side panels and every panel header on `#21252b`, all
divided by visible 1-pixel lines, with a blue accent. impro Light keeps
green-tinted paper with darker ink. The following are palette inputs; syntax and
derived text roles retain automatic contrast correction.

| Role | impro Dark | impro Light |
| --- | --- | --- |
| Background | #282c34 | #f4f7f5 |
| Sidebar | #21252b | #e9efec |
| Panel / alternate surface | #2c313a | #dfe8e3 |
| Foreground | #c8ccd4 | #20352e |
| Muted | #828997 | #526a60 |
| Accent / focus border | #61afef | #356e60 |
| Border | #4b5059 | #b3c4bb |
| Hover border | #5c6370 | #8aab9b |
| Faint | #646b77 | #6a8175 |
| Accent text | #61afef | #356e60 |
| Accent hover | #7dbdf1 | #417c6c |
| Danger | #e06c75 | #9b424c |
| Input background | #1d2025 | #fcfdfb |
| Button background | #2c313a | #d5e2da |
| Button hover | #3e4451 | #c8dcd2 |
| Warning | #e5c07b | #75622a |
| Syntax comment | #5c6370 | #60766c |
| Syntax red | #e06c75 | #9b424c |
| Syntax orange | #d19a66 | #865b32 |
| Syntax yellow | #e5c07b | #75622a |
| Syntax green | #98c379 | #3e7050 |
| Syntax cyan | #56b6c2 | #316c75 |
| Syntax blue | #61afef | #3d6293 |
| Syntax purple | #c678dd | #77548c |

The title bar uses the editor background; status surfaces use the sidebar.
Active and editor selections mix the accent at 0.26 in dark themes and 0.19 in
light themes. Inactive selection,
hover and tab-close hover mix their overlay at 0.09. The terminal cursor uses
the foreground color.
Editor gutter labels use `faint` for ordinary lines and `muted` for the active
line: impro Dark supplies `#646b77` and `#828997`, respectively.

For other catalogue themes, extended hover borders and accent hover mix their
base with foreground at 0.18; focus borders use 0.42. Git status colors start
at green/yellow/red from the mineral palettes and adjust for contrast against
both sidebar and its 0.09 selected-row overlay. User-supplied accent hover uses
a 0.20 foreground mix; accent text remains contrast-corrected.

Terminal ANSI colors, in index order:

| Index | Dark | Light |
| --- | --- | --- |
| 0 | #3f4451 | #20352e |
| 1 | #e06c75 | #9b424c |
| 2 | #98c379 | #3e7050 |
| 3 | #e5c07b | #75622a |
| 4 | #61afef | #3d6293 |
| 5 | #c678dd | #77548c |
| 6 | #56b6c2 | #316c75 |
| 7 | #c8ccd4 | #dfe8e3 |
| 8 | #5c6370 | #60766c |
| 9 | #ef8b93 | #b55761 |
| 10 | #b1d89a | #54865f |
| 11 | #efcf93 | #917c3d |
| 12 | #82c1f3 | #567db0 |
| 13 | #d59ae6 | #936da6 |
| 14 | #7cc7d0 | #4b8690 |
| 15 | #e6e9ef | #f4f7f5 |

Component-specific geometry outside these shared tokens remains under those
components' ownership. This table defines impro's shared token system and
mineral palettes without requiring changes to their public styling functions.
