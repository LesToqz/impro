mod common;
use common::*;
use gtk::prelude::*;
use impro_chrome::*;
use std::{cell::Cell, rc::Rc};
struct Header {
    window: gtk::Window,
    bar: TitleBar,
    menu: gtk::MenuBar,
}
impl Header {
    fn new() -> Self {
        theme("impro-dark");
        impro_ui::motion::set_reduce_motion(true);
        let window = gtk::Window::new(gtk::WindowType::Toplevel);
        window.set_default_size(900, 600);
        let menu = gtk::MenuBar::new();
        for name in ["File", "View", "Notes"] {
            let item = gtk::MenuItem::with_label(name);
            let sub = gtk::Menu::new();
            sub.add(&gtk::MenuItem::with_label("Action"));
            item.set_submenu(Some(&sub));
            menu.append(&item);
        }
        let bar = TitleBar::new(&menu);
        window.set_titlebar(Some(&bar));
        window.add(&gtk::TextView::new());
        window.show_all();
        pump(40);
        Self { window, bar, menu }
    }
}
impl Drop for Header {
    fn drop(&mut self) {
        unsafe {
            self.window.destroy();
        }
        pump(5);
    }
}
fn controls(bar: &TitleBar) -> Vec<gtk::Button> {
    fn visit(w: &gtk::Widget, out: &mut Vec<gtk::Button>) {
        if let Some(b) = w.downcast_ref::<gtk::Button>() {
            if b.style_context().has_class("titlebutton") {
                out.push(b.clone());
            }
        }
        if let Some(c) = w.downcast_ref::<gtk::Container>() {
            c.forall(|w| visit(w, out));
        }
    }
    let mut out = vec![];
    bar.forall(|w| visit(w, &mut out));
    out
}
fn glyph(button: &gtk::Button) -> Option<String> {
    let area = button.child()?.downcast::<gtk::DrawingArea>().ok()?;
    impro_ui::glyphs::name_of(&area)
}
#[test]
fn test_builder_parses_all_themes() {
    run(|| {
        for t in impro_core::themes::themes() {
            let css = css(&t.ui);
            gtk::CssProvider::new()
                .load_from_data(css.as_bytes())
                .unwrap();
            assert!(css.contains("min-height: 31px"));
            assert!(css.contains("min-width: 32px"));
        }
    });
}
#[test]
fn test_bar_holds_only_the_menus_and_the_window_buttons() {
    run(|| {
        let h = Header::new();
        // The update icon waits for an application that knows about updates.
        let update = h.bar.update_button();
        assert!(!update.is_visible());
        // The centre is an empty box, so GTK shows no title there.
        let centre = h.bar.custom_title().unwrap();
        let centre = centre.downcast::<gtk::Box>().unwrap();
        assert!(centre.children().is_empty());
        let children: Vec<gtk::Widget> = h
            .bar
            .children()
            .into_iter()
            .filter(|c| c != centre.upcast_ref::<gtk::Widget>())
            .filter(|c| Some(c) != update.parent().as_ref())
            .collect();
        assert_eq!(children.len(), 2);
        assert!(children.contains(h.menu.upcast_ref()));
        assert!(children.contains(h.bar.window_controls().upcast_ref()));
        // The toggles, the cog and the title are kept for their API but not shown.
        for widget in [
            h.bar.settings_button().upcast::<gtk::Widget>(),
            h.bar.dock_button().upcast(),
            h.bar.bottom_dock_button().upcast(),
            h.bar.explorer_button().upcast(),
            h.bar.title_label().upcast(),
        ] {
            assert!(widget.parent().is_none());
        }
        assert!(!h.bar.shows_close_button());
        let x = |w: &gtk::Widget| w.translate_coordinates(&h.bar, 0, 0).unwrap().0;
        let buttons = h.bar.window_buttons();
        assert!(x(h.menu.upcast_ref()) + h.menu.allocated_width() <= x(buttons[0].upcast_ref()));
        assert!(x(buttons[0].upcast_ref()) < x(buttons[1].upcast_ref()));
        assert!(x(buttons[1].upcast_ref()) < x(buttons[2].upcast_ref()));
        // The close button ends at the bar's right edge.
        assert_eq!(
            x(buttons[2].upcast_ref()) + buttons[2].allocated_width(),
            h.bar.allocated_width()
        );
    });
}
#[test]
fn test_settings_button_accessibility_and_signal() {
    run(|| {
        let h = Header::new();
        let b = h.bar.settings_button();
        assert_eq!(b.accessible().unwrap().name().as_deref(), Some("Settings"));
        assert_eq!(b.tooltip_text().as_deref(), Some("Settings (Ctrl+,)"));
        let count = Rc::new(Cell::new(0));
        let c = count.clone();
        h.bar
            .connect_request("settings-requested", move |_| c.set(c.get() + 1));
        b.clicked();
        assert_eq!(count.get(), 1);
    });
}
#[test]
fn test_hidden_toggles_still_emit_requests_and_sync_silently() {
    run(|| {
        let h = Header::new();
        let count = Rc::new(Cell::new(0));
        for signal in [
            "dock-toggle-requested",
            "bottom-dock-toggle-requested",
            "explorer-toggle-requested",
        ] {
            let c = count.clone();
            h.bar.connect_request(signal, move |_| c.set(c.get() + 1));
        }
        h.bar.set_dock_active(true);
        h.bar.set_bottom_dock_active(true);
        h.bar.set_explorer_active(true);
        assert_eq!(count.get(), 0);
        assert!(h.bar.dock_button().is_active());
        h.bar.dock_button().clicked();
        h.bar.bottom_dock_button().clicked();
        h.bar.explorer_button().clicked();
        assert_eq!(count.get(), 3);
    });
}
#[test]
fn test_menus_share_header_and_leave_content() {
    run(|| {
        let h = Header::new();
        assert_eq!(h.menu.parent(), Some(h.bar.clone().upcast()));
        assert_eq!(h.bar.menu_bar(), h.menu);
        assert_eq!(h.menu.children().len(), 3);
        assert!(h.window.child().unwrap().allocated_height() > 500);
    });
}
#[test]
fn test_title_is_just_the_application_name() {
    run(|| {
        let h = Header::new();
        assert_eq!(h.bar.title_label().text(), "impro");
    });
}
#[test]
fn test_header_is_31_plus_divider_on_the_editor_background() {
    run(|| {
        let h = Header::new();
        assert_eq!(h.bar.allocated_height(), HEADER_HEIGHT);
        assert_eq!(HEADER_HEIGHT, 32);
        assert_eq!(
            h.bar.style_context().border(gtk::StateFlags::NORMAL).bottom,
            1
        );
        let expected = gdk::RGBA::parse(&impro_core::themes::get_theme(None).ui["bg"]).unwrap();
        assert_eq!(
            h.bar
                .style_context()
                .style_property_for_state("background-color", gtk::StateFlags::NORMAL)
                .get::<gdk::RGBA>()
                .unwrap(),
            expected
        );
    });
}
#[test]
fn test_window_buttons_are_flat_32px_with_vector_glyphs() {
    run(|| {
        let h = Header::new();
        let buttons = controls(&h.bar);
        assert_eq!(buttons.len(), 3);
        for (b, (class, name)) in buttons.iter().zip([
            ("minimize", "window-minimize"),
            ("maximize", "window-maximize"),
            ("close", "window-close"),
        ]) {
            assert!(b.style_context().has_class(class));
            assert_eq!(b.allocated_width(), WINDOW_BUTTON_WIDTH);
            assert_eq!(b.allocated_height(), HEADER_HEIGHT - 1);
            assert_eq!(glyph(b).as_deref(), Some(name));
            assert!(!b.can_focus());
        }
    });
}
#[test]
fn test_maximize_button_shows_restore_while_the_window_is_maximized() {
    run(|| {
        let h = Header::new();
        let maximize = h.bar.window_buttons()[1].clone();
        assert_eq!(glyph(&maximize).as_deref(), Some("window-maximize"));
        maximize.clicked();
        pump(200);
        // Without a window manager (a bare test display) nothing is maximized.
        if h.window.is_maximized() {
            assert_eq!(glyph(&maximize).as_deref(), Some("window-restore"));
            assert_eq!(maximize.tooltip_text().as_deref(), Some("Restore"));
            maximize.clicked();
            pump(200);
            if !h.window.is_maximized() {
                assert_eq!(glyph(&maximize).as_deref(), Some("window-maximize"));
            }
        }
    });
}
#[test]
fn test_window_controls_fit_at_minimum_window_width() {
    run(|| {
        let h = Header::new();
        h.window.resize(500, 400);
        pump(40);
        for b in controls(&h.bar) {
            let x = b.translate_coordinates(&h.bar, 0, 0).unwrap().0;
            assert!(x >= 0 && x + b.allocated_width() <= h.bar.allocated_width());
        }
    });
}
#[test]
fn test_close_hover_is_red_with_white_glyph() {
    run(|| {
        let h = Header::new();
        let close = controls(&h.bar)
            .into_iter()
            .find(|b| b.style_context().has_class("close"))
            .unwrap();
        close.set_state_flags(gtk::StateFlags::PRELIGHT, false);
        pump(20);
        let context = close.style_context();
        let ui = &impro_core::themes::get_theme(None).ui;
        assert_eq!(
            context
                .style_property_for_state("background-color", gtk::StateFlags::PRELIGHT)
                .get::<gdk::RGBA>()
                .unwrap(),
            gdk::RGBA::parse(&ui["close_hover"]).unwrap()
        );
        assert_eq!(
            context.color(gtk::StateFlags::PRELIGHT),
            gdk::RGBA::parse(&ui["close_fg"]).unwrap()
        );
    });
}
#[test]
fn test_menubar_items_are_flat_13px_clickable_icons() {
    run(|| {
        let h = Header::new();
        for item in h.menu.children() {
            assert_eq!(item.style_context().border(gtk::StateFlags::NORMAL).top, 0);
            let label = item
                .downcast::<gtk::MenuItem>()
                .unwrap()
                .child()
                .unwrap()
                .downcast::<gtk::Label>()
                .unwrap();
            assert_eq!(
                label.style_context().font(gtk::StateFlags::NORMAL).size(),
                (9.75 * pango::SCALE as f64) as i32
            );
        }
    });
}
#[test]
fn test_update_icon_stands_beside_minimize_and_lights_up_for_a_newer_version() {
    run(|| {
        let h = Header::new();
        let update = h.bar.update_button();
        let colour = |state| update.style_context().color(state);
        h.bar.show_update(None);
        pump(20);
        assert!(update.is_visible() && update.child().unwrap().is_mapped());
        assert_eq!(glyph(&update).as_deref(), Some("refresh"));
        assert_eq!(update.tooltip_text().as_deref(), Some("Check for updates"));
        // As large as the window buttons, and next to the first of them.
        assert_eq!(update.allocated_width(), WINDOW_BUTTON_WIDTH);
        assert_eq!(update.allocated_height(), HEADER_HEIGHT - 1);
        assert!(!update.can_focus());
        let minimize = h.bar.window_buttons()[0].clone();
        let x = |w: &gtk::Button| w.translate_coordinates(&h.bar, 0, 0).unwrap().0;
        assert_eq!(x(&update) + update.allocated_width(), x(&minimize));
        let normal = gtk::StateFlags::NORMAL;
        assert_eq!(colour(normal), minimize.style_context().color(normal));
        h.bar.show_update(Some("1.0.1"));
        pump(20);
        assert_eq!(glyph(&update).as_deref(), Some("download"));
        assert_eq!(
            update.tooltip_text().as_deref(),
            Some("impro 1.0.1 is available")
        );
        assert_eq!(
            update.accessible().unwrap().name().as_deref(),
            Some("Update")
        );
        let accent = impro_ui::current_theme().unwrap().ui["accent_text"].clone();
        for state in [normal, gtk::StateFlags::PRELIGHT, gtk::StateFlags::BACKDROP] {
            assert_eq!(colour(state), gdk::RGBA::parse(&accent).unwrap());
        }
        assert_eq!(
            colour(update.state_flags()),
            gdk::RGBA::parse(&accent).unwrap()
        );
        // Once that version runs, or was taken back, the icon is as quiet as before. The state it is
        // in matters here: for any other one GTK works the style out anew.
        h.bar.show_update(None);
        pump(20);
        assert_eq!(glyph(&update).as_deref(), Some("refresh"));
        assert_eq!(
            colour(update.state_flags()),
            minimize.style_context().color(minimize.state_flags())
        );
        assert_eq!(
            update.accessible().unwrap().name().as_deref(),
            Some("Check for updates")
        );
    });
}
#[test]
fn test_open_update_icon_runs_into_its_popup() {
    run(|| {
        let h = Header::new();
        h.bar.show_update(None);
        pump(20);
        let update = h.bar.update_button();
        let (left, _) = update.translate_coordinates(&h.bar, 0, 0).unwrap();
        // The bar as it is painted: the colours of its rule below the icon and beside it, and those
        // of the icon's left edge and of its background.
        let painted = || {
            let (width, height) = (h.bar.allocated_width(), h.bar.allocated_height());
            let image =
                gtk::cairo::ImageSurface::create(gtk::cairo::Format::Rgb24, width, height).unwrap();
            h.bar.draw(&gtk::cairo::Context::new(&image).unwrap());
            let stride = image.stride();
            let data = image.take_data().unwrap();
            let at = |x: i32, y: i32| {
                let start = (y * stride + x * 4) as usize;
                format!(
                    "#{:02x}{:02x}{:02x}",
                    data[start + 2],
                    data[start + 1],
                    data[start]
                )
            };
            let middle = left + update.allocated_width() / 2;
            let rule = height - 1;
            [
                at(middle, rule),
                at(left, rule),
                at(left - 9, rule),
                at(left, 5),
                at(left + 4, 5),
            ]
        };
        let ui = impro_core::themes::get_theme(None).ui.clone();
        let (line, popup, bar) = (&ui["border"], &ui["sidebar_bg"], &ui["bg"]);
        for _ in 0..2 {
            assert_eq!(painted(), [line, line, line, bar, bar].map(String::as_str));
            h.bar.set_update_open(true);
            pump(20);
            assert_eq!(
                painted(),
                [popup, line, line, line, popup].map(String::as_str)
            );
            h.bar.set_update_open(false);
            pump(20);
        }
        assert_eq!(painted(), [line, line, line, bar, bar].map(String::as_str));
    });
}
#[test]
fn test_titled_bar_has_the_name_in_place_of_the_menus() {
    run(|| {
        theme("impro-dark");
        let (bar, buttons) = titled_bar("Settings", false);
        let window = gtk::Window::new(gtk::WindowType::Toplevel);
        window.set_titlebar(Some(&bar));
        window.set_default_size(600, 400);
        window.show_all();
        pump(40);
        assert!(bar.style_context().has_class("impro-titlebar"));
        assert_eq!(bar.allocated_height(), HEADER_HEIGHT);
        assert_eq!(buttons.parent(), Some(bar.clone().upcast()));
        assert_eq!(buttons.children().len(), 3);
        let label = bar.children().into_iter().find_map(|child| {
            let label = child.downcast::<gtk::Label>().ok()?;
            label
                .style_context()
                .has_class("impro-title")
                .then_some(label)
        });
        assert_eq!(label.unwrap().text(), "Settings");
        // The taskbar and screen readers get the name too.
        assert_eq!(window.title().as_deref(), Some("Settings"));
        unsafe { window.destroy() };
    });
}
#[test]
fn test_framed_dialog_is_a_flat_box_under_a_bar() {
    run(|| {
        theme("impro-dark");
        let dialog = gtk::MessageDialog::new(
            None::<&gtk::Window>,
            gtk::DialogFlags::empty(),
            gtk::MessageType::Question,
            gtk::ButtonsType::None,
            "Delete \"a.txt\"?",
        );
        dialog.add_button("Cancel", gtk::ResponseType::Cancel);
        dialog.add_button("Delete", gtk::ResponseType::Accept);
        frame_dialog(&dialog, "Delete");
        dialog.show_all();
        pump(40);
        assert_eq!(dialog.title().as_deref(), Some("Delete"));
        let bar = dialog.titlebar().unwrap();
        assert_eq!(bar.allocated_height(), HEADER_HEIGHT);
        // The buttons are full-width cells: no gap before, between or after them, or below.
        let button = |response| {
            let button = dialog.widget_for_response(response).unwrap();
            let (x, y) = button.translate_coordinates(&bar, 0, 0).unwrap();
            let area = button.allocation();
            (x, x + area.width(), y, y + area.height())
        };
        let (cancel, delete) = (
            button(gtk::ResponseType::Cancel),
            button(gtk::ResponseType::Accept),
        );
        assert_eq!(cancel.0, 0);
        assert_eq!(cancel.1, delete.0);
        assert_eq!(delete.1, bar.allocated_width());
        assert_eq!((cancel.2, cancel.3), (delete.2, delete.3));
        let content = dialog.child().unwrap();
        let top = content.translate_coordinates(&bar, 0, 0).unwrap().1;
        assert_eq!(cancel.3, top + content.allocated_height());
        // The message stands in the middle of the space between the bar and the buttons.
        let text = dialog.message_area();
        let above = text.translate_coordinates(&bar, 0, 0).unwrap().1 - bar.allocated_height();
        let below = cancel.2 - (above + bar.allocated_height() + text.allocated_height());
        assert!((above - below).abs() <= 1, "{above} above, {below} below");
        let box_colour = |widget: &gtk::Widget| {
            widget
                .style_context()
                .style_property_for_state("background-color", gtk::StateFlags::NORMAL)
                .get::<gdk::RGBA>()
                .unwrap()
        };
        let ui = &impro_core::themes::get_theme(None).ui;
        assert_eq!(
            box_colour(dialog.upcast_ref()),
            gdk::RGBA::parse(&ui["sidebar_bg"]).unwrap()
        );
        // The bar's button closes the dialog the way Escape does.
        let answer = Rc::new(Cell::new(None));
        let given = answer.clone();
        dialog.connect_response(move |_, response| given.set(Some(response)));
        let close = bar.downcast::<gtk::HeaderBar>().unwrap();
        let close = close
            .children()
            .into_iter()
            .find_map(|c| c.downcast::<gtk::Button>().ok());
        close.unwrap().clicked();
        poll(|| answer.get().is_some());
        assert_eq!(answer.get(), Some(gtk::ResponseType::DeleteEvent));
        unsafe { dialog.destroy() };
    });
}
#[test]
fn test_bar_menu_fills_its_popup_without_a_check_column() {
    run(|| {
        theme("impro-dark");
        let menu_bar = gtk::MenuBar::new();
        let menus = ["File", "View"].map(|label| bar_menu(&menu_bar, label));
        let labels: Vec<_> = menu_bar
            .children()
            .into_iter()
            .map(|item| {
                let item = item.downcast::<gtk::MenuItem>().unwrap();
                (item.label().unwrap().to_string(), item.submenu().unwrap())
            })
            .collect();
        assert_eq!(
            labels,
            [
                ("File".to_owned(), menus[0].clone().upcast()),
                ("View".to_owned(), menus[1].clone().upcast()),
            ]
        );
        assert!(menus.iter().all(|menu| !menu.must_reserve_toggle_size()));
    });
}
