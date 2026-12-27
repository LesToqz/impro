//! The workplace: the size of the window and, for each folder, its open files and docks. It is kept
//! in `state.json` when the window closes or another folder opens, and comes back with the folder.
use crate::{launch, MainWindow};
use gtk::prelude::*;
use serde_json::{json, Value};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

/// Opening and closing files is written down after this time, should the computer go off.
const SETTLE: Duration = Duration::from_secs(2);

/// The window's size while it is not maximised.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Frame {
    pub width: i32,
    pub height: i32,
    pub maximized: bool,
}
impl Frame {
    pub(crate) fn parse(value: &Value) -> Option<Self> {
        let side = |key: &str| value[key].as_i64().filter(|n| (200..=20_000).contains(n));
        Some(Self {
            width: side("width")? as i32,
            height: side("height")? as i32,
            maximized: value["maximized"] == true,
        })
    }
    pub(crate) fn to_json(self) -> Value {
        json!({"width": self.width, "height": self.height, "maximized": self.maximized})
    }
}

/// One of the two docks.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Dock {
    /// `terminal`, `graph` or `gitgraph`, in their order.
    pub panes: Vec<String>,
    pub visible: bool,
    /// Its height or width; 0 stands for the usual one.
    pub size: i32,
}
impl Dock {
    fn parse(value: &Value) -> Self {
        let panes = value["panes"].as_array().into_iter().flatten();
        Self {
            panes: panes
                .filter_map(Value::as_str)
                .filter(|kind| ["terminal", "graph", "gitgraph"].contains(kind))
                .take(8)
                .map(str::to_owned)
                .collect(),
            visible: value["visible"] == true,
            size: value["size"].as_i64().unwrap_or(0).clamp(0, 20_000) as i32,
        }
    }
    fn to_json(&self) -> Value {
        json!({"panes": self.panes, "visible": self.visible, "size": self.size})
    }
}

