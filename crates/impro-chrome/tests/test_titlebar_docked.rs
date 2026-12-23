//! The docked variant: the same bar packed above the window content. On Windows it stands for
//! the native caption (which the application removes) and carries the window buttons; where
//! the window manager keeps its caption it shows the menus alone.
mod common;
use common::*;
use gtk::prelude::*;
use impro_chrome::*;
use std::{cell::Cell, rc::Rc};

struct Docked {
    window: gtk::Window,
    bar: TitleBar,
    menu: gtk::MenuBar,
    content: gtk::TextView,
}
impl Docked {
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
        let bar = TitleBar::new_docked(&menu);
        let content = gtk::TextView::new();
        let frame = gtk::Box::new(gtk::Orientation::Vertical, 0);
        frame.pack_start(&bar, false, false, 0);
        frame.pack_start(&content, true, true, 0);
        window.add(&frame);
        window.show_all();
        pump(40);
        Self {
            window,
            bar,
            menu,
            content,
        }
    }
    fn x(&self, widget: &impl IsA<gtk::Widget>) -> i32 {
        widget
            .as_ref()
            .translate_coordinates(&self.bar, 0, 0)
            .unwrap()
            .0
    }
}
impl Drop for Docked {
    fn drop(&mut self) {
        unsafe {
            self.window.destroy();
        }
        pump(5);
    }
}
fn window_buttons(bar: &TitleBar) -> usize {
    fn count(widget: &gtk::Widget) -> usize {
        let own = widget
            .downcast_ref::<gtk::Button>()
            .is_some_and(|b| b.style_context().has_class("titlebutton"));
        own as usize
            + widget
                .downcast_ref::<gtk::Container>()
                .map_or(0, |c| c.children().iter().map(count).sum())
    }
    count(bar.upcast_ref())
}

#[test]
fn test_docked_bar_carries_window_buttons_only_on_windows() {
    run(|| {
        let d = Docked::new();
        assert!(d.bar.is_docked());
        assert!(!d.bar.shows_close_button());
        assert_eq!(window_buttons(&d.bar), if cfg!(windows) { 3 } else { 0 });
        assert!(d
            .bar
            .custom_title()
            .is_some_and(|c| c.allocated_width() <= 1));
        assert!(d.bar.title_label().parent().is_none());
        assert!(d.window.titlebar().is_none());
        assert!(d.bar.style_context().has_class("impro-titlebar"));
        assert!(d.bar.style_context().has_class("impro-titlebar-docked"));
    });
}

#[test]
fn test_default_bar_is_not_docked_and_draws_its_own_window_buttons() {
    run(|| {
        theme("impro-dark");
        let bar = TitleBar::new(&gtk::MenuBar::new());
        assert!(!bar.is_docked());
        // GTK's decoration buttons stay off; impro's own three are packed instead.
        assert!(!bar.shows_close_button());
        assert_eq!(window_buttons(&bar), 3);
        assert_eq!(bar.title_label().text(), "impro");
        assert_ne!(bar.custom_title(), Some(bar.title_label().upcast()));
        assert!(!bar.style_context().has_class("impro-titlebar-docked"));
    });
}

#[test]
fn test_docked_bar_keeps_the_header_styling_and_height() {
    run(|| {
        let d = Docked::new();
        assert_eq!(d.bar.allocated_height(), HEADER_HEIGHT);
        assert_eq!(d.bar.allocated_width(), d.window.allocated_width());
        assert_eq!(
            d.bar.style_context().border(gtk::StateFlags::NORMAL).bottom,
            1
        );
        let expected = gdk::RGBA::parse(&impro_core::themes::get_theme(None).ui["bg"]).unwrap();
        assert_eq!(
            d.bar
                .style_context()
                .style_property_for_state("background-color", gtk::StateFlags::NORMAL)
                .get::<gdk::RGBA>()
                .unwrap(),
            expected
        );
        // The content starts directly under the bar.
        let (_, y) = d.content.translate_coordinates(&d.bar, 0, 0).unwrap();
        assert_eq!(y, HEADER_HEIGHT);
    });
}

#[test]
fn test_docked_menus_lead_and_the_window_buttons_close_the_bar() {
    run(|| {
        let d = Docked::new();
        assert_eq!(d.menu.parent(), Some(d.bar.clone().upcast()));
        assert_eq!(d.menu.children().len(), 3);
        assert!(d.x(&d.menu) < d.bar.allocated_width() / 4);
        if cfg!(windows) {
            let close = d.bar.window_buttons()[2].clone();
            assert_eq!(
                d.x(&close) + close.allocated_width(),
                d.bar.allocated_width()
            );
            assert!(d.x(&d.menu) + d.menu.allocated_width() <= d.x(&d.bar.window_controls()));
        } else {
            assert!(d.bar.window_controls().parent().is_none());
        }
    });
}

#[test]
fn test_docked_controls_fit_at_minimum_window_width() {
    run(|| {
        let d = Docked::new();
        d.window.resize(500, 400);
        pump(40);
        let width = d.bar.allocated_width();
        assert!(width <= 500);
        assert!(d.x(&d.menu) >= 0 && d.x(&d.menu) + d.menu.allocated_width() <= width);
        if cfg!(windows) {
            for b in d.bar.window_buttons() {
                assert!(d.x(&b) >= 0 && d.x(&b) + b.allocated_width() <= width);
            }
        }
    });
}

#[test]
fn test_docked_update_icon_leaves_room_for_the_window_buttons() {
    run(|| {
        let d = Docked::new();
        d.bar.show_update(None);
        d.window.resize(500, 400);
        pump(40);
        let update = d.bar.update_button();
        let right = d.x(&update) + update.allocated_width();
        if cfg!(windows) {
            assert_eq!(right, d.x(&d.bar.window_controls()));
        } else {
            assert_eq!(right, d.bar.allocated_width());
        }
        assert!(d.x(&d.menu) + d.menu.allocated_width() <= d.x(&update));
        assert_eq!(d.bar.allocated_height(), HEADER_HEIGHT);
    });
}

#[test]
fn test_docked_toggles_and_cog_emit_requests_and_sync_silently() {
    run(|| {
        let d = Docked::new();
        let count = Rc::new(Cell::new(0));
        for signal in [
            "settings-requested",
            "dock-toggle-requested",
            "bottom-dock-toggle-requested",
            "explorer-toggle-requested",
        ] {
            let c = count.clone();
            d.bar.connect_request(signal, move |_| c.set(c.get() + 1));
        }
        d.bar.set_dock_active(true);
        d.bar.set_bottom_dock_active(true);
        d.bar.set_explorer_active(true);
        assert_eq!(count.get(), 0);
        d.bar.settings_button().clicked();
        d.bar.dock_button().clicked();
        d.bar.bottom_dock_button().clicked();
        d.bar.explorer_button().clicked();
        assert_eq!(count.get(), 4);
    });
}

#[test]
fn test_docked_menu_bar_opens_its_menu_and_follows_the_theme() {
    run(|| {
        let d = Docked::new();
        let file = d.menu.children()[0].clone();
        assert!(file.is_sensitive() && file.is_visible());
        let menu_item = file.downcast::<gtk::MenuItem>().unwrap();
        assert!(menu_item.submenu().is_some());
        theme("impro-light");
        pump(20);
        let expected =
            gdk::RGBA::parse(&impro_core::themes::get_theme(Some("impro-light")).ui["bg"]).unwrap();
        assert_eq!(
            d.bar
                .style_context()
                .style_property_for_state("background-color", gtk::StateFlags::NORMAL)
                .get::<gdk::RGBA>()
                .unwrap(),
            expected
        );
    });
}
