mod common;
use common::*;
use gdk::keys::constants as key;
use gtk::prelude::*;
use impro_core::fsops::FsOpError;
use impro_core::themes;
use impro_explorer::explorer::{
    scan_count, set_scan_counting, ConfirmRequest, DeleteMode, DialogHooks, ExplorerPanel,
    NameAction,
};
use std::cell::RefCell;
use std::collections::HashSet;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

struct Fix {
    temp: tempfile::TempDir,
    panel: ExplorerPanel,
}

impl Fix {
    fn root(&self) -> PathBuf {
        self.temp.path().to_path_buf()
    }
    fn p(&self, name: &str) -> PathBuf {
        self.temp.path().join(name)
    }
}

impl Drop for Fix {
    fn drop(&mut self) {
        destroy(&self.panel);
    }
}

fn setup() -> Fix {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    std::fs::create_dir_all(root.join("Zdir/inner")).unwrap();
    std::fs::create_dir(root.join("adir")).unwrap();
    std::fs::File::create(root.join("Zdir/inner/deep.py")).unwrap();
    for name in ["b.py", "A.py", ".hidden"] {
        std::fs::File::create(root.join(name)).unwrap();
    }
    let panel = ExplorerPanel::new(root);
    let fix = Fix { temp, panel };
    wait_idle(&fix.panel);
    fix
}

fn root_name(fix: &Fix) -> String {
    fix.root()
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned()
}

#[test]
fn test_root_sort_and_hidden_files() {
    run(|| {
        let f = setup();
        let store = f.panel.store();
        let root = store.iter_first().unwrap();
        assert_eq!(
            impro_explorer::util::string(&store, &root, 1),
            root_name(&f)
        );
        assert_eq!(
            names(&f.panel, &f.root()),
            ["adir", "Zdir", ".hidden", "A.py", "b.py"]
        );
        let icons: Vec<_> = children(&f.panel, &f.root())
            .iter()
            .take(2)
            .map(|r| r[0].clone())
            .collect();
        assert_eq!(
            icons,
            [Some("folder".to_owned()), Some("folder".to_owned())]
        );
    });
}

#[test]
fn test_lazy_loading_one_scandir_per_expansion() {
    run(|| {
        let f = setup();
        let folder = f.p("Zdir");
        assert_eq!(
            children(&f.panel, &folder),
            [[None, Some(String::new()), Some(String::new())]]
        );
        set_scan_counting(true);
        expand(&f.panel, &folder);
        assert_eq!(scan_count(&folder), 1);
        assert_eq!(names(&f.panel, &folder), ["inner"]);
        assert_eq!(
            children(&f.panel, &folder.join("inner")),
            [[None, Some(String::new()), Some(String::new())]]
        );
        collapse(&f.panel, &folder);
        expand(&f.panel, &folder);
        assert_eq!(scan_count(&folder), 1);
        set_scan_counting(false);
    });
}

#[test]
fn test_create_selects_file_and_folder() {
    run(|| {
        let f = setup();
        let folder = f.p("Zdir");
        let path = create(&f.panel, &folder, "new.txt", false).unwrap();
        assert!(path.is_file());
        assert_eq!(f.panel.selected_path(), Some(path));
        assert!(f.panel.expanded_paths().contains(&folder));
        let created = create(&f.panel, &folder, "new-folder", true).unwrap();
        assert!(created.is_dir());
        assert_eq!(f.panel.selected_path(), Some(created));
    });
}

#[test]
fn test_rename_delete_and_folder_signals() {
    run(|| {
        let f = setup();
        let renamed = Rc::new(RefCell::new(Vec::new()));
        let deleted = Rc::new(RefCell::new(Vec::new()));
        let (r, d) = (renamed.clone(), deleted.clone());
        f.panel.connect_path_renamed(move |_, old, new| {
            r.borrow_mut().push((old.to_path_buf(), new.to_path_buf()))
        });
        f.panel
            .connect_path_deleted(move |_, path| d.borrow_mut().push(path.to_path_buf()));
        for name in ["A.py", "Zdir"] {
            let old = f.p(name);
            let new = rename(&f.panel, &old, &format!("renamed-{name}")).unwrap();
            assert_eq!(
                renamed.borrow().last().unwrap(),
                &(old.clone(), new.clone())
            );
            assert!(f.panel.find_row(&old).is_none());
            assert_eq!(f.panel.selected_path(), Some(new.clone()));
            delete(&f.panel, &new, false).unwrap();
            assert!(!new.exists());
            assert_eq!(deleted.borrow().last().unwrap(), &new);
        }
        assert_eq!(renamed.borrow().len(), 2);
        assert_eq!(deleted.borrow().len(), 2);
    });
}

#[test]
fn test_root_protection_and_failed_operations_do_not_emit() {
    run(|| {
        let f = setup();
        let signals = Rc::new(RefCell::new(0));
        let (a, b) = (signals.clone(), signals.clone());
        f.panel
            .connect_path_renamed(move |_, _, _| *a.borrow_mut() += 1);
        f.panel
            .connect_path_deleted(move |_, _| *b.borrow_mut() += 1);
        assert!(rename(&f.panel, &f.root(), "other").is_err());
        assert!(delete(&f.panel, &f.root(), false).is_err());
        assert!(rename(&f.panel, &f.p("A.py"), "b.py").is_err());
        assert!(create(&f.panel, &f.root(), "A.py", false).is_err());
        assert_eq!(*signals.borrow(), 0);
    });
}

#[test]
fn test_activation_files_and_folder_toggle() {
    run(|| {
        let f = setup();
        let activated = Rc::new(RefCell::new(Vec::new()));
        let sink = activated.clone();
        f.panel
            .connect_file_activated(move |_, path| sink.borrow_mut().push(path.to_path_buf()));
        let tree = f.panel.tree();
        let column = tree.column(0).unwrap();
        let file = f.p("A.py");
        let row = f.panel.find_row(&file).unwrap();
        tree.row_activated(
            &impro_explorer::util::path_of(&f.panel.store(), &row),
            &column,
        );
        assert_eq!(*activated.borrow(), std::slice::from_ref(&file));
        let row = f.panel.find_row(&f.p("Zdir")).unwrap();
        let path = impro_explorer::util::path_of(&f.panel.store(), &row);
        tree.row_activated(&path, &column);
        assert!(tree.row_expanded(&path));
        tree.row_activated(&path, &column);
        assert!(!tree.row_expanded(&path));
        assert_eq!(*activated.borrow(), [file]);
    });
}

#[test]
fn test_refresh_and_rename_preserve_nested_expansion() {
    run(|| {
        let f = setup();
        let folder = f.p("Zdir");
        expand(&f.panel, &folder);
        expand(&f.panel, &folder.join("inner"));
        f.panel.select(&folder.join("inner/deep.py"));
        let expanded = f.panel.expanded_paths();
        f.panel.refresh();
        wait_idle(&f.panel);
        assert_eq!(f.panel.expanded_paths(), expanded);
        assert_eq!(f.panel.selected_path(), Some(folder.join("inner/deep.py")));
        let new = rename(&f.panel, &folder, "newdir").unwrap();
        assert!(f.panel.expanded_paths().contains(&new.join("inner")));
        assert!(f.panel.find_row(&new.join("inner/deep.py")).is_some());
    });
}

