//! Colours the native Windows caption from the active theme through DWM window attributes.
//!
//! Dark or light caption glyphs work from Windows 10 (build 18985, and 1809 through the
//! pre-20H1 attribute number); caption, text and border colours and the square-corner request
//! need Windows 11 (build 22000). Anything the running Windows does not know is skipped silently.
use super::{policy, sys};
use glib::translate::ToGlibPtr;
use gtk::prelude::*;
use std::{cell::Cell, rc::Rc, sync::OnceLock};

// The pure policy keeps its own copies of the dwmapi.h numbers so Linux can test them; a
// mismatch with windows-sys fails the Windows build here.
const _: () = {
    use windows_sys::Win32::Graphics::Dwm as dwm;
    assert!(policy::DWMWA_USE_IMMERSIVE_DARK_MODE == dwm::DWMWA_USE_IMMERSIVE_DARK_MODE);
    assert!(policy::DWMWA_WINDOW_CORNER_PREFERENCE == dwm::DWMWA_WINDOW_CORNER_PREFERENCE);
    assert!(policy::DWMWA_BORDER_COLOR == dwm::DWMWA_BORDER_COLOR);
    assert!(policy::DWMWA_CAPTION_COLOR == dwm::DWMWA_CAPTION_COLOR);
    assert!(policy::DWMWA_TEXT_COLOR == dwm::DWMWA_TEXT_COLOR);
    assert!(policy::DWMWCP_DONOTROUND as i32 == dwm::DWMWCP_DONOTROUND);
};

/// Apply when the window is realized (before it is first shown, so no flash of the default
/// colours) and once more after the first map; both are idempotent.
pub fn install(window: &gtk::Window) {
    window.connect_realize(apply);
    let mapped = Rc::new(Cell::new(false));
    window.connect_map(move |window| {
        if !mapped.replace(true) {
            apply(window);
            fit_to_monitor(window);
        }
    });
    paint_each_size(window);
}

/// Paint as soon as the window has another size. GTK's frame clock paints when nothing else is
/// waiting, and while somebody drags an edge of the window, the next size always is.
fn paint_each_size(window: &gtk::Window) {
    let size = Cell::new((0, 0));
    let due = Rc::new(Cell::new(false));
    window.connect_configure_event(move |window, event| {
        if size.replace(event.size()) == event.size() || due.replace(true) {
            return false;
        }
        let (window, due) = (window.downgrade(), due.clone());
        // Right after GTK has heard of the size, too.
        glib::idle_add_local_full(glib::Priority::HIGH, move || {
            due.set(false);
            let window = window.upgrade().filter(|window| window.is_mapped());
            if let Some((window, native)) = window.and_then(|w| w.window().map(|n| (w, n))) {
                window.check_resize();
                // SAFETY: a live window, on the GTK thread and not while it is being painted.
                unsafe { gdk::ffi::gdk_window_process_updates(native.to_glib_none().0, 1) };
            }
            glib::ControlFlow::Break
        });
        false
    });
}

/// Remove the window's native caption once it is realized, and keep the system told which
/// part of the client area is now the caption: `bar` moves the window, except over
/// `controls` (the menus and the window buttons), which take their own clicks.
pub fn install_caption(window: &gtk::Window, bar: &gtk::Widget, controls: Vec<gtk::Widget>) {
    let controls = std::rc::Rc::new(controls);
    // GTK may lay the bar out before the window has a handle: report it again once it does.
    let (weak_bar, list) = (bar.downgrade(), controls.clone());
    window.connect_realize(move |window| {
        if let Some(hwnd) = sys::hwnd(window) {
            sys::remove_caption(hwnd);
        }
        if let Some(bar) = weak_bar.upgrade() {
            update_caption(window, &bar, &list);
        }
    });
    let (weak_bar, list) = (bar.downgrade(), controls.clone());
    window.connect_map(move |window| {
        if let Some(bar) = weak_bar.upgrade() {
            update_caption(window, &bar, &list);
        }
    });
    let weak = window.downgrade();
    bar.connect_size_allocate(move |bar, _| {
        if let Some(window) = weak.upgrade() {
            update_caption(&window, bar, &controls);
        }
    });
}

/// Report the bar's geometry, in client pixels, to the window procedure.
fn update_caption(window: &gtk::Window, bar: &gtk::Widget, controls: &[gtk::Widget]) {
    let Some(hwnd) = sys::hwnd(window) else {
        return;
    };
    let scale = window.scale_factor();
    let rect = |widget: &gtk::Widget| {
        if !widget.is_visible() || widget.parent().is_none() {
            return None;
        }
        let (x, y) = widget.translate_coordinates(window, 0, 0)?;
        Some(policy::Rect {
            x: x * scale,
            y: y * scale,
            width: widget.allocated_width() * scale,
            height: widget.allocated_height() * scale,
        })
    };
    let Some(area) = rect(bar) else {
        return;
    };
    sys::set_caption_layout(
        hwnd,
        policy::CaptionLayout {
            height: area.y + area.height,
            controls: controls.iter().filter_map(rect).collect(),
        },
    );
}

/// Once, right after the first map: when the window is larger than the usable area (taskbar
/// excluded) of the monitor it is on, together with the native frame, resize it to fit.
///
/// Windows keeps an oversized default window as it is, so a 1024x768 screen, or a laptop scaled
/// to 150 percent, showed a window running off its bottom edge. This runs after the map, never
/// while the window is built: an earlier attempt that changed the default size and queried the
/// monitor during construction left the installed application's first paint blank in CI. A
/// maximized window is left alone. `IMPRO_QA_TIMING` prints what was decided.
fn fit_to_monitor(window: &gtk::Window) {
    if window.is_maximized() {
        return;
    }
    let work = work_area_of(window);
    let current = window.size();
    let fitted = policy::fit_default_size(current, work);
    if std::env::var_os(impro_core::identity::QA_TIMING_ENV).is_some() {
        eprintln!("impro: fit: work_area={work:?} current={current:?} fitted={fitted:?}");
    }
    if fitted != current {
        window.resize(fitted.0, fitted.1);
    }
}

/// Width and height of the usable area of the monitor the window is on, in GTK's logical pixels.
fn work_area_of(window: &gtk::Window) -> Option<(i32, i32)> {
    let native = window.window()?;
    let area = window.display().monitor_at_window(&native)?.workarea();
    Some((area.width(), area.height()))
}

/// Read the effective theme (accent included) and push it to the window's DWM attributes.
pub fn apply(window: &impl IsA<gtk::Widget>) {
    let Some(hwnd) = sys::hwnd(window) else {
        return;
    };
    let ui = impro_ui::current_theme()
        .map(|theme| theme.ui.clone())
        .unwrap_or_else(|| impro_core::themes::get_theme(None).ui.clone());
    let style = policy::caption_style(&ui);
    let dark = u32::from(style.dark);
    // Attribute 20 from Windows 10 20H1; the same switch was number 19 on 1809 to 1909.
    if !sys::set_window_attribute(hwnd, policy::DWMWA_USE_IMMERSIVE_DARK_MODE, dark) {
        let _ = sys::set_window_attribute(
            hwnd,
            policy::DWMWA_USE_IMMERSIVE_DARK_MODE_BEFORE_20H1,
            dark,
        );
    }
    if policy::supports_caption_colors(windows_build()) {
        for (attribute, value) in policy::caption_attributes(&style) {
            let _ = sys::set_window_attribute(hwnd, attribute, value);
        }
    }
}

fn windows_build() -> Option<u32> {
    static BUILD: OnceLock<Option<u32>> = OnceLock::new();
    *BUILD.get_or_init(sys::build_number)
}