/// What was open in a folder.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Session {
    pub folder: PathBuf,
    pub files: Vec<PathBuf>,
    pub current: Option<PathBuf>,
    pub bottom: Dock,
    pub right: Dock,
    pub explorer: bool,
    /// 0 stands for the usual width.
    pub explorer_width: i32,
}
impl Session {
    pub(crate) fn parse(value: &Value) -> Option<Self> {
        let path = |value: &Value| {
            let path = value.as_str().map(PathBuf::from);
            path.filter(|path| path.is_absolute())
        };
        Some(Self {
            folder: path(&value["folder"])?,
            files: value["files"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(path)
                .collect(),
            current: path(&value["current"]),
            bottom: Dock::parse(&value["bottom"]),
            right: Dock::parse(&value["right"]),
            explorer: value["explorer"] != false,
            explorer_width: value["explorer_width"]
                .as_i64()
                .unwrap_or(0)
                .clamp(0, 20_000) as i32,
        })
    }
    /// Paths that are not valid Unicode cannot be written to JSON; they are skipped.
    pub(crate) fn to_json(&self) -> Option<Value> {
        Some(json!({
            "folder": self.folder.to_str()?,
            "files": self.files.iter().filter_map(|p| p.to_str()).collect::<Vec<_>>(),
            "current": self.current.as_ref().and_then(|p| p.to_str()),
            "bottom": self.bottom.to_json(),
            "right": self.right.to_json(),
            "explorer": self.explorer,
            "explorer_width": self.explorer_width,
        }))
    }
}

impl MainWindow {
    /// Keep the workplace for the next start from now on; without `files`, only the window's size.
    pub fn keep_workplace(&self, files: bool) {
        self.workplace.set(Some(files));
        let weak = self.weak();
        self.window.connect_size_allocate(move |_, _| {
            // The new size can come before the window counts as maximised.
            let weak = weak.clone();
            glib::idle_add_local_once(move || {
                if let Some(this) = weak.upgrade().map(Self) {
                    if !this.closed.get() && !this.window.is_maximized() {
                        this.normal_size.set(this.window.size());
                    }
                }
            });
        });
    }
    fn frame(&self) -> Option<Frame> {
        let (width, height) = self.normal_size.get();
        (width > 0 && height > 0).then(|| Frame {
            width,
            height,
            maximized: self.window.is_maximized(),
        })
    }
    /// What is open now.
    pub fn session(&self) -> Session {
        self.restore_terminal_fullscreen();
        let dock = |panel: &impro_terminal::TerminalPanel, right: bool| {
            let visible = panel.get_visible();
            let size = if right {
                self.right_dock_width()
            } else {
                panel.allocated_height()
            };
            Dock {
                panes: panel.panes().iter().map(|pane| pane.kind.clone()).collect(),
                visible,
                size: if visible && size > 1 { size } else { 0 },
            }
        };
        let notebook = self.editor.notebook();
        let mut files: Vec<_> = self
            .editor
            .tabs()
            .into_iter()
            .filter(|tab| !tab.deleted())
            .map(|tab| (notebook.page_num(&tab.page), tab.path()))
            .collect();
        files.sort();
        Session {
            folder: self.root(),
            files: files.into_iter().map(|(_, path)| path).collect(),
            current: self.editor.current_path(),
            bottom: dock(&self.terminal_bottom, false),
            right: dock(&self.terminal_right, true),
            explorer: self.explorer_was_visible.get(),
            explorer_width: self.sidebar.position(),
        }
    }
    pub(crate) fn remember_workplace(&self) {
        let Some(files) = self.workplace.get() else {
            return;
        };
        // Half of the files are not what was open.
        let session = (files && !self.restoring.get()).then(|| self.session());
        launch::save_workplace(self.frame(), session);
    }
    /// [`Self::remember_workplace`] once things have settled.
    pub(crate) fn remember_workplace_soon(&self) {
        if self.workplace.get().is_none() || self.workplace_timer.borrow().is_some() {
            return;
        }
        let weak = self.weak();
        let source = glib::timeout_add_local_once(SETTLE, move || {
            if let Some(this) = weak.upgrade().map(Self) {
                this.workplace_timer.borrow_mut().take();
                if !this.closed.get() && !this.is_terminal_fullscreen() {
                    this.remember_workplace();
                }
            }
        });
        *self.workplace_timer.borrow_mut() = Some(source);
    }
    /// Open the files of a session that are still there, and go to the one that was in front.
    pub fn restore_files(&self, session: &Session) {
        let (files, current) = (session.files.clone(), session.current.clone());
        if files.is_empty() {
            return;
        }
        self.restoring.set(true);
        let (revision, weak) = (self.root_revision.get(), self.weak());
        self.worker(
            move || {
                let there = files.into_iter().filter(|file| file.is_file());
                there.collect::<Vec<_>>()
            },
            move |files| {
                let Some(this) = weak.upgrade().map(Self) else {
                    return;
                };
                if this.root_revision.get() != revision {
                    this.restoring.set(false);
                    return;
                }
                let front = current.filter(|path| files.contains(path));
                let Some(front) = front.or_else(|| files.first().cloned()) else {
                    this.restoring.set(false);
                    return;
                };
                let weak = this.weak();
                crate::app::open_files(&this.editor, files, front, move || {
                    if let Some(this) = weak.upgrade().map(Self) {
                        this.restoring.set(false);
                    }
                });
            },
        );
    }
    /// Go to another folder as if Impro was started with it: the files of this one close (unsaved
    /// ones are asked about) and those that were open in the other one come back. A terminal in
    /// which a program runs stays; the others start again in the new folder.
    pub fn switch_folder(&self, path: impl AsRef<Path>) {
        self.with_folder(path.as_ref(), |this, root| {
            if root == this.root() {
                return;
            }
            let weak = this.weak();
            this.editor.request_leave(move |ok| {
                if let (true, Some(this)) = (ok, weak.upgrade().map(Self)) {
                    this.leave_for(root);
                }
            });
        });
    }
    fn leave_for(&self, root: PathBuf) {
        self.restore_terminal_fullscreen();
        self.remember_workplace();
        self.restoring.set(true);
        self.editor.close_files();
        self.apply_root(root.clone());
        self.restart_idle_terminals();
        self.restoring.set(false);
        if let Some(session) = launch::session_for(&root) {
            self.restore_files(&session);
        }
    }
    fn restart_idle_terminals(&self) {
        for panel in self.panels() {
            let visible = panel.get_visible();
            let idle: Vec<u64> = panel
                .panes()
                .iter()
                .filter(|pane| pane.kind == "terminal")
                .filter(|pane| {
                    let busy = |pid: i32| impro_core::process::has_children(pid as u32);
                    !pane.pid().is_some_and(busy)
                })
                .map(|pane| pane.id)
                .collect();
            for id in &idle {
                panel.close_pane(*id);
            }
            if !visible {
                continue;
            }
            for _ in &idle {
                panel.in_background(|| panel.new_terminal());
            }
            Self::set_visible(&panel, true);
        }
    }
    /// The panes a session had, or the one terminal of a first start.
    pub(crate) fn open_startup_panes(&self) {
        let panes = self.startup_panes.take();
        for (panel, kinds) in self.panels().into_iter().zip(panes) {
            let terminals = kinds.iter().filter(|kind| *kind == "terminal").count();
            for _ in 0..terminals {
                // The keyboard stays with the files.
                panel.in_background(|| panel.new_terminal());
            }
            let views: Vec<String> = kinds.into_iter().filter(|k| k != "terminal").collect();
            if views.is_empty() {
                continue;
            }
            // They index the project or start a browser: after the first picture.
            let weak = self.weak();
            glib::idle_add_local_full(glib::Priority::LOW, move || {
                if let Some(this) = weak.upgrade().map(Self).filter(|this| !this.closed.get()) {
                    for kind in &views {
                        panel.in_background(|| this.add_dock_pane(&panel, kind));
                    }
                }
                glib::ControlFlow::Break
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sessions_survive_json_and_odd_values() {
        let folder = std::env::temp_dir();
        let session = Session {
            folder: folder.clone(),
            files: vec![folder.join("a.rs"), folder.join("b.md")],
            current: Some(folder.join("b.md")),
            bottom: Dock {
                panes: vec!["terminal".into(), "gitgraph".into()],
                visible: true,
                size: 240,
            },
            right: Dock::default(),
            explorer: false,
            explorer_width: 310,
        };
        let value = session.to_json().unwrap();
        assert_eq!(Session::parse(&value), Some(session));
        // Nothing here may stop impro from starting.
        let odd = json!({"folder": folder, "files": ["relative", 7], "current": 1,
            "bottom": {"panes": ["terminal", "other"], "size": -5}, "right": 3, "explorer": "x"});
        let odd = Session::parse(&odd).unwrap();
        assert_eq!((odd.files.len(), odd.current), (0, None));
        assert_eq!(
            (odd.bottom.panes, odd.bottom.size),
            (vec!["terminal".into()], 0)
        );
        assert!(odd.explorer);
        assert_eq!(Session::parse(&json!({"files": []})), None);
        let frame = Frame {
            width: 900,
            height: 600,
            maximized: true,
        };
        assert_eq!(Frame::parse(&frame.to_json()), Some(frame));
        assert_eq!(Frame::parse(&json!({"width": 3, "height": 600})), None);
    }
}
