//! One compact bar at the top of the window: the menus on the left and impro's own minimise,
//! maximise and close buttons on the right, nothing else.
//!
//! Two placements share one widget and one stylesheet: the client-side header bar
//! (`TitleBar::new`, installed with `Window::set_titlebar`) and the docked bar
//! (`TitleBar::new_docked`, an ordinary widget packed at the top of the window content). On
//! Windows the docked bar replaces the native caption, which the frame code removes (see
//! `crates/impro/src/win`); everywhere the window buttons are drawn as vector glyphs.
//!
//! The dock toggles, the settings cog and the title label are no longer shown. They are still
//! built, unparented, so the request signals and the state synchronisation used by the menus
//! and shortcuts keep one implementation.
use glib::subclass::prelude::*;
use gtk::{prelude::*, subclass::prelude::*};
use std::{cell::OnceCell, sync::OnceLock};
/// Height of the bar, its bottom rule included, in logical pixels.
pub const HEADER_HEIGHT: i32 = 32;
/// Width of each window button.
pub const WINDOW_BUTTON_WIDTH: i32 = 32;
/// Edge of the window button glyphs.
pub const WINDOW_ICON_SIZE: i32 = 18;
pub const GLYPH_OPACITY: f64 = 0.85;
/// Edge of the dock toggle and settings glyphs in logical pixels (before display scaling).
pub const GLYPH_SIZE: i32 = 16;
mod imp {
    use super::*;
    #[derive(Default)]
    pub struct TitleBar {
        pub controls: OnceCell<Controls>,
    }
    #[glib::object_subclass]
    impl ObjectSubclass for TitleBar {
        const NAME: &'static str = "ImproTitleBar";
        type Type = super::TitleBar;
        type ParentType = gtk::HeaderBar;
    }
    impl ObjectImpl for TitleBar {
        fn signals() -> &'static [glib::subclass::Signal] {
            static SIGNALS: OnceLock<Vec<glib::subclass::Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| {
                [
                    "settings-requested",
                    "dock-toggle-requested",
                    "bottom-dock-toggle-requested",
                    "explorer-toggle-requested",
                ]
                .iter()
                .map(|name| glib::subclass::Signal::builder(name).build())
                .collect()
            })
        }
    }
    impl WidgetImpl for TitleBar {}
    impl ContainerImpl for TitleBar {}
    impl HeaderBarImpl for TitleBar {}
}
pub struct Controls {
    settings: gtk::Button,
    dock: gtk::ToggleButton,
    bottom: gtk::ToggleButton,
    explorer: gtk::ToggleButton,
    handlers: [glib::SignalHandlerId; 3],
    title: gtk::Label,
    docked: bool,
    menu_bar: gtk::MenuBar,
    window_controls: gtk::Box,
    window_buttons: [gtk::Button; 3],
    /// The window whose maximised state the maximise button shows.
    followed: std::cell::RefCell<Option<(glib::WeakRef<gtk::Window>, glib::SignalHandlerId)>>,
}
glib::wrapper! {pub struct TitleBar(ObjectSubclass<imp::TitleBar>) @extends gtk::HeaderBar,gtk::Container,gtk::Widget, @implements gtk::Buildable;}
/// Flat clickable icon showing a vector glyph (see `impro_ui::glyphs`), so the toggles look the
/// same whatever icon theme the platform ships.
fn glyph(button: &impl IsA<gtk::Button>, name: &str) {
    let button = button.as_ref();
    button.set_relief(gtk::ReliefStyle::None);
    button.set_valign(gtk::Align::Center);
    button.style_context().add_class("flat");
    button.style_context().add_class("impro-settings-button");
    button.add(&impro_ui::glyphs::image(name, GLYPH_SIZE));
    if let Some(child) = button.child() {
        child.set_opacity(GLYPH_OPACITY);
    }
}
/// Minimise, maximise (restore while maximised) and close, as flat buttons with vector glyphs.
fn window_controls() -> (gtk::Box, [gtk::Button; 3]) {
    let controls = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    controls.style_context().add_class("impro-window-controls");
    let make = |kind: &'static str, glyph: &str, tooltip: &str| {
        let button = gtk::Button::new();
        button.set_relief(gtk::ReliefStyle::None);
        button.set_focus_on_click(false);
        button.set_can_focus(false);
        button.set_valign(gtk::Align::Fill);
        button.style_context().add_class("titlebutton");
        button.style_context().add_class(kind);
        button.set_tooltip_text(Some(tooltip));
        if let Some(a) = button.accessible() {
            a.set_name(tooltip);
        }
        button.add(&impro_ui::glyphs::image(glyph, WINDOW_ICON_SIZE));
        button.connect_clicked(move |button| {
            let Some(window) = button
                .toplevel()
                .and_then(|w| w.downcast::<gtk::Window>().ok())
            else {
                return;
            };
            match kind {
                "minimize" => window.iconify(),
                "maximize" if window.is_maximized() => window.unmaximize(),
                "maximize" => window.maximize(),
                _ => window.close(),
            }
        });
        controls.pack_start(&button, false, false, 0);
        button
    };
    let buttons = [
        make("minimize", "window-minimize", "Minimize"),
        make("maximize", "window-maximize", "Maximize"),
        make("close", "window-close", "Close"),
    ];
    (controls, buttons)
}
impl TitleBar {
    /// Menus are supplied by the window so actions and accelerators remain centralized.
    pub fn new(menu_bar: &gtk::MenuBar) -> Self {
        Self::build(menu_bar, false)
    }
    /// The same bar packed above the window content instead of passed to
    /// `Window::set_titlebar`. On Windows it is the window's caption (the frame code removes the
    /// native one); elsewhere, where the window manager keeps its caption, it shows no window
    /// buttons.
    pub fn new_docked(menu_bar: &gtk::MenuBar) -> Self {
        Self::build(menu_bar, true)
    }
    fn build(menu_bar: &gtk::MenuBar, docked: bool) -> Self {
        let this: Self = glib::Object::new();
        this.style_context().add_class("impro-titlebar");
        if docked {
            this.style_context().add_class("impro-titlebar-docked");
        }
        this.set_spacing(0);
        // impro draws the window buttons itself, so GTK's decoration buttons stay off.
        this.set_show_close_button(false);
        // An empty centre: without a custom title GTK would put its own title and subtitle
        // box there, two lines of text taller than the bar (and the window title on Linux).
        this.set_custom_title(Some(&gtk::Box::new(gtk::Orientation::Horizontal, 0)));
        menu_bar.set_valign(gtk::Align::Center);
        this.pack_start(menu_bar);
        let make = |name: &str, tooltip, accessible, signal: &'static str| {
            let b = gtk::ToggleButton::new();
            glyph(&b, name);
            b.set_tooltip_text(Some(tooltip));
            if let Some(a) = b.accessible() {
                a.set_name(accessible);
            }
            let weak = this.downgrade();
            let h = b.connect_clicked(move |_| {
                if let Some(t) = weak.upgrade() {
                    t.emit_by_name::<()>(signal, &[]);
                }
            });
            (b, h)
        };
        let (explorer, eh) = make(
            "panel-left",
            "Toggle file explorer (Ctrl+B)",
            "Toggle file explorer",
            "explorer-toggle-requested",
        );
        let title = gtk::Label::new(Some("impro"));
        title.style_context().add_class("impro-title");
        let settings = gtk::Button::new();
        glyph(&settings, "settings");
        settings.set_tooltip_text(Some("Settings (Ctrl+,)"));
        if let Some(a) = settings.accessible() {
            a.set_name("Settings");
        }
        let weak = this.downgrade();
        settings.connect_clicked(move |_| {
            if let Some(t) = weak.upgrade() {
                t.emit_by_name::<()>("settings-requested", &[]);
            }
        });
        let (dock, dh) = make(
            "panel-right",
            "Toggle right terminal / graph dock (Ctrl+Alt+`)",
            "Toggle right dock",
            "dock-toggle-requested",
        );
        let (bottom, bh) = make(
            "panel-bottom",
            "Toggle terminal below (Ctrl+`)",
            "Toggle terminal below",
            "bottom-dock-toggle-requested",
        );
        let (window_controls, window_buttons) = window_controls();
        if !docked || cfg!(windows) {
            this.pack_end(&window_controls);
        }
        this.connect_hierarchy_changed(|bar, _| bar.follow_window());
        let _ = this.imp().controls.set(Controls {
            settings,
            dock,
            bottom,
            explorer,
            handlers: [dh, bh, eh],
            title,
            docked,
            menu_bar: menu_bar.clone(),
            window_controls,
            window_buttons,
            followed: Default::default(),
        });
        this
    }
    fn controls(&self) -> &Controls {
        self.imp().controls.get().expect("constructed title bar")
    }
    /// Keep the maximise button's glyph on the state of the window the bar is in.
    fn follow_window(&self) {
        let Some(controls) = self.imp().controls.get() else {
            return;
        };
        let window = self
            .toplevel()
            .and_then(|w| w.downcast::<gtk::Window>().ok());
        let mut followed = controls.followed.borrow_mut();
        let same = match (&*followed, &window) {
            (Some((weak, _)), Some(window)) => weak.upgrade().as_ref() == Some(window),
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        if let Some((weak, handler)) = followed.take() {
            if let Some(old) = weak.upgrade() {
                old.disconnect(handler);
            }
        }
        if let Some(window) = window {
            let weak = self.downgrade();
            let handler = window.connect_is_maximized_notify(move |window| {
                if let Some(bar) = weak.upgrade() {
                    bar.show_maximized(window.is_maximized());
                }
            });
            self.show_maximized(window.is_maximized());
            *followed = Some((window.downgrade(), handler));
        }
    }
    fn show_maximized(&self, maximized: bool) {
        let button = &self.controls().window_buttons[1];
        let (glyph, tooltip) = if maximized {
            ("window-restore", "Restore")
        } else {
            ("window-maximize", "Maximize")
        };
        if let Some(image) = button
            .child()
            .and_then(|w| w.downcast::<gtk::DrawingArea>().ok())
        {
            impro_ui::glyphs::set_name(&image, glyph);
        }
        button.set_tooltip_text(Some(tooltip));
        if let Some(a) = button.accessible() {
            a.set_name(tooltip);
        }
    }
    pub fn settings_button(&self) -> gtk::Button {
        self.controls().settings.clone()
    }
    pub fn dock_button(&self) -> gtk::ToggleButton {
        self.controls().dock.clone()
    }
    pub fn bottom_dock_button(&self) -> gtk::ToggleButton {
        self.controls().bottom.clone()
    }
    pub fn explorer_button(&self) -> gtk::ToggleButton {
        self.controls().explorer.clone()
    }
    /// The application name. It is not shown: the bar holds only the menus and the window
    /// buttons, and the caption text lives in the window title.
    pub fn title_label(&self) -> gtk::Label {
        self.controls().title.clone()
    }
    /// The menu bar the window supplied.
    pub fn menu_bar(&self) -> gtk::MenuBar {
        self.controls().menu_bar.clone()
    }
    /// The box holding the window buttons (unparented on a docked bar outside Windows).
    pub fn window_controls(&self) -> gtk::Box {
        self.controls().window_controls.clone()
    }
    /// Minimise, maximise/restore and close, in that order.
    pub fn window_buttons(&self) -> [gtk::Button; 3] {
        self.controls().window_buttons.clone()
    }
    /// True for a bar built with `new_docked`.
    pub fn is_docked(&self) -> bool {
        self.controls().docked
    }
    fn sync(&self, b: &gtk::ToggleButton, index: usize, active: bool) {
        let h = &self.controls().handlers[index];
        b.block_signal(h);
        b.set_active(active);
        b.unblock_signal(h);
    }
    pub fn set_dock_active(&self, active: bool) {
        self.sync(&self.controls().dock, 0, active);
    }
    pub fn set_bottom_dock_active(&self, active: bool) {
        self.sync(&self.controls().bottom, 1, active);
    }
    pub fn set_explorer_active(&self, active: bool) {
        self.sync(&self.controls().explorer, 2, active);
    }
    /// Connect one of the four native request signals.
    pub fn connect_request(
        &self,
        signal: &str,
        callback: impl Fn(&Self) + 'static,
    ) -> glib::SignalHandlerId {
        self.connect_local(signal, false, move |v| {
            if let Ok(this) = v[0].get::<Self>() {
                callback(&this);
            }
            None
        })
    }
}
pub fn css(ui: &impro_core::themes::UiColors) -> String {
    let mut ui = ui.clone();
    ui.insert("hover".into(), format!("alpha({}, 0.067)", ui["overlay"]));
    ui.insert("pressed".into(), format!("alpha({}, 0.12)", ui["overlay"]));
    ui.insert(
        "window_glyph".into(),
        format!("mix({}, {}, 0.5)", ui["foreground"], ui["overlay"]),
    );
    impro_ui::render_css(include_str!("titlebar.css"), &ui)
}

#[cfg(test)]
mod tests {
    #[test]
    fn test_toggle_settings_and_window_glyphs_need_no_icon_theme() {
        for name in [
            "panel-left",
            "panel-right",
            "panel-bottom",
            "settings",
            "window-minimize",
            "window-maximize",
            "window-restore",
            "window-close",
        ] {
            assert!(impro_ui::glyphs::exists(name), "{name}");
        }
    }
}
