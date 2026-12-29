mod common;
use common::*;
use gtk::prelude::*;

#[test]
fn test_default_layout_and_title() {
    run(|| {
        let h = Harness::new();
        let w = &h.w;
        assert_eq!(w.window.title().as_deref(), Some("impro"));
        assert_eq!(w.titlebar.title_label().text(), "impro");
        assert_eq!(w.window.default_size(), (1200, 750));
        assert_eq!(w.sidebar.position(), 300);
        assert_eq!(w.dock.orientation(), gtk::Orientation::Horizontal);
        assert_eq!(w.dock_bottom.orientation(), gtk::Orientation::Vertical);
        assert_eq!(w.dock.child1(), Some(w.dock_bottom.clone().upcast()));
        assert_eq!(
            w.dock_bottom.child2(),
            Some(w.terminal_bottom.clone().upcast())
        );
        assert!(w.titlebar.explorer_button().is_active());
        assert!(w.titlebar.bottom_dock_button().is_active());
        assert!(w.terminal_bottom.is_visible());
        assert!(!w.terminal_right.is_visible());
        assert_eq!(w.terminal_bottom.terminal_count(), 1);
        assert_eq!(w.terminal_right.pane_count(), 0);
        assert!(!w.terminal_bottom.stacked());
        assert!(w.terminal_right.stacked());
        assert!(w.settings_dialog().is_none());
        assert!(w.graph_views().is_empty());
        assert!(w.gitgraph_views().is_empty());
        let palette = w
            .command_palette()
            .expect("palette warmed after first paint");
        assert!(palette.is_realized());
        assert!(!palette.is_visible());
        assert!(!palette.is_open());
        assert!(w.overlay.prompt().is_none());
    });
}
#[test]
fn test_both_docks_allocated() {
    run(|| {
        let h = Harness::new();
        h.w.toggle_terminal_right();
        poll(|| h.w.layout_ready());
        frame(&h.w.window);
        poll(|| h.w.terminal_right.allocated_width() >= 380);
        frame(&h.w.window);
        let w = &h.w;
        let width = w.terminal_right.allocated_width();
        assert!(
            (width - (w.dock.allocated_width() as f64 * 0.4).round() as i32).abs() <= 1
                || width == 380
        );
        assert!(w.editor.allocated_width() >= 300);
        assert!(
            (w.terminal_bottom.allocated_height()
                - (w.dock_bottom.allocated_height() as f64 * 0.3).round() as i32)
                .abs()
                <= 1
        );
        assert!(w.max_allocation_us() < 4000);
    });
}
#[test]
fn test_hidden_dock_stays_hidden_after_show_all() {
    run(|| {
        let h = Harness::new();
        h.w.toggle_terminal_bottom();
        h.w.toggle_terminal_right();
        h.w.window.show_all();
        assert!(!h.w.terminal_bottom.is_visible());
        assert!(h.w.terminal_right.is_visible());
    });
}
#[test]
fn test_last_closed_hides_each_dock_and_show_respawns() {
    run(|| {
        let h = Harness::new();
        h.w.toggle_terminal_right();
        for panel in [&h.w.terminal_bottom, &h.w.terminal_right] {
            panel.close_current();
            poll(|| !panel.is_visible());
            assert_eq!(panel.pane_count(), 0);
            h.w.show_dock(panel);
            assert!(panel.is_visible());
            assert_eq!(panel.terminal_count(), 1);
        }
    });
}
#[test]
fn test_header_fullscreen_restores_visibility_positions_and_survives_show_all() {
    run(|| {
        let h = Harness::new();
        h.w.toggle_terminal_right();
        poll(|| h.w.layout_ready());
        frame(&h.w.window);
        for panel in [&h.w.terminal_bottom, &h.w.terminal_right] {
            panel.new_terminal();
            frame(&h.w.window);
            let positions = [
                h.w.sidebar.position(),
                h.w.dock.position(),
                h.w.dock_bottom.position(),
            ];
            panel.toggle_maximize();
            h.w.window.show_all();
            assert!(h.w.is_terminal_fullscreen());
            assert!(!h.w.explorer.is_visible());
            if panel == &h.w.terminal_bottom {
                assert!(!h.w.editor.is_visible());
            } else {
                assert!(!h.w.dock_bottom.is_visible());
            }
            panel.restore();
            frame(&h.w.window);
            assert_eq!(
                [
                    h.w.sidebar.position(),
                    h.w.dock.position(),
                    h.w.dock_bottom.position()
                ],
                positions
            );
            assert!(h.w.editor.is_visible());
            assert!(h.w.explorer.is_visible());
        }
    });
}
#[test]
fn test_fullscreen_command_target_and_empty_layout() {
    run(|| {
        let h = Harness::new();
        h.w.hide_dock(&h.w.terminal_bottom);
        h.w.toggle_terminal_fullscreen();
        assert!(h.w.terminal_bottom.is_maximized());
        h.w.restore_terminal_fullscreen();
        h.w.toggle_terminal_right();
        h.w.terminal_right.focus_terminal();
        h.w.toggle_terminal_fullscreen();
        assert!(h.w.terminal_right.is_maximized());
        h.w.restore_terminal_fullscreen();
    });
}
#[test]
fn test_layout_commands_restore_fullscreen_first() {
    run(|| {
        let h = Harness::new();
        h.w.toggle_terminal_fullscreen();
        h.w.toggle_explorer();
        assert!(!h.w.is_terminal_fullscreen());
        assert!(!h.w.explorer.is_visible());
        h.w.toggle_terminal_fullscreen();
        h.w.search_in_files();
        assert!(!h.w.is_terminal_fullscreen());
    });
}
#[test]
fn test_last_close_in_fullscreen_restores_and_hides_dock() {
    run(|| {
        let h = Harness::new();
        h.w.toggle_terminal_fullscreen();
        h.w.terminal_bottom.close_current();
        poll(|| !h.w.terminal_bottom.is_visible());
        assert!(!h.w.is_terminal_fullscreen());
        assert!(h.w.editor.is_visible());
    });
}
#[test]
fn test_each_dock_limit_and_split_toast() {
    run(|| {
        let h = Harness::new();
        h.w.toggle_terminal_right();
        for panel in [&h.w.terminal_bottom, &h.w.terminal_right] {
            panel.set_max_panes(2);
            panel.new_terminal();
            panel.new_terminal();
            assert_eq!(panel.pane_count(), 2);
            assert!(panel.toast().widget().is_visible());
            panel.focus_terminal();
            h.w.split_terminal();
            assert_eq!(panel.pane_count(), 2);
        }
    });
}
#[test]
fn test_right_dock_stacks_and_bottom_dock_is_side_by_side() {
    run(|| {
        let h = Harness::new();
        h.w.toggle_terminal_right();
        for panel in [&h.w.terminal_bottom, &h.w.terminal_right] {
            panel.new_terminal();
        }
        frame(&h.w.window);
        for panel in [&h.w.terminal_bottom, &h.w.terminal_right] {
            let p = panel.panes();
            let (ax, ay) = p[0].page.translate_coordinates(panel, 0, 0).unwrap();
            let (bx, by) = p[1].page.translate_coordinates(panel, 0, 0).unwrap();
            if panel.stacked() {
                assert_eq!(ax, bx);
                assert!(ay < by);
            } else {
                assert_eq!(ay, by);
                assert!(ax < bx);
            }
        }
    });
}
#[test]
fn test_collapse_then_fullscreen_restores_positions() {
    run(|| {
        let h = Harness::new();
        h.w.toggle_terminal_right();
        poll(|| h.w.layout_ready());
        frame(&h.w.window);
        h.w.dock_bottom.set_position(0);
        h.w.dock.set_position(0);
        frame(&h.w.window);
        h.w.terminal_right.toggle_maximize();
        h.w.terminal_right.restore();
        frame(&h.w.window);
        assert_eq!(h.w.dock.position(), 0);
        assert_eq!(h.w.dock_bottom.position(), 0);
        h.w.dock.set_position(450);
        h.w.dock_bottom.set_position(300);
        frame(&h.w.window);
        assert!(h.w.editor.is_mapped());
    });
}
#[test]
fn test_explorer_toggle() {
    run(|| {
        let h = Harness::new();
        h.w.toggle_explorer();
        assert!(!h.w.explorer.is_visible());
        h.w.window.show_all();
        assert!(!h.w.explorer.is_visible());
        h.w.toggle_explorer();
        assert!(h.w.explorer.is_visible());
    });
}
#[test]
fn test_folder_change() {
    run(|| {
        let h = Harness::new();
        let other = tempfile::tempdir().unwrap();
        h.w.set_root(other.path());
        poll(|| h.w.root() == other.path());
        assert_eq!(h.w.terminal_bottom.cwd(), other.path());
        assert_eq!(h.w.terminal_right.cwd(), other.path());
        assert_eq!(h.w.window.title().as_deref(), Some("impro"));
    });
}

