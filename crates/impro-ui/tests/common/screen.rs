#![allow(dead_code)]
//! The wheel over a widget, and what the screen shows then.
use gtk::prelude::*;

/// The wheel as GDK delivers it: 1 is one notch towards the end of the text.
pub fn turn(widget: &gtk::Widget, notches: f64, state: gdk::ModifierType) {
    use glib::translate::*;
    let window = match widget.downcast_ref::<gtk::TextView>() {
        Some(view) => TextViewExt::window(view, gtk::TextWindowType::Text),
        None => widget.window(),
    };
    let mut event = gdk::Event::new(gdk::EventType::Scroll);
    unsafe {
        let raw: *mut gdk::ffi::GdkEvent = event.to_glib_none_mut().0;
        (*raw).scroll.window = window.to_glib_full();
        (*raw).scroll.direction = gdk::ffi::GDK_SCROLL_SMOOTH;
        (*raw).scroll.delta_y = notches;
        (*raw).scroll.state = state.into_glib();
    }
    let pointer = widget.display().default_seat().and_then(|s| s.pointer());
    event.set_device(pointer.as_ref());
    // Not `main_do_event`: that asks which widget the pointer is over, or has a grab.
    gtk::propagate_event(widget, &mut event);
}

#[cfg(windows)]
use std::ptr::{null, null_mut};
#[cfg(windows)]
use windows_sys::Win32::{
    Foundation::{HWND, RECT},
    Graphics::Gdi::*,
    UI::WindowsAndMessaging::GetClientRect,
};
#[cfg(windows)]
#[link(name = "user32")]
extern "system" {
    fn PrintWindow(window: HWND, context: HDC, flags: u32) -> i32;
}
#[cfg(windows)]
extern "C" {
    fn gdk_win32_window_get_handle(window: *mut gdk::ffi::GdkWindow) -> HWND;
}
/// The pixels of a window.
#[cfg(windows)]
#[derive(PartialEq)]
pub struct Shot {
    width: usize,
    pixels: Vec<u32>,
}
#[cfg(windows)]
impl Shot {
    /// With `all`, as the compositor shows it. Else only what was painted in the window.
    pub fn take(window: &gtk::Window, all: bool) -> Self {
        use glib::translate::ToGlibPtr;
        let own = window.window().unwrap();
        unsafe {
            let handle = gdk_win32_window_get_handle(own.to_glib_none().0);
            let mut size = RECT::default();
            GetClientRect(handle, &mut size);
            let (width, height) = (size.right, size.bottom);
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width,
                    biHeight: -height,
                    biPlanes: 1,
                    biBitCount: 32,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = null_mut();
            let bitmap =
                CreateDIBSection(null_mut(), &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            let context = CreateCompatibleDC(null_mut());
            let before = SelectObject(context, bitmap);
            if all {
                // PW_CLIENTONLY and PW_RENDERFULLCONTENT.
                assert_ne!(PrintWindow(handle, context, 1 | 2), 0);
            } else {
                let from = GetDC(handle);
                BitBlt(context, 0, 0, width, height, from, 0, 0, SRCCOPY);
                ReleaseDC(handle, from);
            }
            GdiFlush();
            let count = (width * height) as usize;
            let pixels = std::slice::from_raw_parts(bits.cast::<u32>().cast_const(), count);
            let pixels = pixels.iter().map(|pixel| pixel & 0xff_ffff).collect();
            SelectObject(context, before);
            DeleteDC(context);
            DeleteObject(bitmap);
            assert_ne!(bits.cast_const(), null());
            Self {
                width: width as usize,
                pixels,
            }
        }
    }
    /// The rectangle around everything that is different, and how many pixels that are.
    pub fn difference(&self, other: &Self) -> Option<(usize, [usize; 4])> {
        assert_eq!(self.width, other.width);
        let mut found: Option<(usize, [usize; 4])> = None;
        for (i, (a, b)) in self.pixels.iter().zip(&other.pixels).enumerate() {
            if a != b {
                let (x, y) = (i % self.width, i / self.width);
                let (count, [left, top, right, bottom]) = found.unwrap_or((0, [x, y, x, y]));
                let around = [left.min(x), top.min(y), right.max(x), bottom.max(y)];
                found = Some((count + 1, around));
            }
        }
        found
    }
}
