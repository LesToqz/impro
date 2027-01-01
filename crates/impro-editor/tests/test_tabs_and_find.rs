//! The row of tabs, find in the file, and what goes along with zoom, modes and deleted files.
mod common;
use common::*;
use gdk::keys::constants as k;
use gtk::prelude::*;
use impro_editor::{EditorTab, Response};
use std::{cell::Cell, rc::Rc};

fn names(h: &Harness) -> Vec<String> {
    let mut tabs: Vec<_> = h
        .panel
        .tabs()
        .iter()
        .map(|t| {
            (
                h.panel.notebook().page_num(&t.page),
                t.header.label.text().to_string(),
            )
        })
        .collect();
    tabs.sort();
    tabs.into_iter().map(|(_, name)| name).collect()
}
fn choose(menu: &gtk::Menu, label: &str) {
    let item = item(menu, label);
    assert!(item.is_sensitive(), "{label}");
    item.activate();
    pump(30);
}
fn item(menu: &gtk::Menu, label: &str) -> gtk::MenuItem {
    let items = menu.children().into_iter();
    items
        .filter_map(|item| item.downcast::<gtk::MenuItem>().ok())
        .find(|item| impro_chrome::menu_entry_texts(item).0 == label)
        .unwrap_or_else(|| panic!("no {label}"))
}
fn in_view(h: &Harness, t: &EditorTab) -> bool {
    let bar = h.panel.tab_strip().0.hadjustment();
    let place = t.header.widget.allocation();
    f64::from(place.x()) >= bar.value() - 0.5
        && f64::from(place.x() + place.width()) <= bar.value() + bar.page_size() + 0.5
}
fn marked(t: &EditorTab) -> Vec<String> {
    let tag = t.buffer.tag_table().unwrap().lookup("impro-find");
    let Some(tag) = tag else {
        return Vec::new();
    };
    let mut found = Vec::new();
    let mut at = t.buffer.start_iter();
    loop {
        if at.starts_tag(Some(&tag)) {
            let start = at;
            at.forward_to_tag_toggle(Some(&tag));
            found.push(t.buffer.text(&start, &at, true).unwrap().to_string());
        } else if !at.forward_to_tag_toggle(Some(&tag)) {
            return found;
        }
    }
}
fn selection(t: &EditorTab) -> Option<(i32, i32)> {
    let bounds = t.buffer.selection_bounds();
    bounds.map(|(a, z)| (a.offset(), z.offset()))
}