#[test]
fn test_both_dock_drags_preserve_six_prompts() {
    run(|| {
        let h = Harness::new();
        h.shell(false);
        h.shell(true);
        for panel in [&h.w.terminal_bottom, &h.w.terminal_right] {
            panel.new_terminal();
            panel.new_terminal();
        }
        let panes: Vec<_> =
            h.w.terminal_bottom
                .panes()
                .into_iter()
                .chain(h.w.terminal_right.panes())
                .collect();
        poll(|| panes.iter().all(|p| p.pid().is_some()));
        frame(&h.w.window);
        poll(|| {
            panes
                .iter()
                .all(|p| p.gate.as_ref().is_none_or(|g| !g.has_pending_sources()))
        });
        for pane in &panes {
            stable_prompt(pane);
        }
        let original = (h.w.dock_bottom.position(), h.w.dock.position());
        for (bottom, right) in [(300, 400), (450, 600), (350, 450), (550, 700), (300, 400)] {
            h.w.dock_bottom.set_position(bottom);
            h.w.dock.set_position(right);
            frame(&h.w.window);
            poll(|| {
                panes
                    .iter()
                    .all(|p| p.gate.as_ref().is_none_or(|g| !g.has_pending_sources()))
            });
        }
        h.w.dock_bottom.set_position(original.0);
        h.w.dock.set_position(original.1);
        frame(&h.w.window);
        poll(|| {
            panes
                .iter()
                .all(|p| p.gate.as_ref().is_none_or(|g| !g.has_pending_sources()))
        });
        for pane in panes {
            assert_eq!(
                terminal_history(&pane)
                    .lines()
                    .filter(|line| line.trim() == "history-once")
                    .count(),
                1,
                "{:?}",
                terminal_history(&pane)
            );
            assert!(terminal_text(&pane).contains("impro-check> "));
        }
        assert!(h.w.max_allocation_us() < 4000);
    });
}

