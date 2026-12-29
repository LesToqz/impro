//! Open files that another program changes.
//!
//! A tab is compared with the disk when the window gets the focus, when it comes to the front,
//! when it gets its first edit and when the host reports that something touched its file; there
//! is no recurring timer. A tab without edits takes over the new text. One with edits keeps
//! them, and a notice below the editor offers both versions.
use crate::{
    file::{self, Document},
    tab::EditorTab,
    EditorPanel,
};
use gtk::{prelude::*, subclass::prelude::*};
use std::{
    cell::{OnceCell, RefCell},
    path::Path,
    rc::Rc,
    time::{Duration, Instant, SystemTime},
};

/// Other programs write a file in several steps: wait this long after the first one.
const SETTLE: Duration = Duration::from_millis(300);

#[derive(Default)]
pub(crate) struct Disk {
    timer: RefCell<Option<glib::SourceId>>,
    notice: OnceCell<Notice>,
}
struct Notice {
    bar: gtk::Box,
    label: gtk::Label,
}

/// What became of an open file since the tab last knew it.
enum Found {
    Same,
    Changed(Document),
    /// Changed into something the editor cannot show (binary, too large).
    Unreadable(SystemTime),
    Missing,
    /// Not to be told right now, for example while another program holds the file.
    Unknown,
}
fn look(path: &Path, known: SystemTime) -> Found {
    let missing = |e: &std::io::Error| e.kind() == std::io::ErrorKind::NotFound;
    let time = match std::fs::metadata(path).and_then(|m| m.modified()) {
        Ok(time) if time == known => return Found::Same,
        Ok(time) => time,
        Err(e) if missing(&e) => return Found::Missing,
        Err(_) => return Found::Unknown,
    };
    match file::read_file(path) {
        Ok(doc) => Found::Changed(doc),
        Err(e) if missing(&e) => Found::Missing,
        Err(e) if e.kind() == std::io::ErrorKind::InvalidData => Found::Unreadable(time),
        Err(_) => Found::Unknown,
    }
}

impl EditorPanel {
    /// Compare every open file with the disk.
    pub fn check_disk(&self) {
        self.check_tabs(self.tabs());
    }
    /// [`EditorPanel::check_disk`] once a burst of changes is over.
    pub fn check_disk_soon(&self) {
        let disk = &self.imp().disk;
        if self.imp().closed.get() || disk.timer.borrow().is_some() {
            return;
        }
        let weak = self.downgrade();
        let id = glib::timeout_add_local_once(SETTLE, move || {
            if let Some(panel) = weak.upgrade() {
                panel.imp().disk.timer.take();
                panel.check_disk();
            }
        });
        disk.timer.replace(Some(id));
    }
    pub(crate) fn check_tabs(&self, tabs: Vec<Rc<EditorTab>>) {
        let asked: Vec<_> = tabs
            .iter()
            .filter(|t| t.settled())
            .map(|t| (Rc::downgrade(t), t.path(), t.disk_time()))
            .collect();
        if asked.is_empty() || self.imp().closed.get() {
            return;
        }
        let files: Vec<_> = asked.iter().map(|t| (t.1.clone(), t.2)).collect();
        let weak = self.downgrade();
        self.worker(
            move || {
                files
                    .iter()
                    .map(|(path, time)| (Instant::now(), look(path, *time)))
                    .collect::<Vec<_>>()
            },
            move |found| {
                let Some(panel) = weak.upgrade() else {
                    return;
                };
                for ((tab, path, time), (looked, found)) in asked.into_iter().zip(found) {
                    // Saved, renamed, deleted or loaded since: the answer is out of date.
                    let current = tab.upgrade().filter(|t| {
                        t.settled()
                            && t.path() == path
                            && t.disk_time() == time
                            && t.known_at.get() < looked
                    });
                    if let Some(tab) = current {
                        tab.known_at.set(looked);
                        panel.disk_found(&tab, found);
                    }
                }
            },
        );
    }
    fn disk_found(&self, tab: &Rc<EditorTab>, found: Found) {
        match found {
            Found::Unknown => return,
            Found::Same => {
                // It is back, if it was gone.
                if !(tab.missing.replace(false) | tab.deleted.replace(false)) {
                    return;
                }
                tab.sync_dirty();
            }
            Found::Missing => {
                if tab.deleted.get() || tab.missing.replace(true) {
                    return;
                }
            }
            Found::Unreadable(time) => {
                tab.missing.set(false);
                tab.conflict.set(Some(time));
            }
            Found::Changed(doc) => {
                let touched =
                    doc.text == *tab.saved_text.borrow() && doc.format() == *tab.format.borrow();
                if touched && !tab.deleted.get() {
                    // Written again with the same text, or put back the way it was.
                    tab.missing.set(false);
                    tab.conflict.set(None);
                    tab.mtime.set(doc.mtime);
                } else if !tab.edited() || doc.text == tab.text() {
                    tab.load_again(doc);
                } else {
                    tab.missing.set(false);
                    tab.conflict.set(Some(doc.mtime));
                }
            }
        }
        tab.update_title();
        self.disk_done();
    }
    fn disk_done(&self) {
        self.dirty_changed();
        self.update_status();
        self.update_notice();
    }
    /// Load the version on disk, whatever was typed into the tab: undo brings that back.
    pub fn reload_tab(&self, tab: &Rc<EditorTab>) {
        if !tab.settled() {
            return;
        }
        let path = tab.path();
        let asked = path.clone();
        let weak = self.downgrade();
        let t = Rc::downgrade(tab);
        self.worker(
            move || file::read_file(&asked),
            move |result| {
                let (Some(panel), Some(tab)) = (weak.upgrade(), t.upgrade()) else {
                    return;
                };
                if !tab.settled() || tab.path() != path {
                    return;
                }
                match result {
                    Ok(doc) => {
                        tab.load_again(doc);
                        panel.disk_done();
                    }
                    Err(e) => panel.error(format!("Cannot load {}: {e}", path.display())),
                }
            },
        );
    }
    /// Stay with the text in the tab: the next save replaces the other version without a question.
    pub fn keep_tab(&self, tab: &Rc<EditorTab>) {
        if let Some(time) = tab.conflict.take() {
            tab.mtime.set(time);
        }
        tab.update_title();
        self.update_notice();
    }