#[test]
fn the_menu_of_a_tab_closes_tabs() {
    run(|| {
        let h = Harness::new();
        for name in ["a.txt", "b.txt", "c.txt", "d.txt"] {
            h.open(name, "x");
        }
        h.panel
            .add_view_tab("page", "page", &gtk::Entry::new(), None, None);
        let b = h.panel.tab_for_path(h.dir.path().join("b.txt")).unwrap();
        let menu = |t: &EditorTab| h.panel.tab_menu(t.page.upcast_ref());
        choose(&menu(&b), "Close Tabs to the Right");
        assert_eq!(names(&h), ["a.txt", "b.txt"]);
        assert!(!h.panel.has_view_tab("page"));
        assert!(!item(&menu(&b), "Close Tabs to the Right").is_sensitive());
        choose(&menu(&b), "Close Others");
        assert_eq!(names(&h), ["b.txt"]);
        assert!(!item(&menu(&b), "Close Others").is_sensitive());
        let c = h.open("c.txt", "x");
        choose(&menu(&b), "Close");
        assert_eq!(names(&h), ["c.txt"]);
        // A file with changes that the person keeps ends the round.
        h.open("e.txt", "x");
        replace(&c, "changed");
        choose(&menu(&c), "Close All");
        assert_eq!(names(&h), ["c.txt", "e.txt"]);
        h.answer(Response::Discard);
        choose(&menu(&c), "Close All");
        assert!(h.panel.tabs().is_empty());
        // The menu of a page has no path to copy.
        let page = gtk::Entry::new();
        h.panel.add_view_tab("page", "page", &page, None, None);
        assert_eq!(h.panel.tab_menu(page.upcast_ref()).children().len(), 4);
    });
}
#[test]
fn tabs_move_without_changing_the_file() {
    run(|| {
        let h = Harness::new();
        let first = h.open("first-file.txt", "x");
        pump(60);
        let (scroll, [left, right]) = h.panel.tab_strip();
        assert!(!left.is_visible() && !right.is_visible());
        let mut last = first.clone();
        for i in 0..9 {
            last = h.open(&format!("another-file-{i}.txt"), "x");
        }
        pump(60);
        // All tabs do not fit in 500 pixels. The new one is in view.
        assert!(left.is_visible() && right.is_visible());
        assert!(in_view(&h, &last) && !in_view(&h, &first));
        assert!(left.is_sensitive() && !right.is_sensitive());
        let bar = scroll.hadjustment();
        for _ in 0..12 {
            let before = bar.value();
            left.clicked();
            pump(20);
            assert!(bar.value() < before || before == 0.0);
        }
        assert!(in_view(&h, &first));
        assert!(!left.is_sensitive() && right.is_sensitive());
        assert!(Rc::ptr_eq(&h.panel.current_tab().unwrap(), &last));
        // The wheel does the same.
        let wheel = |down: bool| {
            use glib::translate::*;
            let mut event = gdk::Event::new(gdk::EventType::Scroll);
            unsafe {
                let raw: *mut gdk::ffi::GdkEvent = event.to_glib_none_mut().0;
                (*raw).scroll.direction = if down {
                    gdk::ffi::GDK_SCROLL_DOWN
                } else {
                    gdk::ffi::GDK_SCROLL_UP
                };
            }
            assert!(scroll.emit_by_name::<bool>("scroll-event", &[&event]));
            pump(20);
        };
        wheel(true);
        assert!(bar.value() > 0.0);
        wheel(false);
        assert_eq!(bar.value(), 0.0);
        assert!(Rc::ptr_eq(&h.panel.current_tab().unwrap(), &last));
        // Going to a file brings its tab into view; closing the files hides the arrows.
        h.panel.notebook().set_current_page(Some(5));
        pump(40);
        assert!(in_view(&h, &h.panel.current_tab().unwrap()));
        choose(&h.panel.tab_menu(first.page.upcast_ref()), "Close Others");
        pump(300);
        assert!(!left.is_visible() && !right.is_visible());
        assert!(in_view(&h, &first));
    });
}
#[test]
fn a_press_goes_to_the_file_and_reordering_keeps_tabs_and_pages_together() {
    run(|| {
        let h = Harness::new();
        let a = h.open("a.txt", "x");
        let b = h.open("b.txt", "x");
        let press = || {
            use glib::translate::*;
            let mut event = gdk::Event::new(gdk::EventType::ButtonPress);
            unsafe {
                let raw: *mut gdk::ffi::GdkEvent = event.to_glib_none_mut().0;
                (*raw).button.button = 1;
            }
            event
        };
        a.header
            .widget
            .emit_by_name::<bool>("button-press-event", &[&press()]);
        assert!(Rc::ptr_eq(&h.panel.current_tab().unwrap(), &a));
        pump(20);
        assert!(a.view.is_focus());
        h.panel.notebook().reorder_child(&a.page, Some(1));
        pump(40);
        assert_eq!(names(&h), ["b.txt", "a.txt"]);
        let x = |t: &EditorTab| t.header.widget.allocation().x();
        assert!(x(&b) < x(&a));
    });
}
#[test]
fn find_marks_and_counts_every_hit() {
    run(|| {
        let h = Harness::new();
        let t = h.open("a.txt", "one two One\nthree ONE");
        h.panel.focus_find();
        assert_eq!(h.panel.find_status(), "");
        h.panel.search_entry().set_text("one");
        h.panel.find(false, true);
        assert_eq!(h.panel.find_status(), "1 of 3");
        assert_eq!(marked(&t), ["one", "One", "ONE"]);
        assert_eq!(selection(&t), Some((0, 3)));
        let entry = h.panel.search_entry();
        let press = |key, shift: bool| {
            let mut event = gdk::Event::new(gdk::EventType::KeyPress);
            unsafe {
                use glib::translate::*;
                let raw: *mut gdk::ffi::GdkEvent = event.to_glib_none_mut().0;
                let key: gdk::keys::Key = key;
                (*raw).key.keyval = *key;
                (*raw).key.state = if shift { gdk::ffi::GDK_SHIFT_MASK } else { 0 };
            }
            entry.emit_by_name::<bool>("key-press-event", &[&event])
        };
        // Backwards, around the start.
        assert!(press(k::Return, true));
        assert_eq!(h.panel.find_status(), "3 of 3");
        assert!(press(k::F3, false));
        assert_eq!(h.panel.find_status(), "1 of 3");
        assert!(press(k::F3, true));
        assert_eq!(h.panel.find_status(), "3 of 3");
        // F3 works in the text too.
        assert!(key(&h.panel, k::F3, false, false));
        assert_eq!(selection(&t), Some((0, 3)));
        // Typing counts again.
        t.buffer.insert(&mut t.buffer.end_iter(), " one");
        poll(|| h.panel.find_status().ends_with("4"));
        assert_eq!(marked(&t).len(), 4);
        entry.set_text("absent");
        h.panel.find(false, true);
        assert_eq!(h.panel.find_status(), "No results");
        assert!(entry.style_context().has_class("error"));
        assert!(marked(&t).is_empty());
        // Another file has its own hits, and the marks go with the bar.
        entry.set_text("two");
        h.panel.find(false, true);
        assert!(!entry.style_context().has_class("error"));
        let other = h.open("b.txt", "two two");
        pump(20);
        assert_eq!(h.panel.find_status(), "2 results");
        assert_eq!(marked(&other).len(), 2);
        assert!(marked(&t).is_empty());
        h.panel.search_bar().set_search_mode(false);
        assert!(marked(&other).is_empty());
        assert!(!other.buffer.is_modified());
        // Without the bar F3 still goes to the next hit.
        assert!(key(&h.panel, k::F3, false, false));
        let at = selection(&other);
        assert!(at.is_some());
        assert!(marked(&other).is_empty());
        // The bar can close before the search for the typed word starts: F3 looks for that word.
        h.panel.focus_find();
        entry.set_text("absent");
        h.panel.search_bar().set_search_mode(false);
        assert!(key(&h.panel, k::F3, false, false));
        // Nothing is found, so the bar comes back and says it.
        assert!(h.panel.search_bar().is_search_mode());
        assert_eq!(entry.text(), "absent");
        // Typing replaces the word, also after Ctrl+F in the open bar.
        assert_eq!(entry.selection_bounds(), Some((0, 6)));
        entry.set_position(-1);
        h.panel.focus_find();
        assert_eq!(entry.selection_bounds(), Some((0, 6)));
        assert_eq!(h.panel.find_status(), "No results");
        // The caret stays; the selected word in the bar is the only selection.
        assert_eq!(Some(other.cursor()), at.map(|at| at.0));
    });
}
#[test]
fn line_numbers_zoom_with_the_text() {
    run(|| {
        let h = Harness::new();
        let t = h.open("a.txt", "one\ntwo");
        let usual = t.chrome.digit_size();
        h.panel.set_font_size(22);
        pump(20);
        let large = t.chrome.digit_size();
        assert!((large.1 - usual.1 * 2).abs() <= 2, "{usual:?} {large:?}");
        assert!(large.0 > usual.0);
        h.panel.set_font_size(11);
        pump(20);
        assert_eq!(t.chrome.digit_size(), usual);
    });
}
#[test]
fn a_deleted_file_closes_without_a_question_unless_it_has_changes() {
    run(|| {
        let h = Harness::new();
        let asked = Rc::new(Cell::new(0));
        let count = asked.clone();
        h.panel.set_dialog_hook(Some(Rc::new(move |_, _| {
            count.set(count.get() + 1);
            Response::Save
        })));
        let t = h.open("a.txt", "text");
        let path = t.path();
        std::fs::remove_file(&path).unwrap();
        h.panel.on_path_deleted(&path);
        assert!(!h.panel.has_unsaved());
        // Neither saving everything nor quitting brings it back.
        assert!(h.save_all());
        assert!(result(|done| h.panel.request_quit(done)));
        assert!(h.close(&t));
        assert_eq!(asked.get(), 0);
        assert!(!path.exists());
        let t = h.open("b.txt", "text");
        replace(&t, "not saved");
        std::fs::remove_file(t.path()).unwrap();
        h.panel.on_path_deleted(t.path());
        assert!(h.panel.has_unsaved());
        assert!(h.close(&t));
        assert_eq!(asked.get(), 1);
        assert_eq!(std::fs::read_to_string(t.path()).unwrap(), "not saved");
    });
}
#[test]
fn preview_and_code_show_the_same_place() {
    run(|| {
        let h = Harness::new();
        let text: String = (0..150)
            .map(|i| format!("## Heading {i}\n\nA paragraph with some **words** in it.\n\n"))
            .collect();
        let t = h.open("a.md", &text);
        t.set_markdown_mode("source");
        pump(300);
        let bar = t.source_scroll.vadjustment();
        bar.set_value(bar.upper() / 2.0);
        pump(100);
        let top = || {
            let y = t.view.visible_rect().y();
            t.view.line_at_y(y).0.line()
        };
        let line = top();
        assert!(line > 100);
        for mode in ["preview", "source"] {
            t.set_markdown_mode(mode);
            pump(1500);
            assert!((top() - line).abs() <= 2, "{mode}: {} for {line}", top());
        }
        // The caret stays where it is on the screen.
        let caret = t.buffer.iter_at_line(line + 6);
        t.buffer.place_cursor(&caret);
        let height = || {
            let at = t.buffer.iter_at_offset(t.cursor());
            t.view.iter_location(&at).y() - t.view.visible_rect().y()
        };
        let before = height();
        t.set_markdown_mode("preview");
        pump(1500);
        assert!((height() - before).abs() <= 2, "{} for {before}", height());
    });
}
/// The text of a large file is fetched in steps. What the find bar says is right all the same.
#[test]
fn find_in_large_files() {
    run(|| {
        let h = Harness::new();
        let line = "value = f(1, \"\u{e9}\u{1f600}\")  # Note\n";
        let a = h.open("a.py", &line.repeat(8000));
        h.settled();
        a.buffer.place_cursor(&a.buffer.start_iter());
        h.panel.focus_find();
        // The first letters come before the text is there.
        let entry = h.panel.search_entry();
        entry.set_text("note");
        h.panel.find(false, true);
        assert_eq!(h.panel.find_status(), "1 of 8000");
        assert_eq!(selection(&a), Some((22, 26)));
        assert_eq!(marked(&a)[0], "Note");
        // Another change comes while the text is fetched once more.
        let last = |t: &EditorTab, text: &str| {
            t.buffer.insert(&mut t.buffer.end_iter(), text);
        };
        last(&a, "note ");
        pump(160);
        last(&a, "NOTE");
        poll(|| h.panel.find_status().contains("8002"));
        h.panel.find(true, false);
        assert_eq!(h.panel.find_status(), "8002 of 8002");
        let end = a.buffer.char_count();
        assert_eq!(selection(&a), Some((end - 4, end)));

        // The hits of one file are never those of another one.
        let b = h.open("b.py", &line.repeat(4000));
        assert_ne!(h.panel.find_status(), "8002 of 8002");
        assert!(marked(&a).is_empty());
        poll(|| h.panel.find_status() == "4000 results");
        assert!(!marked(&b).is_empty());
        // The bar closes while the text is fetched.
        last(&b, " note");
        pump(155);
        h.panel.search_bar().set_search_mode(false);
        pump(100);
        assert_eq!(h.panel.find_status(), "");
        assert!(marked(&b).is_empty());
        // Without the bar F3 goes to the next hit.
        b.buffer.place_cursor(&b.buffer.end_iter());
        assert!(key(&h.panel, k::F3, false, true));
        let end = b.buffer.char_count();
        assert_eq!(selection(&b), Some((end - 4, end)));
    });
}
