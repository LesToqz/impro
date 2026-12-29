//! Native Windows frame integration.
//!
//! The window keeps its real Windows frame (side and bottom borders, shadow, snapping, system
//! menu), with square corners, but not its caption: impro's bar, docked at the top of the window
//! content, takes the caption's place with the menus and impro's own window buttons.
//! `policy` holds every decision as a pure function and is compiled on all hosts so Linux CI can
//! test it. Everything that calls the operating system is `cfg(windows)`; the shims below are
//! no-ops (or `None`) elsewhere so call sites stay free of `cfg` clutter.
pub mod policy;

#[cfg(windows)]
mod frame;
#[cfg(windows)]
mod sys;

/// Process-wide setup; call first thing in `main`, before GTK creates any window.
///
/// Sets the AppUserModelID so the taskbar groups and pins every impro window under the
/// identity the installer's shortcut carries. A failure only costs that grouping.
#[cfg(windows)]
pub fn init_process() {
    let _ = sys::set_app_user_model_id(impro_core::identity::APP_USER_MODEL_ID);
}

/// Hook a new window so its native frame follows the theme: applied when the window is realized
/// and again when it is first shown. No-op off Windows.
pub fn install_frame(window: &gtk::Window) {
    #[cfg(windows)]
    frame::install(window);
    #[cfg(not(windows))]
    let _ = window;
}

/// Replace the native caption of `window` with `bar` (see `frame::install_caption`): the bar
/// moves the window except over `controls`. No-op off Windows.
pub fn install_caption(window: &gtk::Window, bar: &gtk::Widget, controls: Vec<gtk::Widget>) {
    #[cfg(windows)]
    frame::install_caption(window, bar, controls);
    #[cfg(not(windows))]
    let _ = (window, bar, controls);
}

/// Let later starts of impro give their files to `window` (see [`hand_over`]). `handler` says
/// whether it takes them. No-op off Windows, where the application id does this.
pub fn accept_files(
    window: &gtk::Window,
    handler: impl Fn(Vec<std::path::PathBuf>) -> bool + 'static,
) {
    #[cfg(windows)]
    {
        use gtk::prelude::*;
        let handler: sys::FilesHandler = std::rc::Rc::new(handler);
        window.connect_realize(move |window| {
            if let Some(hwnd) = sys::hwnd(window) {
                sys::accept_files(hwnd, handler.clone());
            }
        });
    }
    #[cfg(not(windows))]
    let _ = (window, handler);
}

/// Give `files` to the impro window that was used last. `false` when no window takes them, and
/// always off Windows.
pub fn hand_over(files: &[std::path::PathBuf]) -> bool {
    #[cfg(windows)]
    return sys::hand_over(files);
    #[cfg(not(windows))]
    {
        let _ = files;
        false
    }
}

/// Re-apply the caption colours after a theme or accent change. No-op off Windows.
pub fn refresh_frame(window: &gtk::Window) {
    #[cfg(windows)]
    frame::apply(window);
    #[cfg(not(windows))]
    let _ = window;
}

/// The native handle of a realized window, for a program to open in front of it; 0 off Windows.
pub fn native_handle(window: &gtk::Window) -> isize {
    #[cfg(windows)]
    return sys::hwnd(window).map_or(0, |handle| handle as isize);
    #[cfg(not(windows))]
    {
        let _ = window;
        0
    }
}

/// `AppsUseLightTheme` of the current user: `Some(true)` when apps should be light.
pub fn system_apps_use_light_theme() -> Option<bool> {
    #[cfg(windows)]
    return sys::apps_use_light_theme();
    #[cfg(not(windows))]
    None
}

/// Whether Windows client-area animations are on (`SPI_GETCLIENTAREAANIMATION`).
pub fn system_client_area_animations() -> Option<bool> {
    #[cfg(windows)]
    return sys::client_area_animations();
    #[cfg(not(windows))]
    None
}