#[test]
fn test_new_targets_and_set_root() {
    run(|| {
        let f = setup();
        f.panel.tree().selection().unselect_all();
        assert_eq!(f.panel.target_folder(), f.root());
        f.panel.select(&f.p("A.py"));
        assert_eq!(f.panel.target_folder(), f.root());
        f.panel.select(&f.p("Zdir"));
        assert_eq!(f.panel.target_folder(), f.p("Zdir"));
        f.panel.set_root(&f.p("Zdir"));
        wait_idle(&f.panel);
        assert_eq!(f.panel.root(), f.p("Zdir"));
        assert_eq!(names(&f.panel, &f.p("Zdir")), ["inner"]);
    });
}

#[test]
#[cfg(unix)]
fn test_permission_error_and_symlink_cycle() {
    run(|| {
        let f = setup();
        let folder = f.p("Zdir");
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o000)).unwrap();
        expand(&f.panel, &folder);
        assert!(children(&f.panel, &folder).is_empty());
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
        let link = f.p("loop");
        std::os::unix::fs::symlink(f.root(), &link).unwrap();
        f.panel.refresh();
        wait_idle(&f.panel);
        assert!(children(&f.panel, &link).is_empty());
        assert_eq!(
            f.panel
                .store()
                .iter_n_children(f.panel.find_row(&link).as_ref()),
            0
        );
    });
}

fn stem_selection_dialog_fixture(
    panel: &ExplorerPanel,
    attempts: Rc<RefCell<Vec<String>>>,
) -> gtk::Dialog {
    let log = attempts.clone();
    let action: NameAction = Rc::new(move |name, done| {
        let first = {
            let mut log = log.borrow_mut();
            log.push(name);
            log.len() == 1
        };
        if first {
            done(Err(FsOpError::Invalid("Already exists".into())));
        } else {
            done(Ok(()));
        }
    });
    panel.name_dialog("Rename", "sample.py", action);
    panel.open_dialog().expect("dialog is open")
}

#[test]
fn test_name_dialog_keeps_errors_open_and_selects_stem() {
    run(|| {
        let f = setup();
        let attempts = Rc::new(RefCell::new(Vec::new()));
        let dialog = stem_selection_dialog_fixture(&f.panel, attempts.clone());
        let content = dialog.content_area().children();
        let entry = content
            .iter()
            .find_map(|w| w.clone().downcast::<gtk::Entry>().ok())
            .unwrap();
        let label = content
            .iter()
            .find_map(|w| w.clone().downcast::<gtk::Label>().ok())
            .unwrap();
        assert_eq!(label.text(), "");
        assert_eq!(entry.selection_bounds(), Some((0, 6)));
        entry.set_text("new.py");
        dialog.response(gtk::ResponseType::Ok);
        assert_eq!(label.text(), "Already exists");
        assert!(f.panel.open_dialog().is_some());
        dialog.response(gtk::ResponseType::Ok);
        assert_eq!(*attempts.borrow(), ["new.py", "new.py"]);
        assert!(f.panel.open_dialog().is_none());
    });
}

#[test]
fn test_a_new_file_opens_and_its_dialog_names_the_folder() {
    run(|| {
        let f = setup();
        let opened = Rc::new(RefCell::new(Vec::new()));
        let log = opened.clone();
        f.panel
            .connect_file_activated(move |_, path| log.borrow_mut().push(path.to_path_buf()));
        let place = Path::new(&root_name(&f)).join("Zdir");
        for (name, folder) in [("more", true), ("new.py", false)] {
            f.panel.select(&f.p("Zdir"));
            f.panel.new_dialog(folder);
            let dialog = f.panel.open_dialog().expect("dialog is open");
            let content = dialog.content_area().children();
            assert!(content
                .iter()
                .filter_map(|w| w.downcast_ref::<gtk::Label>())
                .any(|label| label.text() == format!("In {}", place.display())));
            let entry = content
                .iter()
                .find_map(|w| w.clone().downcast::<gtk::Entry>().ok())
                .unwrap();
            entry.set_text(name);
            dialog.response(gtk::ResponseType::Ok);
            let panel = f.panel.clone();
            pump_until("dialog closed", move || panel.open_dialog().is_none());
            assert!(f.p("Zdir").join(name).exists());
        }
        assert_eq!(*opened.borrow(), [f.p("Zdir").join("new.py")]);
    });
}

/// Press `keyval` on the explorer and report the actions the hooks saw.
fn press_on(panel: &ExplorerPanel, keyval: gdk::keys::Key, state: gdk::ModifierType) -> bool {
    panel.on_key(
        &key_event(keyval, state)
            .downcast::<gdk::EventKey>()
            .unwrap(),
    )
}

#[test]
fn test_shortcuts() {
    run(|| {
        let f = setup();
        let recorder = Recorder::default();
        recorder.install(&f.panel, None, |_| false);
        f.panel.select(&f.p("b.py"));
        assert!(press_on(&f.panel, key::F2, gdk::ModifierType::empty()));
        assert_eq!(
            recorder.names.borrow().last().unwrap(),
            &("Rename".to_owned(), "b.py".to_owned())
        );
        assert!(press_on(&f.panel, key::Delete, gdk::ModifierType::empty()));
        assert_eq!(recorder.confirms.borrow().len(), 1);
        assert!(press_on(
            &f.panel,
            key::N,
            gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::SHIFT_MASK
        ));
        assert_eq!(recorder.names.borrow().last().unwrap().0, "New Folder");
        // F5 is what lists a change made elsewhere; folder watching would race the check.
        f.panel.set_watch_folders(false);
        std::fs::File::create(f.p("external.txt")).unwrap();
        assert!(f.panel.find_row(&f.p("external.txt")).is_none());
        assert!(press_on(&f.panel, key::F5, gdk::ModifierType::empty()));
        wait_idle(&f.panel);
        assert!(f.panel.find_row(&f.p("external.txt")).is_some());
        assert!(!press_on(&f.panel, key::F1, gdk::ModifierType::empty()));
    });
}

#[test]
fn test_search_row_and_forwarding() {
    run(|| {
        let f = setup();
        let children = f.panel.children();
        assert_eq!(children.len(), 2);
        let notes = f.panel.notes_widgets();
        assert_eq!(children[1], notes.split.clone().upcast::<gtk::Widget>());
        assert_eq!(
            notes.split.child1().unwrap(),
            f.panel.search().upcast::<gtk::Widget>()
        );
        let search = f.panel.search();
        let row = search.children()[0].clone().downcast::<gtk::Box>().unwrap();
        assert_eq!(
            row.children()[0],
            search.close_button().upcast::<gtk::Widget>()
        );
        assert_eq!(row.children()[1], search.entry().upcast::<gtk::Widget>());
        let received = Rc::new(RefCell::new(Vec::new()));
        let sink = received.clone();
        f.panel
            .connect_search_result_activated(move |_, path, a, b, c| {
                sink.borrow_mut().push((path.to_path_buf(), a, b, c));
            });
        search.emit_by_name::<()>(
            "result-activated",
            &[
                &f.p("b.py").to_string_lossy().into_owned(),
                &3i32,
                &4i32,
                &5i32,
            ],
        );
        assert_eq!(*received.borrow(), [(f.p("b.py"), 3, 4, 5)]);
        let escaped = Rc::new(RefCell::new(0));
        let count = escaped.clone();
        f.panel
            .connect_search_escaped(move |_| *count.borrow_mut() += 1);
        search.emit_by_name::<()>("escaped", &[]);
        assert_eq!(*escaped.borrow(), 1);
        f.panel.set_current_file(Some(&f.p("A.py")));
        assert_eq!(search.current_path(), Some(f.p("A.py")));
        f.panel.set_current_file(None);
        assert_eq!(search.current_path(), None);
        f.panel.set_font_size(13.0);
        assert_eq!(search.font_size(), 13.0);
        let other = f.p("Zdir");
        f.panel.set_root(&other);
        assert_eq!(search.root(), other);
    });
}

