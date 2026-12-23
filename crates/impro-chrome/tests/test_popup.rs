//! The popup of a bar button: below the bar, its right edge under the button's, open until something
//! else is pressed.
mod common;
use common::*;
use gtk::prelude::*;
use impro_chrome::*;
use std::{cell::Cell, rc::Rc};

struct Bar {
    window: gtk::Window,
    host: OverlayHost,
    text: gtk::TextView,
    bar: TitleBar,
    popup: gtk::EventBox,
    inside: gtk::Button,
    hidden: Rc<Cell<u32>>,
}
impl Bar {
    fn new() -> Self {
        theme("impro-dark");
        impro_ui::motion::set_reduce_motion(true);
        let window = gtk::Window::new(gtk::WindowType::Toplevel);
        window.set_default_size(900, 600);
        let text = gtk::TextView::new();
        let host = OverlayHost::new(Some(text.upcast_ref()));
        let bar = TitleBar::new_docked(&gtk::MenuBar::new());
        bar.show_update(None);
        let frame = gtk::Box::new(gtk::Orientation::Vertical, 0);
        frame.pack_start(&bar, false, false, 0);
        frame.pack_start(host.widget(), true, true, 0);
        window.add(&frame);
        window.show_all();
        window.present();
        text.grab_focus();
        let popup = gtk::EventBox::new();
        popup.set_size_request(360, 120);
        let inside = gtk::Button::with_label("Inside");
        inside.set_halign(gtk::Align::Center);
        inside.set_valign(gtk::Align::Center);
        popup.add(&inside);
        inside.show();
        let hidden = Rc::new(Cell::new(0));
        let count = hidden.clone();
        host.connect_popup_hidden(move || count.set(count.get() + 1));
        pump(40);
        Self {
            window,
            host,
            text,
            bar,
            popup,
            inside,
            hidden,
        }
    }
    fn open(&self) {
        self.host.show_popup(&self.popup, &self.bar.update_button());
        pump(30);
    }
    fn is_open(&self) -> bool {
        self.host.popup().is_some()
    }
    /// Left, top, right and bottom of a widget in the window.
    fn area(&self, widget: &impl IsA<gtk::Widget>) -> [i32; 4] {
        let widget = widget.as_ref();
        let (x, y) = widget
            .translate_coordinates(&self.window, 0, 0)
            .expect("in the window");
        [
            x,
            y,
            x + widget.allocated_width(),
            y + widget.allocated_height(),
        ]
    }
    /// A click as it comes from the pointer: through GTK's own dispatch, to what is at that point.
    fn press(&self, widget: &impl IsA<gtk::Widget>) {
        use glib::translate::*;
        let [left, top, right, bottom] = self.area(widget);
        let window = widget.as_ref().window().unwrap();
        let (_, window_x, window_y) = self.window.window().unwrap().origin();
        let (_, own_x, own_y) = window.origin();
        let root_x = window_x + (left + right) / 2;
        let root_y = window_y + (top + bottom) / 2;
        let seat = self.window.display().default_seat().unwrap();
        for kind in [gdk::EventType::ButtonPress, gdk::EventType::ButtonRelease] {
            if window.is_destroyed() {
                break;
            }
            let mut event = gdk::Event::new(kind);
            unsafe {
                let raw: *mut gdk::ffi::GdkEvent = event.to_glib_none_mut().0;
                (*raw).button.window = window.to_glib_full();
                (*raw).button.button = 1;
                (*raw).button.x = f64::from(root_x - own_x);
                (*raw).button.y = f64::from(root_y - own_y);
                (*raw).button.x_root = f64::from(root_x);
                (*raw).button.y_root = f64::from(root_y);
            }
            event.set_device(seat.pointer().as_ref());
            gtk::main_do_event(&mut event);
            pump(10);
        }
    }
}
impl Drop for Bar {
    fn drop(&mut self) {
        self.host.hide_popup();
        unsafe {
            self.window.destroy();
        }
        pump(10);
        impro_ui::motion::set_reduce_motion(false);
    }
}

