//! While the editor scrolls, its picture lies on a sheet on the graphics card (`impro_ui::layer`).
//! It has to look like the one that GTK paints.
#![cfg(windows)]
mod common;
#[path = "../../impro-ui/tests/common/screen.rs"]
mod screen;
use common::*;
use gtk::prelude::*;
use impro_editor::EditorTab;
use screen::Shot;
use std::rc::Rc;

struct Page {
    h: Harness,
    tab: Rc<EditorTab>,
}
impl Page {
    fn new(name: &str, text: &str, mode: Option<&'static str>) -> Self {
        let h = Harness::new();
        h.window.resize(900, 640);
        gtk::Settings::default()
            .unwrap()
            .set_gtk_cursor_blink(false);
        let tab = h.open(name, text);
        if let Some(mode) = mode {
            tab.set_markdown_mode(mode);
        }
        tab.view.grab_focus();
        h.settled();
        let page = Self { h, tab };
        // The graphics card is asked for with the first scroll at the latest.
        page.turn(1.0);
        pump(600);
        page.turn(3.0);
        page
    }
    fn turn(&self, notches: f64) {
        let none = gdk::ModifierType::empty();
        screen::turn(self.tab.view.upcast_ref(), notches, none);
        self.rest();
    }
    /// Until the text has stood still for some time, though not so long that the sheet goes.
    fn rest(&self) {
        let bar = self.tab.source_scroll.vadjustment();
        let mut last = -1.0;
        while std::mem::replace(&mut last, bar.value()) != bar.value() {
            pump(80);
        }
        self.h.settled();
    }
    /// The iterator of a line that is in view.
    fn line(&self, y: i32) -> gtk::TextIter {
        let seen = self.tab.view.visible_rect();
        self.tab.view.line_at_y(seen.y() + y).0
    }
    /// The window while the text is on the sheet. New rows of a large table may take longer than the
    /// sheet stays. With the next step it is back, and still has on it what it had.
    fn on_sheet(&self) -> Option<Shot> {
        for notches in [0.0, -0.4, 0.4, -0.4, 0.4] {
            if notches != 0.0 {
                self.turn(notches);
            }
            pump(60);
            let shown = Shot::take(&self.h.window, true);
            if shown != Shot::take(&self.h.window, false) {
                return Some(shown);
            }
        }
        None
    }
    fn compare(&self, changes: &[(&str, &dyn Fn())]) {
        let window = &self.h.window;
        if self.on_sheet().is_none() {
            eprintln!("no compositor for this: nothing to compare");
            return;
        }
        for (what, change) in changes {
            // The change comes while the text is on the sheet.
            self.turn(1.5);
            change();
            self.rest();
            let shown = self.on_sheet();
            let shown = shown.unwrap_or_else(|| panic!("{what}: no sheet"));
            pump(1_300);
            let painted = Shot::take(window, true);
            let below = Shot::take(window, false);
            assert_eq!(painted.difference(&below), None, "{what}: still there");
            assert_eq!(shown.difference(&painted), None, "{what}");
        }
    }
}

#[test]
fn code_looks_the_same_while_it_scrolls() {
    run(|| {
        let text: String = (0..200)
            .map(|n| {
                format!(
                    "/// Adds {n}.\nfn add_{n}(x: u32) -> u32 {{\n    let y = [x, {n}];\n    \
                     y.iter().sum::<u32>() // \"{n}\"\n}}\n\n"
                )
            })
            .collect();
        let page = Page::new("code.rs", &text, None);
        let buffer = &page.tab.buffer;
        page.compare(&[
            ("nothing", &|| ()),
            ("back", &|| page.turn(-2.5)),
            ("the caret in another line", &|| {
                buffer.place_cursor(&page.line(120));
            }),
            ("typing", &|| buffer.insert_at_cursor("typed ")),
            ("more lines", &|| buffer.insert_at_cursor("\n\n\n")),
            ("a selection", &|| {
                buffer.select_range(&page.line(60), &page.line(200));
            }),
            ("the end of the text", &|| page.turn(300.0)),
        ]);
    });
}
#[test]
fn markdown_looks_the_same_while_it_scrolls() {
    run(|| {
        let text: String = (0..60)
            .map(|n| {
                format!(
                    "## Section {n}\n\nSome *emphasis*, **strong text** and `code {n}`.\n\n\
                     - [ ] open {n}\n- [x] done\n\n> A quote\n\n\
                     ```rust\nfn section_{n}() {{}}\n```\n\n\
                     | key | value |\n| --- | ----- |\n| a | {n} |\n\n---\n\n"
                )
            })
            .collect();
        for mode in ["source", "preview"] {
            let page = Page::new("notes.md", &text, Some(mode));
            page.compare(&[
                (mode, &|| ()),
                ("back", &|| page.turn(-2.5)),
                ("a long way", &|| page.turn(20.0)),
                ("the caret in another line", &|| {
                    page.tab.buffer.place_cursor(&page.line(150));
                }),
            ]);
        }
    });
}
#[test]
fn a_large_table_looks_the_same_while_it_scrolls() {
    run(|| {
        // Its rows get their widgets when they come near, and lose them again.
        let mut text = String::from("# A table\n\n| a | b | c | d | e |\n");
        text += "| --- | :---: | ---: | --- | --- |\n";
        for n in 0..160 {
            let words = "words that need another line ".repeat(n % 4);
            text += &format!("| {n} | **b** {n} | `c{n}` | {words} | [[note {n}]] |\n");
        }
        text += "\nThe end.\n";
        let page = Page::new("table.md", &text, Some("preview"));
        page.compare(&[
            ("some rows", &|| ()),
            ("back", &|| page.turn(-2.5)),
            ("many rows", &|| {
                for _ in 0..12 {
                    page.turn(3.0);
                }
            }),
            ("up again", &|| page.turn(-9.0)),
            ("far down", &|| page.turn(60.0)),
            ("the end", &|| page.turn(300.0)),
        ]);
    });
}