#[test]
fn test_focus_search_with_query_and_clear() {
    run(|| {
        let f = setup();
        std::fs::write(f.p("b.py"), "needle").unwrap();
        f.panel.focus_search(Some("needle"));
        wait_idle(&f.panel);
        assert_eq!(f.panel.search().query(), "needle");
        assert_eq!(f.panel.search().results().total_matches, 1);
        f.panel.clear_search();
        assert_eq!(f.panel.search().query(), "");
        assert_eq!(
            f.panel.search().stack().visible_child_name().as_deref(),
            Some("content")
        );
    });
}

#[test]
fn test_shortcuts_ignored_when_search_has_focus() {
    run(|| {
        let f = setup();
        let recorder = Recorder::default();
        recorder.install(&f.panel, None, |_| false);
        f.panel.select(&f.p("b.py"));
        let window = common::window(&f.panel, 300, 500);
        for widget in [
            f.panel.search().entry().upcast::<gtk::Widget>(),
            f.panel.search().tree().upcast(),
        ] {
            widget.grab_focus();
            assert!(!press_on(&f.panel, key::F2, gdk::ModifierType::empty()));
        }
        assert!(recorder.names.borrow().is_empty());
        f.panel.tree().grab_focus();
        assert!(press_on(&f.panel, key::F2, gdk::ModifierType::empty()));
        assert_eq!(recorder.names.borrow().len(), 1);
        destroy(&window);
    });
}

#[test]
fn test_hidden_preference_filters_lazy_children_and_preserves_expansion() {
    run(|| {
        let f = setup();
        let folder = f.p("Zdir");
        std::fs::File::create(folder.join(".secret")).unwrap();
        std::fs::create_dir(f.p(".private")).unwrap();
        f.panel.refresh();
        wait_idle(&f.panel);
        expand(&f.panel, &folder);
        f.panel.select(&f.p("A.py"));
        f.panel.set_show_hidden(false);
        wait_idle(&f.panel);
        assert!(f.panel.find_row(&f.p(".hidden")).is_none());
        assert!(f.panel.find_row(&f.p(".private")).is_none());
        assert!(f.panel.find_row(&folder.join(".secret")).is_none());
        assert!(f.panel.expanded_paths().contains(&folder));
        assert_eq!(f.panel.selected_path(), Some(f.p("A.py")));
        f.panel.set_show_hidden(true);
        wait_idle(&f.panel);
        assert!(f.panel.find_row(&folder.join(".secret")).is_some());
        assert!(f.panel.find_row(&f.p(".hidden")).is_some());
    });
}

#[test]
fn test_current_file_reveals_nested_path_without_activating_it() {
    run(|| {
        let f = setup();
        let activated = Rc::new(RefCell::new(0));
        let count = activated.clone();
        f.panel
            .connect_file_activated(move |_, _| *count.borrow_mut() += 1);
        let path = f.p("Zdir/inner/deep.py");
        f.panel.set_current_file(Some(&path));
        wait_idle(&f.panel);
        assert_eq!(f.panel.selected_path(), Some(path.clone()));
        assert!(f.panel.expanded_paths().contains(&f.p("Zdir/inner")));
        assert_eq!(f.panel.search().current_path(), Some(path));
        f.panel.set_current_file(None);
        assert_eq!(f.panel.selected_path(), None);
        f.panel
            .set_current_file(Some(Path::new("/outside-project.py")));
        assert_eq!(f.panel.selected_path(), None);
        assert_eq!(*activated.borrow(), 0);
    });
}

fn confirm_text(request: &ConfirmRequest) -> (String, String) {
    (request.title.clone(), request.detail.clone())
}

#[test]
fn test_delete_defaults_confirmation_and_cancel() {
    run(|| {
        let f = setup();
        let path = f.p("A.py");
        f.panel.select(&path);
        assert!(f.panel.show_hidden());
        assert!(f.panel.confirm_delete());
        assert_eq!(f.panel.delete_mode(), DeleteMode::Delete);
        let recorder = Recorder::default();
        recorder.install(&f.panel, None, |_| false);
        f.panel.delete_dialog(None);
        assert_eq!(recorder.confirms.borrow().len(), 1);
        assert_eq!(
            confirm_text(&recorder.confirms.borrow()[0]).0,
            "Delete \"A.py\"?"
        );
        wait_idle(&f.panel);
        assert!(path.exists());
        recorder.install(&f.panel, None, |_| true);
        f.panel.delete_dialog(None);
        let p = path.clone();
        pump_until("file deleted", move || !p.exists());
        wait_idle(&f.panel);
    });
}

#[test]
fn test_disable_confirmation_skips_prompt_and_invalid_mode_keeps_setting() {
    run(|| {
        let f = setup();
        let path = f.p("A.py");
        f.panel.select(&path);
        f.panel.set_confirm_delete(false);
        assert!(DeleteMode::parse("invalid").is_err());
        assert_eq!(f.panel.delete_mode(), DeleteMode::Delete);
        let recorder = Recorder::default();
        recorder.install(&f.panel, None, |_| false);
        f.panel.delete_dialog(None);
        let p = path.clone();
        pump_until("file deleted", move || !p.exists());
        assert!(recorder.confirms.borrow().is_empty());
    });
}

fn trash_hook(destination: PathBuf) -> impro_explorer::explorer::RemoveHook {
    Arc::new(move |trash, path, _| {
        assert!(trash, "trash mode must request the trash");
        std::fs::rename(path, &destination).unwrap();
        Some(Ok(path.to_path_buf()))
    })
}

fn set_remove_hook(
    panel: &ExplorerPanel,
    recorder: &Recorder,
    remove: impro_explorer::explorer::RemoveHook,
    confirm: bool,
) {
    recorder.install(panel, None, move |_| confirm);
    let installed = recorder.clone();
    let hooks = DialogHooks {
        name_dialog: None,
        confirm_removal: Some(Rc::new({
            let confirms = installed.confirms.clone();
            move |request| {
                confirms.borrow_mut().push(request.clone());
                confirm
            }
        })),
        error_dialog: Some(Rc::new({
            let errors = installed.errors.clone();
            move |message| errors.borrow_mut().push(message.to_owned())
        })),
        remove: Some(remove),
    };
    panel.set_dialog_hooks(hooks);
}

#[test]
fn test_trash_success_updates_tree_and_emits_once() {
    run(|| {
        let f = setup();
        let path = f.p("A.py");
        let destination = f.p("trashed.py");
        f.panel.select(&path);
        f.panel.set_delete_mode(DeleteMode::Trash);
        f.panel.set_confirm_delete(false);
        let deleted = Rc::new(RefCell::new(Vec::new()));
        let sink = deleted.clone();
        f.panel
            .connect_path_deleted(move |_, item| sink.borrow_mut().push(item.to_path_buf()));
        let recorder = Recorder::default();
        set_remove_hook(&f.panel, &recorder, trash_hook(destination.clone()), true);
        f.panel.delete_dialog(None);
        let d = deleted.clone();
        pump_until("deleted", move || !d.borrow().is_empty());
        wait_idle(&f.panel);
        assert!(recorder.confirms.borrow().is_empty());
        assert_eq!(*deleted.borrow(), std::slice::from_ref(&path));
        assert!(f.panel.find_row(&path).is_none());
        assert!(destination.exists());
    });
}