    /// The bar below the editor with the choice between two versions of the current file.
    pub(crate) fn build_notice(&self) -> gtk::Box {
        let bar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        bar.style_context().add_class("impro-disk-notice");
        let label = gtk::Label::new(None);
        label.set_xalign(0.0);
        label.set_ellipsize(pango::EllipsizeMode::Middle);
        bar.pack_start(&label, true, true, 0);
        for (name, tooltip, reload) in [
            (
                "Reload",
                "Show the version on disk. Undo brings your changes back.",
                true,
            ),
            (
                "Keep mine",
                "Stay with this text. Saving it replaces the version on disk.",
                false,
            ),
        ] {
            let button = gtk::Button::with_label(name);
            button.set_tooltip_text(Some(tooltip));
            button.set_focus_on_click(false);
            let weak = self.downgrade();
            button.connect_clicked(move |_| {
                let Some(panel) = weak.upgrade() else {
                    return;
                };
                if let Some(tab) = panel.current_tab() {
                    if reload {
                        panel.reload_tab(&tab);
                    } else {
                        panel.keep_tab(&tab);
                    }
                }
                panel.focus_current();
            });
            bar.pack_start(&button, false, false, 0);
        }
        bar.show_all();
        bar.hide();
        bar.set_no_show_all(true);
        self.imp()
            .disk
            .notice
            .set(Notice {
                bar: bar.clone(),
                label,
            })
            .ok();
        bar
    }
    /// The notice, shown while the current tab and its file went separate ways (test seam).
    #[doc(hidden)]
    pub fn disk_notice(&self) -> gtk::Box {
        let notice = self.imp().disk.notice.get();
        notice.expect("constructed editor widgets").bar.clone()
    }
    pub(crate) fn update_notice(&self) {
        let Some(notice) = self.imp().disk.notice.get() else {
            return;
        };
        let Some(tab) = self
            .current_tab()
            .filter(|tab| tab.conflict.get().is_some())
        else {
            notice.bar.hide();
            return;
        };
        let path = tab.path();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let edited = if tab.buffer.is_modified() {
            " Your unsaved changes are still here."
        } else {
            ""
        };
        notice
            .label
            .set_text(&format!("{name} was changed by another program.{edited}"));
        notice.bar.show();
    }
    pub(crate) fn stop_disk(&self) {
        if let Some(source) = self.imp().disk.timer.take() {
            source.remove();
        }
    }
}
