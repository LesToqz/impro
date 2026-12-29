//! Open files that another program changes, removes or puts back.
mod common;
use common::*;
use gtk::prelude::*;
use impro_editor::*;
use std::{cell::RefCell, fs, rc::Rc, time::Duration};

/// Another program writes the file, a little later than its last version.
fn outside(t: &EditorTab, text: impl AsRef<[u8]>) {
    let time = fs::metadata(t.path()).and_then(|m| m.modified()).ok();
    fs::write(t.path(), text).unwrap();
    if let Some(time) = time {
        set_path_time(&t.path(), time + Duration::from_secs(2));
    }
}
fn check(h: &Harness) {
    h.panel.check_disk();
    poll(|| !h.panel.is_busy());
}
fn on_disk(t: &EditorTab) -> String {
    fs::read_to_string(t.path()).unwrap()
}
fn title(t: &EditorTab) -> String {
    t.header.label.text().to_string()
}
fn warned(t: &EditorTab) -> bool {
    t.header.indicator.style_context().has_class("conflict")
}

#[test]
fn test_file_without_edits_follows_the_disk() {
    run(|| {
        let h = Harness::new();
        let t = h.open("a.txt", "one\ntwo\nthree\n");
        t.buffer.place_cursor(&t.buffer.iter_at_offset(10));
        outside(&t, "zero\none\n2\nthree\n");
        check(&h);
        assert_eq!(t.text(), "zero\none\n2\nthree\n");
        assert!(!h.panel.has_unsaved());
        assert!(!h.panel.disk_notice().is_visible());
        // The caret stays in the word it was in.
        assert_eq!(t.cursor(), 13);
        // Saving asks nothing, and the other version is one step for undo.
        t.undo(false);
        assert_eq!(t.text(), "one\ntwo\nthree\n");
        assert!(h.panel.has_unsaved());
        t.undo(true);
        assert!(!h.panel.has_unsaved());
        t.buffer.insert_at_cursor("!");
        assert!(h.save());
        assert_eq!(on_disk(&t), "zero\none\n2\nth!ree\n");
    });
}
#[test]
fn test_caret_keeps_its_line_when_everything_around_it_changes() {
    run(|| {
        let h = Harness::new();
        let t = h.open("a.txt", "a = 1\nbb = 22\nccc = 333\n");
        t.buffer.place_cursor(&t.buffer.iter_at_offset(12));
        outside(&t, "A=1\nBB=22\nCCC=333\n");
        check(&h);
        assert_eq!(t.text(), "A=1\nBB=22\nCCC=333\n");
        let caret = t.buffer.iter_at_offset(t.cursor());
        assert_eq!((caret.line(), caret.line_offset()), (1, 5));
        // At the start of a file it stays there, whatever is written behind it.
        t.buffer.place_cursor(&t.buffer.start_iter());
        for text in ["B=1\nBB=22\n", "new first line\nB=1\nBB=22\n", ""] {
            outside(&t, text);
            check(&h);
            assert_eq!((t.text().as_str(), t.cursor()), (text, 0));
        }
    });
}
#[test]
fn test_line_endings_and_preview_tabs_survive() {
    run(|| {
        let h = Harness::new();
        let t = h.open("a.txt", "one\r\ntwo\r\n");
        t.buffer.place_cursor(&t.buffer.start_iter());
        outside(&t, "one\ntwo\n");
        check(&h);
        assert!(h.panel.status().text().contains("LF"));
        assert!(!h.panel.status().text().contains("CRLF"));
        t.buffer.insert_at_cursor("x");
        assert!(h.save());
        assert_eq!(on_disk(&t), "xone\ntwo\n");
        let path = h.dir.path().join("preview.txt");
        fs::write(&path, "old").unwrap();
        h.panel.open_file_preview(&path);
        poll(|| !h.panel.is_busy());
        let preview = h.panel.preview_tab().expect("preview tab");
        outside(&preview, "new");
        check(&h);
        assert_eq!(preview.text(), "new");
        assert!(preview.is_preview());
    });
}
#[test]
fn test_edits_stay_and_the_notice_offers_both_versions() {
    run(|| {
        let h = Harness::new();
        let t = h.open("a.txt", "original");
        replace(&t, "mine");
        outside(&t, "theirs");
        check(&h);
        assert_eq!(t.text(), "mine");
        assert!(h.panel.disk_notice().is_visible());
        assert!(warned(&t));
        // The notice belongs to its tab.
        h.open("b.txt", "b");
        assert!(!h.panel.disk_notice().is_visible());
        h.panel.open_file(t.path());
        poll(|| !h.panel.is_busy());
        assert!(h.panel.disk_notice().is_visible());
        // Keeping the own text: the next save has no question left (the answer here is Cancel).
        h.panel.keep_tab(&t);
        assert!(!h.panel.disk_notice().is_visible());
        assert!(!warned(&t));
        assert!(h.save());
        assert_eq!(on_disk(&t), "mine");
        // Loading the other version: one step back brings the own text again.
        replace(&t, "mine again");
        outside(&t, "theirs again");
        check(&h);
        assert!(h.panel.disk_notice().is_visible());
        h.panel.reload_tab(&t);
        poll(|| !h.panel.is_busy());
        assert_eq!(t.text(), "theirs again");
        assert!(!h.panel.has_unsaved());
        assert!(!h.panel.disk_notice().is_visible());
        t.undo(false);
        assert_eq!(t.text(), "mine again");
        assert!(h.panel.has_unsaved());
    });
}
#[test]
fn test_first_edit_and_tab_switch_notice_an_old_version() {
    run(|| {
        let h = Harness::new();
        let t = h.open("a.txt", "original");
        outside(&t, "theirs");
        // Nobody asked for a check, but typing into the old version does.
        t.buffer.insert_at_cursor("x");
        poll(|| h.panel.disk_notice().is_visible());
        assert_eq!(t.text(), "xoriginal");
        h.panel.reload_tab(&t);
        poll(|| !h.panel.is_busy());
        h.open("b.txt", "b");
        outside(&t, "newer");
        h.panel.notebook().set_current_page(Some(0));
        poll(|| t.text() == "newer");
        assert!(!h.panel.has_unsaved());
    });
}
#[test]
fn test_same_text_written_again_is_no_change() {
    run(|| {
        let h = Harness::new();
        let t = h.open("a.txt", "text");
        replace(&t, "mine");
        outside(&t, "text");
        check(&h);
        assert!(!h.panel.disk_notice().is_visible());
        assert!(h.save());
        assert_eq!(on_disk(&t), "mine");
        // The other program wrote just what is in the tab.
        replace(&t, "both");
        outside(&t, "both");
        check(&h);
        assert!(!h.panel.disk_notice().is_visible());
        assert!(!h.panel.has_unsaved());
    });
}
#[test]
fn test_removed_file_shows_it_and_comes_back() {
    run(|| {
        let h = Harness::new();
        let t = h.open("a.txt", "text");
        fs::remove_file(t.path()).unwrap();
        check(&h);
        assert!(title(&t).contains("(deleted)"));
        assert!(warned(&t));
        assert!(!h.panel.has_unsaved());
        fs::write(t.path(), "text").unwrap();
        check(&h);
        assert_eq!(title(&t), "a.txt");
        assert!(!warned(&t));
        // Saving a removed file writes it again; closing one asks nothing.
        fs::remove_file(t.path()).unwrap();
        check(&h);
        assert!(h.save());
        assert_eq!(on_disk(&t), "text");
        assert_eq!(title(&t), "a.txt");
        fs::remove_file(t.path()).unwrap();
        check(&h);
        assert!(h.save_all());
        assert!(!t.path().exists());
        assert!(h.close(&t));
    });
}
#[test]
fn test_file_deleted_in_the_explorer_and_restored() {
    run(|| {
        let h = Harness::new();
        let t = h.open("a.txt", "text");
        let time = fs::metadata(t.path()).unwrap().modified().unwrap();
        // A look at the file that began before it was deleted says nothing any more.
        h.panel.check_disk();
        std::thread::sleep(Duration::from_millis(100));
        fs::remove_file(t.path()).unwrap();
        h.panel.on_path_deleted(t.path());
        poll(|| !h.panel.is_busy());
        assert!(t.deleted());
        check(&h);
        assert!(t.deleted());
        // As the Recycle Bin does: same text, same time.
        fs::write(t.path(), "text").unwrap();
        set_path_time(&t.path(), time);
        check(&h);
        assert!(!t.deleted());
        assert!(!h.panel.has_unsaved());
        assert_eq!(title(&t), "a.txt");
    });
}
#[test]
fn test_unreadable_version_keeps_the_text_and_says_so() {
    run(|| {
        let h = Harness::new();
        let t = h.open("a.txt", "text");
        outside(&t, b"\0binary");
        check(&h);
        assert_eq!(t.text(), "text");
        assert!(h.panel.disk_notice().is_visible());
        h.panel.reload_tab(&t);
        poll(|| !h.panel.is_busy());
        assert!(h.panel.last_error().unwrap().contains("Cannot load"));
        assert_eq!(t.text(), "text");
    });
}
#[test]
fn test_save_question_offers_the_other_version_and_names_the_file() {
    run(|| {
        let h = Harness::new();
        let t = h.open("a.txt", "original");
        replace(&t, "mine");
        poll(|| !h.panel.is_busy());
        outside(&t, "theirs");
        let asked = Rc::new(RefCell::new(None));
        let question = asked.clone();
        h.panel.set_dialog_hook(Some(Rc::new(move |_, prompt| {
            if let Prompt::Overwrite(path) = prompt {
                question.replace(Some(path.clone()));
            }
            Response::Reload
        })));
        assert!(!h.save());
        poll(|| !h.panel.is_busy());
        assert_eq!(*asked.borrow(), Some(t.path()));
        assert_eq!(t.text(), "theirs");
        assert_eq!(on_disk(&t), "theirs");
        assert!(!h.panel.has_unsaved());
    });
}
/// Another spelling of the path of an open file: on Windows the case does not matter, elsewhere
/// a link does it.
fn second_name(t: &EditorTab) -> std::path::PathBuf {
    let folder = t.path().parent().unwrap().to_path_buf();
    #[cfg(windows)]
    let name = folder.join(title(t).to_uppercase());
    #[cfg(unix)]
    let name = folder.join("link");
    #[cfg(unix)]
    std::os::unix::fs::symlink(t.path(), &name).unwrap();
    name
}
#[test]
fn test_second_name_of_an_open_file_brings_its_tab_forward() {
    run(|| {
        let h = Harness::new();
        let t = h.open("guide.txt", "text");
        h.open("b.txt", "b");
        let mut names = vec![second_name(&t)];
        // The spelling Windows itself gives back for a resolved path.
        names.push(fs::canonicalize(t.path()).unwrap());
        for name in names {
            h.panel.notebook().set_current_page(Some(1));
            h.panel.open_file(&name);
            poll(|| !h.panel.is_busy());
            assert_eq!(h.panel.tabs().len(), 2, "{}", name.display());
            assert!(Rc::ptr_eq(&h.panel.current_tab().unwrap(), &t));
        }
        // Opened under both names at once, the second one waits for the whole text.
        let text = "line of text\n".repeat(20_000);
        let path = h.dir.path().join("large.txt");
        fs::write(&path, &text).unwrap();
        h.panel.open_file(&path);
        poll(|| h.panel.tab_for_path(&path).is_some());
        let large = h.panel.tab_for_path(&path).unwrap();
        #[cfg(unix)]
        fs::remove_file(h.dir.path().join("link")).unwrap();
        let seen = Rc::new(RefCell::new(None));
        let done = seen.clone();
        h.panel.open_file_with(second_name(&large), move |tab| {
            done.replace(tab.map(|t| t.text().len()));
        });
        poll(|| !h.panel.is_busy());
        assert_eq!(*seen.borrow(), Some(text.len()));
        assert_eq!(h.panel.tabs().len(), 3);
    });
}
#[test]
fn test_files_are_saved_in_the_encoding_they_came_in() {
    run(|| {
        let h = Harness::new();
        let path = h.dir.path().join("out.txt");
        let open = |bytes: &[u8]| {
            fs::write(&path, bytes).unwrap();
            h.panel.open_file(&path);
            poll(|| !h.panel.is_busy());
            h.panel.tab_for_path(&path)
        };
        // What `>` writes in Windows PowerShell.
        let wide = |text: &str| -> Vec<u8> {
            let units = std::iter::once(0xfeff).chain(text.encode_utf16());
            units.flat_map(u16::to_le_bytes).collect()
        };
        let t = open(&wide("caf\u{e9}\r\n")).unwrap();
        assert_eq!(t.text(), "caf\u{e9}\n");
        assert!(h.panel.status().text().contains("UTF-16 LE  |  CRLF"));
        t.buffer.insert(&mut t.buffer.end_iter(), "\u{2192}\n");
        assert!(h.save());
        assert_eq!(fs::read(&path).unwrap(), wide("caf\u{e9}\r\n\u{2192}\r\n"));
        assert!(h.close(&t));

        let t = open(b"caf\xe9\r\nplain\n").unwrap();
        assert_eq!(t.text(), "caf\u{e9}\nplain\n");
        assert!(h.panel.status().text().contains("Windows-1252  |  Mixed"));
        t.buffer.insert(&mut t.buffer.start_iter(), "un ");
        assert!(h.save());
        assert_eq!(fs::read(&path).unwrap(), b"un caf\xe9\r\nplain\n");
        // A character the encoding lacks: nothing is written without an answer.
        t.buffer.insert(&mut t.buffer.end_iter(), "\u{2192}");
        assert!(!h.save());
        assert_eq!(fs::read(&path).unwrap(), b"un caf\xe9\r\nplain\n");
        let asked = Rc::new(RefCell::new(None));
        let log = asked.clone();
        h.panel.set_dialog_hook(Some(Rc::new(move |_, prompt| {
            if let Prompt::Encoding(_, _, c) = prompt {
                log.replace(Some(*c));
            }
            Response::Save
        })));
        assert!(h.save());
        assert_eq!(asked.take(), Some('\u{2192}'));
        assert_eq!(on_disk(&t), "un caf\u{e9}\r\nplain\n\u{2192}");
        assert!(h.close(&t));

        assert!(open(b"\0\x01\x02").is_none());
        assert_eq!(
            h.panel.last_error().as_deref(),
            Some("Cannot open out.txt: it is not a text file.")
        );
    });
}