#[test]
fn test_trash_fallback_requires_separate_permanent_confirmation() {
    run(|| {
        for confirm in [false, true] {
            for accept in [false, true] {
                let f = setup();
                let path = f.p("A.py");
                std::fs::write(&path, "keep").unwrap();
                f.panel.refresh();
                wait_idle(&f.panel);
                f.panel.select(&path);
                f.panel.set_delete_mode(DeleteMode::Trash);
                f.panel.set_confirm_delete(confirm);
                let recorder = Recorder::default();
                let hook: impro_explorer::explorer::RemoveHook = Arc::new(|trash, p, root| {
                    if trash {
                        Some(Err(FsOpError::TrashUnavailable("no trash".into())))
                    } else {
                        Some(impro_core::fsops::delete(p, Some(root)))
                    }
                });
                recorder.install(&f.panel, None, move |request| {
                    if request.title.starts_with("Move ") {
                        true
                    } else {
                        accept
                    }
                });
                let hooks = DialogHooks {
                    confirm_removal: Some(Rc::new({
                        let confirms = recorder.confirms.clone();
                        move |request| {
                            confirms.borrow_mut().push(request.clone());
                            request.title.starts_with("Move ") || accept
                        }
                    })),
                    remove: Some(hook),
                    ..DialogHooks::default()
                };
                f.panel.set_dialog_hooks(hooks);
                f.panel.delete_dialog(None);
                let expected = if confirm { 2 } else { 1 };
                let confirms = recorder.confirms.clone();
                pump_until("prompts", move || confirms.borrow().len() >= expected);
                wait_idle(&f.panel);
                pump(60);
                let prompts = recorder.confirms.borrow();
                assert_eq!(prompts.len(), expected, "confirm={confirm} accept={accept}");
                assert!(prompts
                    .last()
                    .unwrap()
                    .detail
                    .contains("Delete permanently instead?"));
                assert_eq!(path.exists(), !accept, "confirm={confirm} accept={accept}");
            }
        }
    });
}

#[test]
fn test_trash_permission_failure_reports_error_without_fallback() {
    run(|| {
        let f = setup();
        let path = f.p("A.py");
        f.panel.select(&path);
        f.panel.set_delete_mode(DeleteMode::Trash);
        f.panel.set_confirm_delete(false);
        let recorder = Recorder::default();
        let hook: impro_explorer::explorer::RemoveHook =
            Arc::new(|_, _, _| Some(Err(FsOpError::Io("Permission denied".into()))));
        set_remove_hook(&f.panel, &recorder, hook, true);
        f.panel.delete_dialog(None);
        let errors = recorder.errors.clone();
        pump_until("error reported", move || !errors.borrow().is_empty());
        assert_eq!(*recorder.errors.borrow(), ["Permission denied"]);
        assert!(recorder.confirms.borrow().is_empty());
        assert!(path.exists());
    });
}

#[test]
fn test_real_trash_moves_file_into_freedesktop_trash() {
    run(|| {
        let f = setup();
        let data = tempfile::tempdir_in(f.root()).unwrap();
        std::env::set_var("XDG_DATA_HOME", data.path());
        let path = f.p("A.py");
        f.panel.set_delete_mode(DeleteMode::Trash);
        let result = delete(&f.panel, &path, false);
        std::env::remove_var("XDG_DATA_HOME");
        assert!(result.is_ok(), "{result:?}");
        assert!(!path.exists());
        assert!(data.path().join("Trash/files/A.py").exists());
        assert!(data.path().join("Trash/info/A.py.trashinfo").exists());
    });
}

fn show_panel(f: &Fix, theme: &str) -> gtk::Window {
    impro_ui::apply_theme(themes::get_theme(Some(theme)), None, None, None).unwrap();
    let window = gtk::Window::new(gtk::WindowType::Toplevel);
    window.set_default_size(300, 400);
    window.add(&f.panel);
    window.show_all();
    window.present();
    let w = window.clone();
    pump_until("window active", move || w.is_active());
    window
}

fn row_pixel(window: &gtk::Window, tree: &gtk::TreeView, x: i32, y: i32) -> (u8, u8, u8) {
    let (x, y) = tree.convert_bin_window_to_widget_coords(x, y);
    let (x, y) = tree.translate_coordinates(window, x, y).unwrap();
    let pixbuf = window_pixbuf(&window.window().unwrap(), x, y, 1, 1).unwrap();
    let bytes = pixbuf.read_pixel_bytes();
    (bytes[0], bytes[1], bytes[2])
}

fn rgb(hex: &str) -> (u8, u8, u8) {
    let value = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).unwrap();
    (value(1), value(3), value(5))
}

#[test]
fn test_tree_geometry_square_selection_hover_and_live_themes() {
    run(|| {
        let f = setup();
        let window = show_panel(&f, "impro-dark");
        let tree = f.panel.tree();
        f.panel.select(&f.p("A.py"));
        f.panel.search().entry().grab_focus();
        window.set_focus_visible(false);
        let path = tree.selection().selected_rows().0[0].clone();
        for name in ["impro-dark", "impro-light"] {
            let theme = themes::get_theme(Some(name));
            impro_ui::apply_theme(theme, None, None, None).unwrap();
            let t = tree.clone();
            pump_until("tree allocated", move || t.allocated_width() > 1);
            let column = tree.column(0).unwrap();
            let area = tree.background_area(Some(&path), Some(&column));
            // The name's line plus 8 px, at least 24 px (25 px for 10 pt text at 96 dpi).
            let context = tree.pango_context();
            let mut font = context.font_description().unwrap_or_default();
            font.set_size((f.panel.font_size() * f64::from(pango::SCALE)) as i32);
            let metrics = context.metrics(Some(&font), None);
            let line = f64::from(metrics.ascent() + metrics.descent()) / f64::from(pango::SCALE);
            assert_eq!(area.height(), 24.max((line + 0.999) as i32 + 8));
            // Zed's project panel: full-width square rows, 20 px per level, folder glyphs
            // instead of disclosure triangles.
            assert_eq!(tree.margin_start(), 0);
            assert_eq!(tree.margin_end(), 0);
            assert!(!tree.shows_expanders());
            assert_eq!(tree.level_indentation(), 20);
            let sidebar = rgb(&theme.ui["sidebar_bg"]);
            let overlay = rgb(&theme.ui["overlay"]);
            let tint = |alpha: f64| {
                let mix = |a: u8, b: u8| {
                    (f64::from(a) * (1.0 - alpha) + f64::from(b) * alpha).round() as u8
                };
                (
                    mix(sidebar.0, overlay.0),
                    mix(sidebar.1, overlay.1),
                    mix(sidebar.2, overlay.2),
                )
            };
            let (selected, hovered) = (tint(0.095), tint(0.045));
            let close = |p: (u8, u8, u8), t: (u8, u8, u8)| {
                p.0.abs_diff(t.0) <= 1 && p.1.abs_diff(t.1) <= 1 && p.2.abs_diff(t.2) <= 1
            };
            // The selection fills the row out to its corner.
            let (w, t) = (window.clone(), tree.clone());
            let (ax, ay) = (area.x(), area.y());
            pump_until("selected corner", move || {
                close(row_pixel(&w, &t, ax, ay), selected)
            });
            let (w, t) = (window.clone(), tree.clone());
            let (cx, cy) = (area.width() - 15, area.y() + area.height() / 2);
            pump_until("selection tint", move || {
                close(row_pixel(&w, &t, cx, cy), selected)
            });
            // A real pointer hover gives the lighter tint, without a timed fade.
            tree.selection().unselect_all();
            let origin = tree.bin_window().unwrap().origin();
            let display = gdk::Display::default().unwrap();
            let pointer = display.default_seat().unwrap().pointer().unwrap();
            pointer.warp(
                &gdk::Screen::default().unwrap(),
                origin.1 + cx,
                origin.2 + cy,
            );
            let (w, t) = (window.clone(), tree.clone());
            pump_until("hover tint", move || {
                close(row_pixel(&w, &t, cx, cy), hovered)
            });
            pointer.warp(&gdk::Screen::default().unwrap(), 0, 0);
            let (w, t) = (window.clone(), tree.clone());
            pump_until("hover cleared", move || {
                row_pixel(&w, &t, cx, cy) == sidebar
            });
            f.panel.select(&f.p("A.py"));
            f.panel.search().entry().grab_focus();
        }
        destroy(&window);
    });
}