#[test]
fn test_popup_hangs_from_the_bar_with_its_right_edge_under_the_button() {
    run(|| {
        let b = Bar::new();
        b.open();
        let [left, top, right, bottom] = b.area(&b.popup);
        let [_, _, button, _] = b.area(&b.bar.update_button());
        assert_eq!((right, right - left), (button, 360));
        assert_eq!((top, bottom), (HEADER_HEIGHT, HEADER_HEIGHT + 120));
        // It follows the button, and never leaves the window.
        b.window.resize(1000, 600);
        pump(60);
        let [_, _, button, _] = b.area(&b.bar.update_button());
        assert_eq!(b.area(&b.popup)[2], button);
        b.window.resize(380, 600);
        pump(60);
        assert!(b.area(&b.popup)[0] >= 0);
        assert!(b.is_open());
    });
}

#[test]
fn test_a_press_elsewhere_closes_the_popup_and_still_does_its_work() {
    run(|| {
        let b = Bar::new();
        let pressed = Rc::new(Cell::new(0));
        let count = pressed.clone();
        b.text.connect_button_press_event(move |_, _| {
            count.set(count.get() + 1);
            glib::Propagation::Proceed
        });
        b.open();
        b.press(&b.inside);
        b.press(&b.popup);
        assert!(b.is_open(), "someone works in it");
        // The button closes it itself: closing it here too would let the click open it again.
        b.press(&b.bar.update_button());
        assert!(b.is_open());
        assert_eq!((pressed.get(), b.hidden.get()), (0, 0));
        b.press(&b.text);
        assert!(!b.is_open());
        assert_eq!((pressed.get(), b.hidden.get()), (1, 1));
        assert!(b.popup.parent().is_none());
        // Closed, it no longer listens; and it opens again.
        b.press(&b.text);
        assert_eq!((pressed.get(), b.hidden.get()), (2, 1));
        b.open();
        assert!(b.popup.is_mapped());
        // The bar counts as elsewhere, too.
        b.press(&b.bar);
        assert!(!b.is_open());
    });
}

#[test]
fn test_the_keyboard_stays_where_it_is_or_goes_back_there() {
    run(|| {
        let b = Bar::new();
        assert!(b.text.is_focus());
        b.open();
        assert!(b.text.is_focus());
        assert!(b.host.hide_popup());
        assert!(!b.host.hide_popup(), "it was closed already");
        assert!(b.text.is_focus());
        b.open();
        b.inside.grab_focus();
        assert!(b.inside.is_focus());
        b.host.hide_popup();
        assert!(b.text.is_focus());
        assert_eq!(b.hidden.get(), 2);
    });
}

#[test]
fn test_popup_and_prompt_take_turns() {
    run(|| {
        let b = Bar::new();
        let p = prompt(3);
        b.open();
        b.host.show_prompt(&p);
        pump(20);
        assert!(!b.is_open() && p.is_open());
        b.open();
        assert!(b.is_open() && !p.is_open());
        assert!(b.host.prompt().is_none());
    });
}

#[test]
fn test_a_closing_window_takes_its_popup_along() {
    run(|| {
        let b = Bar::new();
        b.open();
        unsafe { b.window.destroy() };
        pump(20);
        assert!(!b.is_open());
        assert_eq!(b.hidden.get(), 1);
    });
}

/// The Git pages are native windows on Windows: they cover what GTK draws in the main window and
/// take its clicks. What counts is the system's order of the windows, not GDK's.
#[cfg(windows)]
#[test]
fn test_popup_is_a_native_window_above_the_others() {
    use glib::translate::ToGlibPtr;
    use std::ffi::c_void;
    #[link(name = "gdk-3")]
    extern "C" {
        fn gdk_win32_window_get_handle(window: *mut gdk::ffi::GdkWindow) -> *mut c_void;
    }
    #[link(name = "user32")]
    extern "system" {
        fn GetTopWindow(window: *mut c_void) -> *mut c_void;
    }
    let native =
        |window: &gdk::Window| unsafe { gdk_win32_window_get_handle(window.to_glib_none().0) };
    run(move || {
        let b = Bar::new();
        let page = gtk::DrawingArea::new();
        page.set_has_window(true);
        b.host.remove(&b.text);
        b.host.add(&page);
        page.show();
        pump(20);
        assert!(page.window().unwrap().ensure_native());
        let toplevel = native(&b.window.window().unwrap());
        assert_eq!(
            unsafe { GetTopWindow(toplevel) },
            native(&page.window().unwrap())
        );
        for _ in 0..2 {
            b.open();
            let popup = b.popup.parent_window().unwrap();
            assert!(popup.has_native());
            assert_eq!(unsafe { GetTopWindow(toplevel) }, native(&popup));
            assert!(popup.accepts_focus());
            b.host.hide_popup();
            pump(20);
        }
    });
}
