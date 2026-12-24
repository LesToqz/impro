mod common;
use common::*;
use gtk::prelude::*;
use impro_editor::Response;
use std::{cell::Cell, rc::Rc};

#[test]
fn chunked_unicode_load_completes_before_callbacks_and_save() {
    run(|| {
        let h = Harness::new();
        let path = h.dir.path().join("unicode.py");
        let source = "value = '😀 café'\r\n".repeat(10000);
        std::fs::write(&path, &source).unwrap();
        let expected = Rc::new(source.replace("\r\n", "\n"));
        let observed_prefix = Rc::new(Cell::new(false));
        let duplicate_done = Rc::new(Cell::new(false));
        let saved = Rc::new(Cell::new(false));
        let prefix = observed_prefix.clone();
        let duplicate = duplicate_done.clone();
        let save_done = saved.clone();
        let wanted = expected.clone();
        h.panel.connect_current_file_changed(move |panel, path| {
            if let Some(path) = path {
                let tab = panel.current_tab().unwrap();
                assert!(tab.buffer.char_count() < wanted.chars().count() as i32);
                assert!(!tab.buffer.is_modified());
                prefix.set(true);
                let wanted = wanted.clone();
                let duplicate = duplicate.clone();
                panel.open_file_with(path, move |tab| {
                    let tab = tab.unwrap();
                    assert_eq!(tab.text(), *wanted);
                    assert_eq!(tab.history_len(), 0);
                    assert!(!tab.buffer.is_modified());
                    assert_eq!(tab.ending(), "CRLF");
                    // The caret stays at the start of a freshly opened file.
                    assert_eq!(tab.cursor(), 0);
                    duplicate.set(true);
                });
                let save_done = save_done.clone();
                panel.save_tab(&tab, move |ok| {
                    assert!(ok);
                    save_done.set(true);
                });
            }
        });
        h.panel.open_file(&path);
        poll(|| !h.panel.is_busy() && saved.get() && duplicate_done.get());
        assert!(observed_prefix.get());
        assert_eq!(std::fs::read_to_string(path).unwrap(), source);
        let tab = h.panel.current_tab().unwrap();
        assert_eq!(tab.text(), *expected);
        assert_eq!(tab.history_len(), 0);
        tab.buffer.begin_user_action();
        tab.buffer.insert_at_cursor("x");
        tab.buffer.end_user_action();
        assert_eq!(tab.history_len(), 1);
        tab.undo(false);
        assert_eq!(tab.text(), *expected);
        assert!(!tab.buffer.is_modified());
    });
}

#[test]
fn closing_a_published_prefix_releases_the_buffer() {
    run(|| {
        let h = Harness::new();
        h.answer(Response::Discard);
        let path = h.dir.path().join("large.py");
        std::fs::write(&path, "value = 123\n".repeat(100000)).unwrap();
        let closed = Rc::new(Cell::new(false));
        let seen = closed.clone();
        h.panel.connect_current_file_changed(move |panel, path| {
            if path.is_some() {
                let tab = panel.current_tab().unwrap();
                let weak = tab.buffer.downgrade();
                panel.close_tab(&tab, |ok| assert!(ok));
                let seen = seen.clone();
                glib::idle_add_local_full(glib::Priority::LOW, move || {
                    if weak.upgrade().is_none() {
                        seen.set(true);
                        glib::ControlFlow::Break
                    } else {
                        glib::ControlFlow::Continue
                    }
                });
            }
        });
        h.panel.open_file_with(&path, |tab| assert!(tab.is_none()));
        poll(|| !h.panel.is_busy() && closed.get());
        assert!(h.panel.tabs().is_empty());
    });
}

#[test]
fn language_detection_uses_the_complete_worker_first_line() {
    run(|| {
        let h = Harness::new();
        let text = format!(
            "#!/usr/bin/env {}python3\nvalue = 1\n",
            "FLAG=value ".repeat(600)
        );
        let tab = h.open("script", &text);
        assert_eq!(tab.language(), "Python");
        assert_eq!(tab.text(), text);
        assert_eq!(tab.history_len(), 0);
        assert!(!tab.buffer.is_modified());
    });
}

#[test]
fn a_large_file_can_be_edited_at_once() {
    run(|| {
        let h = Harness::new();
        let path = h.dir.path().join("large.txt");
        let source = "a line of ordinary text, about as long as this one\n".repeat(90_000);
        std::fs::write(&path, &source).unwrap();
        let ready = Rc::new(Cell::new(None));
        let shown = Rc::new(Cell::new(None));
        let seen = shown.clone();
        h.panel.connect_current_file_changed(move |_, path| {
            if path.is_some() && seen.get().is_none() {
                seen.set(Some(std::time::Instant::now()));
            }
        });
        let done = ready.clone();
        h.panel.open_file_with(&path, move |tab| {
            assert!(tab.unwrap().view.is_editable());
            done.set(Some(std::time::Instant::now()));
        });
        poll(|| ready.get().is_some());
        // Seconds even on a slow machine; it was most of a minute.
        let wait = ready.get().unwrap() - shown.get().unwrap();
        assert!(wait < std::time::Duration::from_secs(5), "{wait:?}");
        assert_eq!(h.panel.current_tab().unwrap().text(), source);
    });
}

#[test]
fn the_end_of_a_large_file_stays_in_view_while_gtk_measures_it() {
    run(|| {
        let h = Harness::new();
        h.window.set_default_size(800, 500);
        h.window.show_all();
        let tab = h.open("large.txt", &"a line of ordinary text\n".repeat(40_000));
        tab.view.grab_focus();
        let bottom = || {
            let rect = tab.view.visible_rect();
            tab.view.line_at_y(rect.y() + rect.height() - 2).0.line()
        };
        tab.view
            .emit_move_cursor(gtk::MovementStep::BufferEnds, 1, false);
        for _ in 0..4 {
            pump(300);
            assert!(bottom() >= 39_998, "{}", bottom());
        }
        // Scrolling away is respected.
        tab.view
            .emit_by_name::<bool>("scroll-event", &[&gdk::Event::new(gdk::EventType::Scroll)]);
        tab.view.vadjustment().unwrap().set_value(0.0);
        pump(600);
        assert!(bottom() < 100, "{}", bottom());
    });
}