#[test]
fn test_header_icons_accessibility_and_instant_css_for_all_themes() {
    run(|| {
        let f = setup();
        let window = show_panel(&f, "impro-dark");
        let header = f.panel.children()[0]
            .clone()
            .downcast::<gtk::Box>()
            .unwrap();
        let name = |w: &gtk::Widget| {
            atk::prelude::AtkObjectExt::name(&w.accessible().unwrap()).map(|n| n.to_string())
        };
        assert_eq!(name(header.upcast_ref()).as_deref(), Some("EXPLORER"));
        // The header names the project folder and ends with the search button; New File, New
        // Folder and Refresh are in the tree's context menu, the notes in the Notes menu.
        let root = f.root();
        let folder = root.file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(f.panel.header_title(), folder);
        let search = header
            .children()
            .last()
            .unwrap()
            .clone()
            .downcast::<gtk::ToggleButton>()
            .unwrap();
        assert_eq!(
            name(search.upcast_ref()).as_deref(),
            Some("Search in files")
        );
        assert!(!f.panel.search_row_visible());
        // The search row takes the header's place, and its magnifier brings the header back.
        for close_with_magnifier in [false, true] {
            search.set_active(true);
            assert!(f.panel.search_row_visible());
            window.show_all();
            assert!(!header.is_visible());
            if close_with_magnifier {
                f.panel.search().close_button().clicked();
            } else {
                search.set_active(false);
            }
            assert!(!f.panel.search_row_visible());
            assert!(header.is_visible());
        }
        assert!(!search.is_active());
        for label in ["New File", "New Folder", "Refresh"] {
            let button = f.panel.header_button(label).unwrap();
            assert!(!button.is_ancestor(&header));
        }
        for theme in themes::themes() {
            let css = impro_ui::style::build_css(theme);
            impro_ui::style::create_provider(&css).unwrap_or_else(|e| panic!("{}: {e}", theme.id));
            assert!(!impro_explorer::explorer_css(&theme.ui).contains("transition:"));
        }
        destroy(&window);
    });
}

#[test]
fn test_header_actions_create_in_selected_folder_and_refresh() {
    run(|| {
        let f = setup();
        let window = show_panel(&f, "impro-dark");
        let folder = f.p("Zdir");
        f.panel.select(&folder);
        let recorder = Recorder::default();
        recorder.install(
            &f.panel,
            Some(Rc::new(|title: &str| {
                if title == "New File" {
                    "created.txt".into()
                } else {
                    "created-folder".into()
                }
            })),
            |_| true,
        );
        f.panel.header_button("New File").unwrap().clicked();
        let p = folder.join("created.txt");
        pump_until("file created", {
            let p = p.clone();
            move || p.is_file()
        });
        wait_idle(&f.panel);
        assert_eq!(f.panel.selected_path(), Some(p));
        f.panel.header_button("New Folder").unwrap().clicked();
        let p = folder.join("created-folder");
        pump_until("folder created", {
            let p = p.clone();
            move || p.is_dir()
        });
        wait_idle(&f.panel);
        assert_eq!(f.panel.selected_path(), Some(p.clone()));
        let external = folder.join("external.txt");
        // The Refresh button is what lists a change made elsewhere; watching would race it.
        f.panel.set_watch_folders(false);
        std::fs::File::create(&external).unwrap();
        assert!(f.panel.find_row(&external).is_none());
        f.panel.header_button("Refresh").unwrap().clicked();
        wait_idle(&f.panel);
        assert!(f.panel.find_row(&external).is_some());
        assert_eq!(f.panel.selected_path(), Some(p));
        destroy(&window);
    });
}

#[test]
fn test_delete_menu_item_inherits_base_padding_square_corners_and_danger() {
    run(|| {
        let f = setup();
        let window = show_panel(&f, "impro-dark");
        f.panel.select(&f.p("A.py"));
        let menu = f.panel.build_menu();
        let item = menu
            .children()
            .into_iter()
            .filter_map(|w| w.downcast::<gtk::MenuItem>().ok())
            .find(|i| i.label().as_deref() == Some("Delete"))
            .unwrap();
        assert!(item.is_sensitive());
        let context = item.style_context();
        assert!(context.has_class("destructive-action"));
        let expected = rgb(&themes::get_theme(Some("impro-dark")).ui["danger"]);
        for state in [gtk::StateFlags::NORMAL, gtk::StateFlags::PRELIGHT] {
            #[allow(deprecated)]
            let colour = context.color(state);
            let got = (
                (colour.red() * 255.0).round() as u8,
                (colour.green() * 255.0).round() as u8,
                (colour.blue() * 255.0).round() as u8,
            );
            assert_eq!(got, expected);
            #[allow(deprecated)]
            let padding = context.padding(state);
            assert_eq!(
                (padding.top, padding.right, padding.bottom, padding.left),
                (6, 8, 6, 8)
            );
            let radius: i32 = context
                .style_property_for_state("border-radius", state)
                .get()
                .unwrap();
            assert_eq!(radius, 0);
        }
        unsafe { menu.destroy() };
        destroy(&window);
    });
}

#[test]
fn test_menu_sensitivity_for_root_and_selection() {
    run(|| {
        let f = setup();
        f.panel.select(&f.root());
        let menu = f.panel.build_menu();
        let state = |label: &str| {
            menu.children()
                .into_iter()
                .filter_map(|w| w.downcast::<gtk::MenuItem>().ok())
                .find(|i| i.label().as_deref() == Some(label))
                .map(|i| i.is_sensitive())
                .unwrap()
        };
        assert!(state("New File..."));
        assert!(!state("Rename..."));
        assert!(!state("Delete"));
        assert!(state("Copy Path"));
        unsafe { menu.destroy() };
    });
}

#[test]
#[cfg(unix)]
fn test_no_filesystem_work_needed_on_main_thread_for_selection_target() {
    run(|| {
        // The target folder is derived from the model icon, so no stat call is needed.
        let f = setup();
        let link = f.p("linkdir");
        std::os::unix::fs::symlink(f.p("adir"), &link).unwrap();
        f.panel.refresh();
        wait_idle(&f.panel);
        f.panel.select(&link);
        assert_eq!(f.panel.target_folder(), f.root());
    });
}