#[test]
fn test_show_right_before_realize() {
    run(|| {
        let h = Harness::new();
        let w = impro::MainWindow::with_values(&h.app, h.dir.path(), h.w.values());
        assert!(!w.window.is_realized());
        drain();
        assert!(w.command_palette().is_none(), "no cache work before paint");
        w.toggle_terminal_right();
        w.show();
        poll(|| w.layout_ready());
        assert!(w.terminal_right.allocated_width() >= 380);
        poll(|| {
            w.command_palette()
                .is_some_and(|p| p.is_realized() && !p.is_visible())
        });
        assert!(w.overlay.prompt().is_none());
        unsafe {
            w.window.destroy();
        }
    });
}
#[test]
fn test_show_during_last_exit_animation_respawns() {
    run(|| {
        let h = Harness::new();
        h.w.set_setting("reduce_motion", false.into(), false)
            .unwrap();
        h.w.terminal_bottom.close_current();
        h.w.show_dock(&h.w.terminal_bottom);
        poll(|| h.w.terminal_bottom.closing_panes().is_empty());
        assert!(h.w.terminal_bottom.get_visible());
        assert_eq!(h.w.terminal_bottom.terminal_count(), 1);
    });
}
#[test]
fn test_bottom_divider_collapses_editor_and_restores() {
    run(|| {
        let h = Harness::new();
        h.w.dock_bottom.set_position(0);
        frame(&h.w.window);
        assert!(!h.w.editor.is_mapped());
        h.w.dock_bottom.set_position(300);
        frame(&h.w.window);
        assert!(h.w.editor.is_mapped());
        assert!(h.w.editor.allocated_height() >= 150);
    });
}
#[test]
fn test_right_divider_collapses_left_part_and_restores() {
    run(|| {
        let h = Harness::new();
        h.w.toggle_terminal_right();
        poll(|| h.w.layout_ready());
        frame(&h.w.window);
        h.w.dock.set_position(0);
        frame(&h.w.window);
        assert!(!h.w.dock_bottom.is_mapped());
        assert!(h.w.terminal_right.is_mapped());
        h.w.dock.set_position(450);
        frame(&h.w.window);
        assert!(h.w.dock_bottom.is_mapped());
        assert_eq!(h.w.sidebar.position(), 300);
    });
}
#[test]
fn test_right_dock_gives_way_in_a_narrow_window_and_comes_back() {
    run(|| {
        let h = Harness::new();
        impro::welcome::install(&h.w);
        let resize = |width: i32| {
            h.w.window.resize(width, 760);
            poll(|| h.w.window.size().0 == width);
            frame(&h.w.window);
        };
        resize(1500);
        h.w.toggle_terminal_right();
        poll(|| h.w.layout_ready());
        frame(&h.w.window);
        let width = h.w.terminal_right.allocated_width();
        let least = h.w.dock_bottom.preferred_width().0.max(300);
        let left = || h.w.dock_bottom.allocated_width();
        resize(h.w.sidebar.position() + least + width / 2);
        poll(|| h.w.dock.position() == least && left() == least);
        // A file needs less room than the start page.
        h.open("a.txt", "text\n");
        poll(|| left() < least);
        resize(1500);
        poll(|| h.w.terminal_right.allocated_width() == width);
        // Dragged over the left part, the divider stays there.
        h.w.dock.set_position(least / 2);
        frame(&h.w.window);
        resize(1480);
        assert!(h.w.dock.position() < least);
    });
}
#[test]
fn test_the_smallest_width_follows_what_is_open() {
    run(|| {
        let h = Harness::new();
        h.open("a.txt", "text\n");
        let native = h.w.window.window().unwrap();
        let monitor = h.w.window.display().monitor_at_window(&native).unwrap();
        // The window can always have half the screen.
        let most = (monitor.workarea().width() / 2 - 24).max(640);
        let least = || h.w.window.size_request().0;
        let editor = || h.w.dock_bottom.preferred_width().0;
        let check = |needed: i32| {
            poll(|| least() >= needed.min(most) && least() <= most);
            h.w.window.resize(100, 100);
            poll(|| h.w.window.allocated_width() == least());
            frame(&h.w.window);
            if needed <= most {
                assert!(h.w.dock_bottom.allocated_width() >= editor());
            }
        };
        let alone = h.w.sidebar.position() + editor();
        check(alone.max(640));
        let before = least();
        h.w.window.resize(1500, 760);
        poll(|| h.w.window.size().0 == 1500);
        h.w.toggle_terminal_right();
        poll(|| h.w.layout_ready());
        check(alone + 200);
        h.w.toggle_terminal_right();
        poll(|| least() == before);
    });
}
#[test]
fn test_both_collapsed_then_restored() {
    run(|| {
        let h = Harness::new();
        h.w.toggle_terminal_right();
        poll(|| h.w.layout_ready());
        frame(&h.w.window);
        h.w.dock_bottom.set_position(0);
        h.w.dock.set_position(0);
        frame(&h.w.window);
        assert!(!h.w.editor.is_mapped());
        h.w.dock_bottom.set_position(300);
        h.w.dock.set_position(450);
        frame(&h.w.window);
        assert!(h.w.editor.is_mapped());
        assert!(h.w.terminal_bottom.is_mapped());
    });
}
#[test]
fn test_collapse_scenario_logs_no_gtk_critical() {
    run(|| {
        let h = Harness::new();
        h.w.toggle_terminal_right();
        poll(|| h.w.layout_ready());
        for (bottom, right) in [
            (0, 700),
            (10000, 700),
            (300, 0),
            (300, 10000),
            (0, 0),
            (300, 450),
        ] {
            h.w.dock_bottom.set_position(bottom);
            h.w.dock.set_position(right);
            frame(&h.w.window);
        }
        h.w.terminal_right.toggle_maximize();
        h.w.terminal_right.restore();
        frame(&h.w.window);
        assert!(h.w.editor.is_mapped());
    });
}
#[test]
fn test_settings_theme_selection_persistence_and_reopen() {
    run(|| {
        let h = Harness::new();
        h.w.set_theme("impro-light", true);
        impro_settings_ui::flush();
        let w = impro::MainWindow::new(&h.app, h.dir.path());
        assert!(!w.window.is_realized());
        assert_eq!(w.theme_id(), "impro-light");
        assert_eq!(
            w.editor.chrome(),
            impro_core::themes::get_theme(Some("impro-light")).chrome
        );
        w.open_settings(None);
        assert_eq!(w.settings_dialog().unwrap().theme_id(), "impro-light");
        unsafe {
            w.window.destroy();
        }
    });
}
#[test]
fn test_quit_confirmation() {
    run(|| {
        let h = Harness::new();
        let tab = h.open("folder/quit.py", "original\n");
        tab.buffer.set_text("unsaved\n");
        h.w.editor
            .set_dialog_hook(Some(std::rc::Rc::new(|_, _| impro_editor::Response::Save)));
        std::fs::remove_file(tab.path()).unwrap();
        std::fs::remove_dir(tab.path().parent().unwrap()).unwrap();
        std::fs::write(tab.path().parent().unwrap(), "blocked").unwrap();
        h.w.request_quit();
        poll(|| !h.w.editor.is_busy());
        assert!(h.w.window.get_visible());
        assert!(h.w.editor.has_unsaved());
        assert!(!h.w.overlay.notices().is_empty());
    });
}
