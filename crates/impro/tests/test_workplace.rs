//! Files, docks and terminals when the folder changes.
mod common;
use common::*;
use gtk::prelude::*;
use impro_core::{platform::canonicalize, process::has_children};
use std::time::{Duration, Instant};

#[test]
fn test_files_come_back_with_their_folder() {
    run(|| {
        let h = Harness::new();
        h.w.keep_workplace(true);
        let here = h.w.root();
        let other = tempfile::tempdir().unwrap();
        let there = canonicalize(other.path()).unwrap();
        let first = h.open("one.txt", "1\n").path();
        h.open("two.txt", "2\n");
        h.w.editor.open_file(&first);
        h.w.switch_folder(&there);
        poll(|| h.w.root() == there);
        assert!(h.w.editor.tabs().is_empty());
        std::fs::remove_file(here.join("two.txt")).unwrap();
        h.write("three.txt", "3\n");
        h.w.switch_folder(&here);
        poll(|| h.w.root() == here && h.w.editor.tabs().len() == 1 && !h.w.editor.is_busy());
        assert_eq!(h.w.editor.current_path(), Some(first));
    });
}

#[test]
fn test_unsaved_files_are_asked_about_before_the_folder_changes() {
    run(|| {
        let h = Harness::new();
        let here = h.w.root();
        let other = tempfile::tempdir().unwrap();
        let there = canonicalize(other.path()).unwrap();
        let tab = h.open("one.txt", "1\n");
        tab.buffer.set_text("not saved\n");
        // The person cancels.
        h.w.switch_folder(&there);
        for _ in 0..50 {
            drain();
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!((h.w.root(), h.w.editor.tabs().len()), (here, 1));
        assert_eq!(tab.text(), "not saved\n");
        h.w.editor
            .set_dialog_hook(Some(std::rc::Rc::new(|_, _| impro_editor::Response::Save)));
        h.w.switch_folder(&there);
        poll(|| h.w.root() == there);
        assert_eq!(std::fs::read(tab.path()).unwrap(), b"not saved\n");
        assert!(h.w.editor.tabs().is_empty());
    });
}

#[test]
fn test_idle_terminals_start_again_in_the_new_folder() {
    run(|| {
        let h = Harness::new();
        let other = tempfile::tempdir().unwrap();
        let there = canonicalize(other.path()).unwrap();
        let pane = h.shell(false);
        // A shell runs programs of its own while it starts.
        let pid = pane.pid().unwrap() as u32;
        let mut quiet = Instant::now();
        poll(|| {
            if has_children(pid) {
                quiet = Instant::now();
            }
            quiet.elapsed() > Duration::from_secs(1)
        });
        h.w.switch_folder(&there);
        poll(|| h.w.root() == there);
        let panes = h.w.terminal_bottom.panes();
        assert_eq!(panes.len(), 1);
        assert_ne!(panes[0].id, pane.id);
        assert!(h.w.terminal_bottom.is_visible());
    });
}

#[test]
fn test_terminals_that_open_by_themselves_leave_the_keyboard_alone() {
    run(|| {
        let h = Harness::new();
        h.shell(false);
        let tab = h.open("one.txt", "1\n");
        drain();
        tab.view.grab_focus();
        let panel = &h.w.terminal_bottom;
        assert!(panel.in_background(|| panel.new_terminal()));
        poll(|| panel.panes().iter().all(|pane| pane.pid().is_some()));
        drain();
        assert!(!h.w.terminal_focused() && tab.view.is_focus());
        assert!(panel.new_terminal());
        poll(|| h.w.terminal_focused());
    });
}