#[test]
fn test_set_of_expanded_paths_helper_is_consistent() {
    run(|| {
        let f = setup();
        let expected: HashSet<PathBuf> = [f.root()].into_iter().collect();
        assert_eq!(f.panel.expanded_paths(), expected);
    });
}

/// Folders of various sizes around the head/tail boundary load in exact sorted order.
#[test]
fn test_large_folders_load_in_order_and_refresh_merges_in_place() {
    run(|| {
        for count in [0usize, 1, 399, 400, 401, 2500] {
            let f = setup();
            let big = f.p("big");
            std::fs::create_dir(&big).unwrap();
            for i in 0..count {
                // Mixed case, digits and a few folders exercise the folder/name ordering.
                let name = if i % 97 == 0 {
                    format!("dir{i:05}")
                } else if i % 3 == 0 {
                    format!("File_{i:05}.dat")
                } else {
                    format!("file_{i:05}.dat")
                };
                if i % 97 == 0 {
                    std::fs::create_dir(big.join(&name)).unwrap();
                } else {
                    std::fs::File::create(big.join(&name)).unwrap();
                }
            }
            f.panel.refresh();
            wait_idle(&f.panel);
            expand(&f.panel, &big);
            let listed = names(&f.panel, &big);
            let mut expected: Vec<(bool, String, String)> = std::fs::read_dir(&big)
                .unwrap()
                .map(|e| {
                    let e = e.unwrap();
                    let name = e.file_name().to_string_lossy().into_owned();
                    (!e.file_type().unwrap().is_dir(), name.to_lowercase(), name)
                })
                .collect();
            expected.sort();
            let expected: Vec<String> = expected.into_iter().map(|(_, _, n)| n).collect();
            assert_eq!(listed, expected, "{count} entries");
            // Folders keep their placeholder child, files have none.
            let rows = children(&f.panel, &big);
            for row in rows.iter().step_by(61) {
                let path = PathBuf::from(row[2].clone().unwrap());
                let is_dir = row[0].as_deref() == Some("folder");
                let child_rows = f
                    .panel
                    .store()
                    .iter_n_children(f.panel.find_row(&path).as_ref());
                assert_eq!(child_rows, i32::from(is_dir), "{}", path.display());
            }
            if count >= 399 {
                // Merge a change into the big folder without rebuilding it.
                std::fs::remove_file(big.join(&expected[expected.len() / 2])).unwrap();
                std::fs::File::create(big.join("added_in_the_middle.dat")).unwrap();
                f.panel.refresh();
                wait_idle(&f.panel);
                let listed = names(&f.panel, &big);
                assert_eq!(listed.len(), expected.len(), "{count}: one out, one in");
                assert!(listed.contains(&"added_in_the_middle.dat".to_owned()));
                assert!(!listed.contains(&expected[expected.len() / 2]));
                let mut resorted = listed.clone();
                resorted.sort_by_key(|n| {
                    (
                        !std::path::Path::new(&big).join(n).is_dir(),
                        n.to_lowercase(),
                        n.clone(),
                    )
                });
                assert_eq!(listed, resorted, "{count}: order after merge");
            }
        }
    });
}

#[test]
fn test_big_folder_stays_responsive_while_loading() {
    run(|| {
        let f = setup();
        let big = f.p("big");
        std::fs::create_dir(&big).unwrap();
        for i in 0..6000 {
            std::fs::File::create(big.join(format!("file_{i:05}"))).unwrap();
        }
        f.panel.refresh();
        wait_idle(&f.panel);
        let row = f.panel.find_row(&big).unwrap();
        let tree_path = impro_explorer::util::path_of(&f.panel.store(), &row);
        let longest = std::cell::Cell::new(std::time::Duration::ZERO);
        let ticks = std::cell::Cell::new(0u32);
        f.panel.tree().expand_row(&tree_path, false);
        let context = glib::MainContext::default();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while f.panel.is_busy() && std::time::Instant::now() < deadline {
            let started = std::time::Instant::now();
            if context.iteration(false) {
                longest.set(longest.get().max(started.elapsed()));
                ticks.set(ticks.get() + 1);
            } else {
                std::thread::sleep(std::time::Duration::from_micros(300));
            }
        }
        assert_eq!(names(&f.panel, &big).len(), 6000);
        // The listing arrives in many slices rather than one blocking insertion. (A debug
        // build is several times slower than the release numbers in the report.)
        assert!(ticks.get() >= 3, "{} dispatches", ticks.get());
        assert!(
            longest.get() < std::time::Duration::from_millis(250),
            "{:?}",
            longest.get()
        );
    });
}

fn notes_folder(f: &Fix) -> PathBuf {
    f.p(".impro").join("Notes")
}

#[test]
fn test_notes_section_keeps_tree_and_lists_markdown_notes() {
    run(|| {
        let f = setup();
        let window = show_panel(&f, "impro-dark");
        let notes = f.panel.notes_widgets();
        assert!(!f.panel.notes_section_visible());
        notes.button.clicked();
        assert!(f.panel.notes_section_visible());
        assert_eq!(
            f.panel.search().parent().unwrap(),
            notes.split.clone().upcast::<gtk::Widget>()
        );
        assert!(!notes_folder(&f).exists());
        assert_eq!(notes.stack.visible_child_name().as_deref(), Some("empty"));
        let new_file = f.panel.header_button("New File").unwrap();
        assert_eq!(
            atk::prelude::AtkObjectExt::name(&new_file.accessible().unwrap()).as_deref(),
            Some("New File")
        );
        // The header holds the project folder and search; New Folder is in the context menu.
        assert!(!f
            .panel
            .header_button("New Folder")
            .unwrap()
            .is_ancestor(&f.panel));
        std::fs::create_dir_all(notes_folder(&f)).unwrap();
        for name in ["b note.md", "A.md", "skip.txt"] {
            std::fs::write(notes_folder(&f).join(name), "x").unwrap();
        }
        std::fs::create_dir(notes_folder(&f).join("dir.md")).unwrap();
        f.panel.header_button("Refresh").unwrap().clicked();
        let store = notes.store.clone();
        pump_until("notes listed", move || store.iter_n_children(None) == 2);
        let mut listed = Vec::new();
        let iter = notes.store.iter_first().unwrap();
        loop {
            listed.push(impro_explorer::util::string(&notes.store, &iter, 1));
            if !notes.store.iter_next(&iter) {
                break;
            }
        }
        assert_eq!(listed, ["A", "b note"]);
        let opened = Rc::new(RefCell::new(Vec::new()));
        let sink = opened.clone();
        f.panel
            .connect_file_activated(move |_, path| sink.borrow_mut().push(path.to_path_buf()));
        notes.tree.row_activated(
            &gtk::TreePath::from_indicesv(&[1]),
            &notes.tree.column(0).unwrap(),
        );
        assert_eq!(*opened.borrow(), [notes_folder(&f).join("b note.md")]);
        notes.button.clicked();
        assert!(!f.panel.notes_section_visible());
        assert!(f.panel.tree().is_drawable());
        destroy(&window);
    });
}

