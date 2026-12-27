mod common;
use common::*;
use gdk::keys::constants as k;
use gtk::prelude::*;
use impro_editor::{gutter, Response};
use std::time::Instant;
fn tagged(t: &impro_editor::EditorTab, tag: &gtk::TextTag) -> Vec<i32> {
    (0..t.buffer.char_count())
        .filter(|i| t.buffer.iter_at_offset(*i).has_tag(tag))
        .collect()
}
#[test]
fn test_gutter_width_grows_with_digits() {
    run(|| {
        let h = Harness::new();
        let t = h.open("a.txt", &"x\n".repeat(998));
        let width = t.chrome.width();
        t.buffer.insert_at_cursor("x\n");
        assert!(t.chrome.width() > width);
        assert_eq!(gutter::digits_for(999), 3);
        assert_eq!(gutter::digits_for(1000), 4);
    });
}
#[test]
fn test_width_follows_typing() {
    run(|| {
        let h = Harness::new();
        let t = h.open("a.txt", &"x\n".repeat(999));
        let width = t.chrome.width();
        t.buffer.insert_at_cursor(&"x\n".repeat(9000));
        assert!(t.chrome.width() > width);
        t.undo(false);
        assert_eq!(t.chrome.width(), width);
    });
}
#[test]
fn test_paints_only_visible_lines() {
    run(|| {
        let h = Harness::new();
        let t = h.open("a.txt", &"a row\n".repeat(5000));
        pump(60);
        assert!(t.chrome.painted_lines() > 0);
        assert!(t.chrome.painted_lines() < 100);
        let mut at = t.buffer.iter_at_line(3000);
        t.view.scroll_to_iter(&mut at, 0.0, true, 0.0, 0.5);
        pump(60);
        assert!(t.view.visible_rect().y() > 1000);
        assert!(t.chrome.painted_lines() < 100);
    });
}
#[test]
fn test_last_empty_line_is_numbered() {
    run(|| {
        let h = Harness::new();
        let t = h.open("a.txt", "a\nb\n");
        pump(50);
        assert_eq!(t.chrome.painted_lines(), 3);
    });
}
#[test]
fn test_active_line_colour_differs() {
    run(|| {
        let h = Harness::new();
        let t = h.open("a.txt", "a\nb\nc\n");
        t.buffer.place_cursor(&t.buffer.iter_at_line(1));
        let colors = t.chrome.colors();
        assert_ne!(colors["gutter_fg"], colors["gutter_fg_active"]);
        assert!(t.buffer.iter_at_line(1).has_tag(&t.chrome.line_tag()));
    });
}
#[test]
fn test_current_line_follows_caret_edits_and_undo() {
    run(|| {
        let h = Harness::new();
        let t = h.open("a.txt", "one\ntwo\nthree\n");
        t.buffer.place_cursor(&t.buffer.iter_at_line(1));
        assert_eq!(tagged(&t, &t.chrome.line_tag()), vec![4, 5, 6, 7]);
        t.buffer.place_cursor(&t.buffer.iter_at_line(2));
        assert_eq!(tagged(&t, &t.chrome.line_tag())[0], 8);
        t.buffer.insert_at_cursor("x\n");
        assert_eq!(tagged(&t, &t.chrome.line_tag())[0], 10);
        t.undo(false);
        assert!(!t.buffer.is_modified());
        t.buffer
            .select_range(&t.buffer.iter_at_line(0), &t.buffer.iter_at_line(2));
        assert!(tagged(&t, &t.chrome.line_tag()).is_empty());
    });
}
#[test]
fn test_brackets() {
    run(|| {
        let h = Harness::new();
        let t = h.open("a.txt", "f(a[1], {2})\n");
        for cursor in [1, 12] {
            t.buffer.place_cursor(&t.buffer.iter_at_offset(cursor));
            assert_eq!(tagged(&t, &t.chrome.bracket_tag()), vec![1, 11]);
        }
        t.buffer.place_cursor(&t.buffer.iter_at_offset(7));
        assert!(tagged(&t, &t.chrome.bracket_tag()).is_empty());
        let t = h.open("long.txt", &format!("({})\n", "x".repeat(25000)));
        t.buffer.place_cursor(&t.buffer.start_iter());
        assert!(tagged(&t, &t.chrome.bracket_tag()).is_empty());
        assert_eq!(gutter::find_match("<a>", 0), None);
        assert_eq!(gutter::find_match("😀(a[1])", 1), Some(6));
    });
}
#[test]
fn test_set_chrome() {
    run(|| {
        let h = Harness::new();
        let t = h.open("a.txt", "x\n");
        let colors = [
            ("gutter_bg".into(), "#101010".into()),
            ("bogus".into(), "#fff".into()),
            ("bracket_bg".into(), "not a colour".into()),
        ]
        .into_iter()
        .collect();
        h.panel.set_chrome(&colors);
        assert_eq!(h.panel.chrome()["gutter_bg"], "#101010");
        assert_eq!(t.chrome.colors()["gutter_bg"], "#101010");
        assert!(!h.panel.chrome().contains_key("bogus"));
        assert_eq!(h.panel.chrome()["bracket_bg"], "#3a3d41");
        h.panel.set_chrome(
            &[("current_line_bg".into(), "#303030".into())]
                .into_iter()
                .collect(),
        );
        let new = h.open("b.txt", "y");
        assert_eq!(new.chrome.colors()["current_line_bg"], "#303030");
        assert!(gutter::valid_color("red"));
        assert!(!gutter::valid_color("wrong"));
    });
}
#[test]
fn test_zoom() {
    run(|| {
        let h = Harness::new();
        let t = h.open("a.txt", "x");
        let width = t.chrome.width();
        key(&h.panel, k::plus, true, false);
        assert_eq!(h.panel.font_size(), 12);
        assert!(t.chrome.width() > width);
        h.panel.set_font_size(1000);
        assert_eq!(h.panel.font_size(), 32);
        h.panel.set_font_size(-100);
        assert_eq!(h.panel.font_size(), 7);
        key(&h.panel, k::_0, true, false);
        assert_eq!(t.chrome.width(), width);
    });
}
#[test]
fn test_big_file_draw_is_cheap() {
    run(|| {
        let h = Harness::new();
        let t = h.open("a.txt", &"row text\n".repeat(65000));
        pump(50);
        let start = Instant::now();
        let mut at = t.buffer.iter_at_line(60000);
        t.view.scroll_to_iter(&mut at, 0.0, true, 0.0, 0.5);
        pump(50);
        t.chrome.update_labels();
        assert!(start.elapsed().as_millis() < 1000);
        assert!(!t.buffer.is_modified());
        assert!(t.chrome.painted_lines() < 100);
    });
}
#[test]
fn test_modified_stays_false_and_find_works() {
    run(|| {
        let h = Harness::new();
        let t = h.open("a.py", "def f():\n    return 1\n");
        h.settled();
        h.panel.zoom(2);
        h.panel.set_chrome(
            &[("gutter_fg".into(), "#ffffff".into())]
                .into_iter()
                .collect(),
        );
        assert!(!t.buffer.is_modified());
        h.panel.search_entry().set_text("return");
        h.panel.find(false, false);
        assert_eq!(selected(&t), "return");
    });
}
#[test]
fn test_header_tab_strip_geometry_and_pixels() {
    run(|| {
        let h = Harness::new();
        h.window.resize(900, 600);
        let first = h.open("a.txt", "a");
        let second = h.open("b.txt", "b");
        h.panel.notebook().set_current_page(Some(0));
        for id in ["impro-dark", "impro-light"] {
            let theme = impro_core::themes::get_theme(Some(id));
            impro_ui::apply_style(Some(theme)).unwrap();
            h.panel.apply_theme(theme);
            pump(80);
            let (hx, hy) = first
                .header
                .widget
                .translate_coordinates(&h.window, 0, 0)
                .unwrap();
            // A 32 px bar; tabs as wide as their title.
            assert_eq!(first.header.widget.allocated_height(), 32);
            assert_eq!(first.header.widget.width_request(), -1);
            assert!(first.header.widget.allocated_width() < 200);
            assert_eq!(
                first
                    .page
                    .translate_coordinates(&h.panel.notebook(), 0, 0)
                    .unwrap()
                    .1,
                32
            );
            let (sx, _) = second
                .header
                .widget
                .translate_coordinates(&h.window, 0, 0)
                .unwrap();
            let image = pixels(&h.window);
            let width = second.header.widget.allocated_width();
            // The active tab is in the editor colour down to the editor: no line under it.
            assert_eq!(pixel(&image, hx + 8, hy + 31), rgb(&theme.ui["bg"]));
            // An inactive tab shows the bar's colour over the bar's bottom line.
            assert_eq!(pixel(&image, sx + 8, hy + 2), rgb(&theme.ui["sidebar_bg"]));
            assert_eq!(pixel(&image, sx + 8, hy + 31), rgb(&theme.ui["border"]));
            // The bar continues past the last tab, line included.
            assert_eq!(
                pixel(&image, sx + width + 20, hy + 2),
                rgb(&theme.ui["sidebar_bg"])
            );
            assert_eq!(
                pixel(&image, sx + width + 20, hy + 31),
                rgb(&theme.ui["border"])
            );
        }
    });
}
#[test]
fn test_close_on_hover_edges_follow_the_active_tab_and_dirty_dot() {
    run(|| {
        let h = Harness::new();
        let first = h.open("a.txt", "a");
        let second = h.open("b.txt", "b");
        let third = h.open("c.txt", "c");
        pump(50);
        let opacity = |t: &impro_editor::EditorTab| {
            t.header
                .close
                .style_context()
                .style_property_for_state("opacity", t.header.close.state_flags())
                .get::<f64>()
                .unwrap()
        };
        // As in Zed, the close button shows only while the pointer is over a tab, the
        // active one included.
        assert_eq!(opacity(&first), 0.0);
        assert_eq!(opacity(&third), 0.0);
        first.header.widget.emit_by_name::<bool>(
            "enter-notify-event",
            &[&gdk::Event::new(gdk::EventType::EnterNotify)],
        );
        assert_eq!(opacity(&first), 1.0);
        first.header.widget.emit_by_name::<bool>(
            "leave-notify-event",
            &[&gdk::Event::new(gdk::EventType::LeaveNotify)],
        );
        assert_eq!(opacity(&first), 0.0);
        let edges = |t: &impro_editor::EditorTab| {
            let context = t.header.inner.style_context();
            (
                context.has_class("edge-left"),
                context.has_class("edge-right"),
                context.has_class("active"),
            )
        };
        // The third (last) tab is active: edges on both sides; tabs left of it edged left,
        // the first tab without a left edge.
        assert_eq!(edges(&third), (true, true, true));
        assert_eq!(edges(&second), (true, false, false));
        assert_eq!(edges(&first), (false, false, false));
        h.panel.notebook().set_current_page(Some(1));
        pump(20);
        assert_eq!(edges(&first), (false, false, false));
        assert_eq!(edges(&second), (true, true, true));
        assert_eq!(edges(&third), (false, true, false));
        h.panel.notebook().set_current_page(Some(0));
        pump(20);
        assert_eq!(edges(&first), (false, true, true));
        assert_eq!(edges(&second), (false, true, false));
        // Unsaved changes: a dot before the title, which itself stays the file name.
        assert!(!first.header.is_dirty());
        replace(&first, "changed");
        assert!(first.header.is_dirty());
        assert_eq!(first.header.label.text(), "a.txt");
    });
}
#[test]
fn test_tab_titles_stay_whole_and_reorder_middle_close() {
    run(|| {
        let h = Harness::new();
        let mut tabs = Vec::new();
        for i in 0..8 {
            tabs.push(h.open(&format!("long-file-{i}.txt"), "x"));
        }
        let long = h.open(&format!("{}.txt", "x".repeat(40)), "x");
        pump(50);
        for t in &tabs {
            assert_eq!(t.header.label.ellipsize(), pango::EllipsizeMode::None);
            assert_eq!(t.header.widget.width_request(), -1);
        }
        // Only titles longer than 32 characters are cut.
        assert_eq!(long.header.label.ellipsize(), pango::EllipsizeMode::End);
        assert_eq!(long.header.label.width_chars(), 32);
        h.panel.notebook().reorder_child(&tabs[7].page, Some(0));
        h.answer(Response::Discard);
        assert!(h.close(&tabs[0]));
        assert_eq!(h.panel.notebook().n_pages(), 8);
    });
}
#[test]
fn test_editor_reaches_the_bottom_edge_and_the_status_stays_hidden() {
    run(|| {
        let h = Harness::new();
        let t = h.open("a.txt", &"text\n".repeat(100));
        for size in [7, 11, 32] {
            for find in [false, true] {
                h.panel.set_font_size(size);
                h.panel.search_bar().set_search_mode(find);
                h.window.show_all();
                pump(80);
                // The status is kept up to date but never shown: no strip is reserved for it,
                // the editor (and its horizontal scrollbar) run to the bottom edge.
                let status = h.panel.status();
                assert!(!status.widget.is_visible());
                assert!(!status.widget.is_mapped());
                assert_eq!(h.panel.stack().margin_bottom(), 0);
                assert!(status.text().starts_with("Ln 1, Col 1"));
                assert!(!t.buffer.is_modified());
            }
        }
    });
}
#[test]
fn test_gutter_defaults_roles_gap_and_toggles_survive_show_all() {
    run(|| {
        let h = Harness::new();
        let t = h.open("a.txt", "a\nb\nc");
        h.panel.set_line_numbers(false);
        h.panel.set_highlight_line(false);
        h.window.show_all();
        pump(30);
        assert_eq!(t.chrome.width(), 0);
        assert!(tagged(&t, &t.chrome.line_tag()).is_empty());
        h.panel.set_line_numbers(true);
        h.panel.set_highlight_line(true);
        assert!(t.chrome.width() > 0);
    });
}
#[test]
fn test_indent_changes_insertion_unindent_and_tab_stops() {
    run(|| {
        let h = Harness::new();
        let t = h.open("a.txt", "");
        h.panel.edit("tab");
        assert_eq!(t.text(), "    ");
        h.panel.set_indent(false, 2).unwrap();
        let width = t.view.tabs().unwrap().tab(0).1;
        h.panel.edit("tab");
        assert_eq!(t.text(), "      ");
        h.panel.edit("unindent");
        assert_eq!(t.text(), "    ");
        h.panel.set_indent(true, 8).unwrap();
        assert!(t.view.tabs().unwrap().tab(0).1 > width);
        h.panel.edit("tab");
        assert_eq!(t.text(), "    \t");
        assert!(h.panel.set_indent(false, 0).is_err());
    });
}
#[test]
fn test_tab_moves_selected_lines_and_never_removes_them() {
    run(|| {
        let h = Harness::new();
        let text = "one\n\n  two\nthree\n";
        let t = h.open("a.txt", text);
        let select = |caret: i32, other: i32| {
            let b = &t.buffer;
            b.select_range(&b.iter_at_offset(caret), &b.iter_at_offset(other));
        };
        // From inside the first line into the third one, in both directions.
        for (caret, other) in [(1, 8), (8, 1)] {
            select(caret, other);
            key(&h.panel, k::Tab, false, false);
            assert_eq!(t.text(), "    one\n\n      two\nthree\n");
            assert_eq!(selected(&t), "ne\n\n      t");
            key(&h.panel, k::Tab, false, false);
            assert_eq!(t.text(), "        one\n\n          two\nthree\n");
            key(&h.panel, k::ISO_Left_Tab, false, true);
            key(&h.panel, k::ISO_Left_Tab, false, true);
            assert_eq!(t.text(), text);
            assert_eq!(selected(&t), "ne\n\n  t");
            assert_eq!(t.cursor() == 1, caret == 1);
        }
        // One step for undo.
        key(&h.panel, k::Tab, false, false);
        t.undo(false);
        assert_eq!(t.text(), text);
        // A line that is only touched at its start does not count, and a part of a line is
        // enough to move the whole line.
        select(0, 4);
        key(&h.panel, k::Tab, false, false);
        assert_eq!(t.text(), "    one\n\n  two\nthree\n");
        assert_eq!(selected(&t), "    one\n");
        t.undo(false);
        select(12, 14);
        key(&h.panel, k::Tab, false, false);
        assert_eq!(t.text(), "one\n\n  two\n    three\n");
        assert_eq!(selected(&t), "hr");
        t.undo(false);
        h.panel.set_indent(true, 8).unwrap();
        select(0, 10);
        key(&h.panel, k::Tab, false, false);
        assert_eq!(t.text(), "\tone\n\n\t  two\nthree\n");
    });
}
#[test]
fn test_unindent_and_comment_keep_caret_and_selection() {
    run(|| {
        let h = Harness::new();
        let t = h.open("a.py", "        word\nlast\n");
        t.buffer.place_cursor(&t.buffer.iter_at_offset(10));
        key(&h.panel, k::ISO_Left_Tab, false, true);
        assert_eq!(t.text(), "    word\nlast\n");
        assert_eq!(t.cursor(), 6);
        key(&h.panel, k::slash, true, false);
        assert_eq!(t.text(), "    # word\nlast\n");
        assert_eq!(t.cursor(), 8);
        // Nothing to take away: no edit, no step for undo.
        let steps = t.history_len();
        t.buffer.place_cursor(&t.buffer.iter_at_line(1));
        key(&h.panel, k::ISO_Left_Tab, false, true);
        assert_eq!(t.history_len(), steps);
        t.buffer
            .select_range(&t.buffer.start_iter(), &t.buffer.end_iter());
        for expected in ["    # # word\n# last\n", "    # word\nlast\n"] {
            key(&h.panel, k::slash, true, false);
            assert_eq!(t.text(), expected);
        }
    });
}
#[test]
fn test_partners_appear_only_where_they_help_and_backspace_takes_both() {
    run(|| {
        let h = Harness::new();
        h.panel.set_auto_pair(true);
        // Types the keys as the text view would; `<` stands for Backspace.
        let typed = |t: &impro_editor::EditorTab, text: &str, caret: i32, keys: &str| {
            replace(t, text);
            let b = &t.buffer;
            b.place_cursor(&b.iter_at_offset(caret));
            for c in keys.chars() {
                if c == '<' {
                    if !key(&h.panel, k::BackSpace, false, false) {
                        let mut at = b.iter_at_offset(t.cursor());
                        b.backspace(&mut at, true, true);
                    }
                } else if !key(&h.panel, gdk::keys::Key::from_unicode(c), false, false) {
                    b.insert_at_cursor(&c.to_string());
                }
            }
            t.text()
        };
        let t = h.open("a.txt", "");
        for (text, caret, keys, expected) in [
            ("", 0, "don't stop", "don't stop"),
            ("", 0, "5 o'clock isn't", "5 o'clock isn't"),
            ("foo", 0, "bar(", "bar(foo"),
            ("foo", 0, "\"", "\"foo"),
            ("", 0, "\"\"\"", "\"\"\""),
            ("", 0, "f(\"x\", [1", "f(\"x\", [1])"),
            ("", 0, "x = 'a'", "x = 'a'"),
            ("", 0, "\\\"", "\\\""),
            // Backspace takes the partner along, also after something in between is gone.
            ("", 0, "(<", ""),
            ("", 0, "[{<", "[]"),
            ("", 0, "(ab<<<", ""),
            ("", 0, "'<", ""),
            // A pair somebody typed keeps its second half.
            ("()", 1, "<", ")"),
            ("f(a)", 3, "<", "f()"),
            ("\"a\"", 0, "<", "\"a\""),
        ] {
            assert_eq!(typed(&t, text, caret, keys), expected, "{text} + {keys}");
        }
        t.undo(false);
        let rust = h.open("a.rs", "");
        assert_eq!(typed(&rust, "", 0, "&'a str"), "&'a str");
        assert_eq!(typed(&rust, "", 0, "(\"a"), "(\"a\")");
    });
}
#[test]
fn test_auto_pair_default_toggle_skip_selection_and_undo() {
    run(|| {
        let h = Harness::new();
        let t = h.open("a.txt", "");
        assert!(!h.panel.auto_pair());
        h.panel.set_auto_pair(true);
        key(&h.panel, k::parenleft, false, false);
        assert_eq!(t.text(), "()");
        assert_eq!(t.cursor(), 1);
        key(&h.panel, k::parenright, false, false);
        assert_eq!(t.text(), "()");
        assert_eq!(t.cursor(), 2);
        t.buffer
            .select_range(&t.buffer.start_iter(), &t.buffer.end_iter());
        key(&h.panel, k::bracketleft, false, false);
        assert_eq!(t.text(), "[()]");
        assert_eq!(selected(&t), "()");
        t.undo(false);
        assert_eq!(t.text(), "()");
    });
}
#[test]
fn test_markdown_defaults_readable_width_and_new_tab_preview() {
    run(|| {
        let h = Harness::new();
        h.open("a.md", "# Title");
        assert!(h.panel.md_readable_width());
        assert_eq!(h.panel.markdown_mode(None), Some("preview"));
        h.panel.set_md_live_preview(false);
        h.panel.set_md_readable_width(false);
        h.open("b.md", "# B");
        assert_eq!(h.panel.markdown_mode(None), Some("source"));
    });
}
#[test]
fn test_close_reflow_motion_and_reduced_motion() {
    run(|| {
        let h = Harness::new();
        let a = h.open("a.txt", "a");
        h.open("b.txt", "b");
        assert!(h.close(&a));
        pump(350);
        assert!(h
            .panel
            .tabs()
            .iter()
            .all(|t| t.header.widget.margin_start() == 0));
    });
}
#[test]
fn test_component_css_parses_every_theme() {
    run(|| {
        for theme in impro_core::themes::themes() {
            let provider = gtk::CssProvider::new();
            provider
                .load_from_data(impro_editor::css(&theme.ui).as_bytes())
                .unwrap();
        }
    });
}
#[test]
fn test_closing_find_gives_the_keyboard_back_to_the_text() {
    run(|| {
        let h = Harness::new();
        let t = h.open("a.txt", "one two");
        h.window.show_all();
        h.panel.focus_find();
        pump(30);
        assert!(!t.view.is_focus());
        h.panel.search_entry().set_text("two");
        h.panel.find(false, false);
        h.panel.search_bar().set_search_mode(false);
        assert!(t.view.is_focus());
        // The hit stays selected.
        assert!(t.buffer.has_selection());
        // Closing the bar does not take the keyboard from anything else.
        h.panel.focus_find();
        t.view.grab_focus();
        let other = gtk::Button::new();
        h.panel.pack_start(&other, false, false, 0);
        other.show();
        other.grab_focus();
        h.panel.search_bar().set_search_mode(false);
        assert!(other.is_focus());
    });
}
#[test]
fn test_empty_font_name_keeps_the_code_font_in_open_tabs() {
    run(|| {
        let h = Harness::new();
        let t = h.open("a.txt", "one");
        let css = || t.chrome.provider().to_str().to_string();
        let before = css();
        assert!(!before.contains("font-family"), "{before}");
        // What a change of the theme does when no font is chosen in the settings.
        h.panel.set_font_family(Some(""));
        assert_eq!(css(), before);
        h.panel.set_font_family(Some("Consolas"));
        assert!(css().contains("Consolas"));
        h.panel.set_font_family(Some(""));
        assert_eq!(css(), before);
    });
}
#[test]
fn test_undo_takes_words_and_shows_the_place() {
    run(|| {
        let h = Harness::new();
        let t = h.open("a.txt", "");
        let typed = |text: &str| {
            for c in text.chars() {
                let letter = c.to_string();
                t.view.emit_by_name::<()>("insert-at-cursor", &[&letter]);
            }
        };
        typed("two words");
        for left in ["two ", ""] {
            t.undo(false);
            assert_eq!(t.text(), left);
        }
        for back in ["two ", "two words"] {
            t.undo(true);
            assert_eq!(t.text(), back);
        }
        // A save is a place to come back to.
        assert!(h.save());
        typed("!?");
        t.undo(false);
        assert_eq!(t.text(), "two words");
        assert!(!h.panel.has_unsaved());
        // Letters deleted in one go come back in one go, but not together with typed ones.
        for _ in 0..5 {
            t.view.emit_by_name::<()>("backspace", &[]);
        }
        typed("x");
        assert_eq!(t.text(), "two x");
        for left in ["two ", "two words"] {
            t.undo(false);
            assert_eq!(t.text(), left);
        }
        // Typing over a selection, and in another place.
        t.buffer
            .select_range(&t.buffer.iter_at_offset(4), &t.buffer.end_iter());
        t.buffer.begin_user_action();
        t.buffer.delete_selection(true, true);
        typed("l");
        t.buffer.end_user_action();
        typed("ines");
        t.buffer.place_cursor(&t.buffer.start_iter());
        typed("a");
        assert_eq!(t.text(), "atwo lines");
        for left in ["two lines", "two words"] {
            t.undo(false);
            assert_eq!(t.text(), left);
        }
        // The view goes to where something was undone.
        let t = h.open("long.txt", &"line\n".repeat(400));
        h.window.show_all();
        pump(60);
        t.view.grab_focus();
        t.view.emit_by_name::<()>("insert-at-cursor", &[&"new "]);
        let scroll = t.source_scroll.vadjustment();
        let bar = t.source_scroll.vscrollbar().unwrap();
        poll(|| {
            let end = scroll.upper();
            bar.emit_by_name::<bool>("change-value", &[&gtk::ScrollType::Jump, &end]);
            pump(60);
            scroll.value() > 1000.0
        });
        t.undo(false);
        poll(|| scroll.value() < 100.0);
    });
}