#[test]
fn test_new_note_button_creates_lazily_suffixes_and_opens() {
    run(|| {
        let f = setup();
        let window = show_panel(&f, "impro-dark");
        let opened = Rc::new(RefCell::new(Vec::new()));
        let sink = opened.clone();
        f.panel
            .connect_file_activated(move |_, path| sink.borrow_mut().push(path.to_path_buf()));
        let recorder = Recorder::default();
        recorder.install(&f.panel, Some(Rc::new(|_| "coffi shop".to_owned())), |_| {
            true
        });
        f.panel.show_notes_section(true);
        let notes = f.panel.notes_widgets();
        notes.new_button.clicked();
        notes.new_button.clicked();
        assert!(recorder
            .names
            .borrow()
            .iter()
            .all(|(title, _)| title == "New Note"));
        let seen = opened.clone();
        pump_until("both notes opened", move || seen.borrow().len() == 2);
        wait_idle(&f.panel);
        let (first, second) = (
            notes_folder(&f).join("coffi shop.md"),
            notes_folder(&f).join("coffi shop 2.md"),
        );
        assert_eq!(*opened.borrow(), [first.clone(), second.clone()]);
        assert_eq!(std::fs::read_to_string(&first).unwrap(), "# coffi shop\n\n");
        let store = notes.store.clone();
        pump_until("both listed", move || store.iter_n_children(None) == 2);
        let panel = f.panel.clone();
        let wanted = second.clone();
        pump_until("second selected", move || {
            panel.selected_note().as_deref() == Some(wanted.as_path())
        });
        let iter = notes.store.iter_first().unwrap();
        let mut names = vec![impro_explorer::util::string(&notes.store, &iter, 1)];
        while notes.store.iter_next(&iter) {
            names.push(impro_explorer::util::string(&notes.store, &iter, 1));
        }
        assert_eq!(names, ["coffi shop", "coffi shop 2"]);
        assert!(f.panel.find_row(&f.p(".impro")).is_some());
        destroy(&window);
    });
}

#[test]
fn test_note_name_errors_keep_dialog_open() {
    run(|| {
        let f = setup();
        for name in ["", "   ", "a/b"] {
            let result = await_op(&f.panel, |done| f.panel.create_note(name, Some(done)));
            let error = result.expect_err(name);
            assert!(!error.to_string().is_empty(), "{name:?}");
        }
        assert!(!f.p(".impro").exists());
    });
}

#[test]
fn test_search_keeps_notes_section_visible() {
    run(|| {
        let f = setup();
        f.panel.show_notes_section(true);
        f.panel.focus_search(Some("needle"));
        wait_idle(&f.panel);
        assert!(f.panel.notes_section_visible());
        assert_eq!(
            f.panel.search().parent().unwrap(),
            f.panel.notes_widgets().split.upcast::<gtk::Widget>()
        );
    });
}

#[test]
fn test_reveal_deeply_nested_path_and_latest_request_wins() {
    run(|| {
        let f = setup();
        let deep = f.p("a/b/c/d/e/f");
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::write(deep.join("file.txt"), "x").unwrap();
        std::fs::create_dir_all(f.p("a/other/deeper")).unwrap();
        std::fs::write(f.p("a/other/deeper/second.txt"), "x").unwrap();
        f.panel.refresh();
        wait_idle(&f.panel);
        // Every level needs its own asynchronous listing before the next can open.
        f.panel.set_current_file(Some(&deep.join("file.txt")));
        wait_idle(&f.panel);
        assert_eq!(f.panel.selected_path(), Some(deep.join("file.txt")));
        for level in ["a", "a/b", "a/b/c", "a/b/c/d", "a/b/c/d/e", "a/b/c/d/e/f"] {
            assert!(f.panel.expanded_paths().contains(&f.p(level)), "{level}");
        }
        // A second request before the first finished replaces it.
        f.panel.set_current_file(Some(&f.p("Zdir/inner/deep.py")));
        f.panel
            .set_current_file(Some(&f.p("a/other/deeper/second.txt")));
        wait_idle(&f.panel);
        assert_eq!(
            f.panel.selected_path(),
            Some(f.p("a/other/deeper/second.txt"))
        );
    });
}

fn tree_key(f: &Fix, keyval: gdk::keys::Key, state: gdk::ModifierType) -> bool {
    f.panel
        .tree()
        .emit_by_name::<bool>("key-press-event", &[&key_event(keyval, state)])
}

#[test]
fn test_zed_keys_expand_enter_collapse_towards_the_root() {
    run(|| {
        let f = setup();
        let window = show_panel(&f, "impro-dark");
        let none = gdk::ModifierType::empty();
        f.panel.select(&f.p("Zdir"));
        f.panel.tree().grab_focus();
        // Right expands a closed folder...
        assert!(tree_key(&f, key::Right, none));
        wait_idle(&f.panel);
        assert!(f.panel.expanded_paths().contains(&f.p("Zdir")));
        assert_eq!(f.panel.selected_path(), Some(f.p("Zdir")));
        // ...and moves into an open one.
        assert!(tree_key(&f, key::Right, none));
        assert_eq!(f.panel.selected_path(), Some(f.p("Zdir/inner")));
        // Left on a closed folder closes the open folder above it and selects that.
        assert!(tree_key(&f, key::Left, none));
        assert_eq!(f.panel.selected_path(), Some(f.p("Zdir")));
        assert!(!f.panel.expanded_paths().contains(&f.p("Zdir")));
        // Ctrl+Left closes every folder but the root.
        expand(&f.panel, &f.p("Zdir"));
        expand(&f.panel, &f.p("Zdir/inner"));
        assert!(tree_key(&f, key::Left, gdk::ModifierType::CONTROL_MASK));
        let open = f.panel.expanded_paths();
        assert_eq!(open, [f.root()].into_iter().collect::<HashSet<_>>());
        destroy(&window);
    });
}

#[test]
fn test_single_click_toggles_folders_and_previews_files() {
    run(|| {
        let f = setup();
        let window = show_panel(&f, "impro-dark");
        let previewed = Rc::new(RefCell::new(Vec::new()));
        let activated = Rc::new(RefCell::new(Vec::new()));
        let p = previewed.clone();
        f.panel
            .connect_file_previewed(move |_, path| p.borrow_mut().push(path.to_path_buf()));
        let a = activated.clone();
        f.panel
            .connect_file_activated(move |_, path| a.borrow_mut().push(path.to_path_buf()));
        f.panel.click(&f.p("A.py"));
        assert_eq!(*previewed.borrow(), vec![f.p("A.py")]);
        assert!(activated.borrow().is_empty());
        f.panel.click(&f.p("Zdir"));
        wait_idle(&f.panel);
        assert!(f.panel.expanded_paths().contains(&f.p("Zdir")));
        f.panel.click(&f.p("Zdir"));
        assert!(!f.panel.expanded_paths().contains(&f.p("Zdir")));
        // Space opens the selected file the same way.
        f.panel.select(&f.p("b.py"));
        assert!(tree_key(&f, key::space, gdk::ModifierType::empty()));
        assert_eq!(previewed.borrow().last(), Some(&f.p("b.py")));
        assert!(activated.borrow().is_empty());
        destroy(&window);
    });
}

#[test]
fn test_sticky_folders_pin_the_parents_of_the_first_visible_row() {
    run(|| {
        let f = setup();
        let many = f.p("many");
        std::fs::create_dir(&many).unwrap();
        for i in 0..80 {
            std::fs::File::create(many.join(format!("file_{i:02}.txt"))).unwrap();
        }
        f.panel.refresh();
        wait_idle(&f.panel);
        let window = show_panel(&f, "impro-dark");
        expand(&f.panel, &many);
        wait_idle(&f.panel);
        assert!(f.panel.sticky_folders().is_empty());
        // Scroll well into the folder: the root and the folder stay pinned. The adjustment is
        // set directly (`scroll_to_cell` animates, and an animation only advances while the
        // test window is painted), and again if GTK, still measuring the new rows, puts its
        // previous top row back.
        let tree = f.panel.tree();
        let adjustment = tree.vadjustment().expect("tree adjustment");
        let row = f.panel.find_row(&many.join("file_40.txt")).unwrap();
        let path = f.panel.store().path(&row).unwrap();
        let column = tree.column(0).unwrap();
        let top =
            adjustment.value() + f64::from(tree.background_area(Some(&path), Some(&column)).y());
        let panel = f.panel.clone();
        let folder = many.clone();
        let scroll = adjustment.clone();
        pump_until("pinned folders", move || {
            if (scroll.value() - top).abs() > 1.0 {
                scroll.set_value(top);
            }
            // The header stands for the root: only the folder is pinned.
            panel.sticky_folders() == vec![folder.clone()]
        });
        // Back at the top nothing is pinned.
        adjustment.set_value(0.0);
        let panel = f.panel.clone();
        pump_until("nothing pinned", move || panel.sticky_folders().is_empty());
        destroy(&window);
    });
}

#[test]
fn test_scan_folds_chains_of_single_folder_folders() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    std::fs::create_dir_all(root.join("a/b/c")).unwrap();
    std::fs::File::create(root.join("a/b/c/file.rs")).unwrap();
    std::fs::create_dir_all(root.join("p/q")).unwrap();
    std::fs::File::create(root.join("p/file.txt")).unwrap();
    std::fs::create_dir_all(root.join("x/y")).unwrap();
    std::fs::create_dir_all(root.join("z/.hidden")).unwrap();
    std::fs::File::create(root.join("top.txt")).unwrap();
    let sep = std::path::MAIN_SEPARATOR;
    let listing = |hidden: bool, fold: bool| -> Vec<(String, PathBuf)> {
        impro_explorer::explorer::scan_dir_folding(root, hidden, true, fold)
            .into_iter()
            .map(|entry| (entry.name, impro_explorer::util::decode_path(&entry.path)))
            .collect()
    };
    // `a` holds only `b`, which holds only `c`: one entry, standing for `c`. `p` holds a
    // file as well, `x/y` ends in an empty folder and `z` holds only a hidden folder.
    assert_eq!(
        listing(false, true),
        vec![
            (format!("a{sep}b{sep}c"), root.join("a/b/c")),
            ("p".to_owned(), root.join("p")),
            (format!("x{sep}y"), root.join("x/y")),
            ("z".to_owned(), root.join("z")),
            ("top.txt".to_owned(), root.join("top.txt")),
        ]
    );
    // Hidden folders count once they are shown.
    assert!(listing(true, true).contains(&(format!("z{sep}.hidden"), root.join("z/.hidden"))));
    // Without folding, every folder is its own entry.
    let plain: Vec<String> = listing(false, false).into_iter().map(|(n, _)| n).collect();
    assert_eq!(plain, ["a", "p", "x", "z", "top.txt"]);
}

/// The tree path of the row standing for `path`, to compare rows.
fn row_path(panel: &ExplorerPanel, path: &Path) -> Option<String> {
    let row = panel.find_row(path)?;
    Some(
        impro_explorer::util::path_of(&panel.store(), &row)
            .to_str()
            .to_string(),
    )
}

#[test]
fn test_auto_fold_rows_lookup_reveal_and_switching_off() {
    run(|| {
        let f = setup();
        let sep = std::path::MAIN_SEPARATOR;
        assert!(!f.panel.auto_fold());
        f.panel.set_auto_fold(true);
        assert!(f.panel.auto_fold());
        wait_idle(&f.panel);
        // `Zdir` holds only `inner`: they share a row standing for `inner`.
        let root_names = names(&f.panel, &f.root());
        assert!(
            root_names.contains(&format!("Zdir{sep}inner")),
            "{root_names:?}"
        );
        assert!(!root_names.contains(&"Zdir".to_owned()));
        // `adir` is empty: nothing to fold.
        assert!(root_names.contains(&"adir".to_owned()));
        let folded = row_path(&f.panel, &f.p("Zdir/inner")).expect("folded row");
        assert_eq!(row_path(&f.panel, &f.p("Zdir")), Some(folded));
        let row = f.panel.find_row(&f.p("Zdir")).unwrap();
        assert_eq!(
            impro_explorer::util::decode_path(&impro_explorer::util::string(
                &f.panel.store(),
                &row,
                2
            )),
            f.p("Zdir/inner")
        );
        // Revealing a file inside opens the folded row and selects the file.
        let deep = f.p("Zdir/inner/deep.py");
        f.panel.set_current_file(Some(&deep));
        wait_idle(&f.panel);
        let panel = f.panel.clone();
        let wanted = deep.clone();
        pump_until("revealed", move || {
            panel.selected_path() == Some(wanted.clone())
        });
        assert!(f.panel.expanded_paths().contains(&f.p("Zdir/inner")));
        assert_eq!(names(&f.panel, &f.p("Zdir/inner")), ["deep.py"]);
        // Switching folding off restores both folders, still open, and the selection.
        f.panel.set_auto_fold(false);
        wait_idle(&f.panel);
        let panel = f.panel.clone();
        let (zdir, inner) = (f.p("Zdir"), f.p("Zdir/inner"));
        pump_until("unfolded and open", move || {
            let open = panel.expanded_paths();
            open.contains(&zdir) && open.contains(&inner)
        });
        assert!(names(&f.panel, &f.root()).contains(&"Zdir".to_owned()));
        assert_eq!(names(&f.panel, &f.p("Zdir")), ["inner"]);
        assert_eq!(f.panel.selected_path(), Some(deep));
    });
}

#[test]
fn test_folds_split_and_merge_when_folders_change_on_disk() {
    run(|| {
        let f = setup();
        let sep = std::path::MAIN_SEPARATOR;
        f.panel.set_auto_fold(true);
        wait_idle(&f.panel);
        expand(&f.panel, &f.p("Zdir/inner"));
        pump(50);
        // `Zdir` is inside the folded row: it is watched too, through the root's listing.
        assert!(f.panel.watched_folders().contains(&f.p("Zdir")));
        // A file next to `inner` splits the fold; the folders stay open.
        std::fs::File::create(f.p("Zdir/note.txt")).unwrap();
        let panel = f.panel.clone();
        let (root, zdir) = (f.root(), f.p("Zdir"));
        pump_until("fold split", move || {
            names(&panel, &root).contains(&"Zdir".to_owned())
                && names(&panel, &zdir) == ["inner", "note.txt"]
        });
        assert!(f.panel.expanded_paths().contains(&f.p("Zdir")));
        assert!(f.panel.expanded_paths().contains(&f.p("Zdir/inner")));
        // Without it the folders share a row again, open, with their contents.
        std::fs::remove_file(f.p("Zdir/note.txt")).unwrap();
        let panel = f.panel.clone();
        let (root, folded, inner) = (f.root(), format!("Zdir{sep}inner"), f.p("Zdir/inner"));
        pump_until("fold merged", move || {
            names(&panel, &root).contains(&folded) && names(&panel, &inner) == ["deep.py"]
        });
        assert!(f.panel.expanded_paths().contains(&f.p("Zdir/inner")));
    });
}
