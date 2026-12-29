//! One compact bar at the top of the window: the menus on the left and impro's own minimise,
//! maximise and close buttons on the right, nothing else.
//!
//! Two placements share one widget and one stylesheet: the client-side header bar
//! (`TitleBar::new`, installed with `Window::set_titlebar`) and the docked bar
//! (`TitleBar::new_docked`, an ordinary widget packed at the top of the window content). On
//! Windows the docked bar replaces the native caption, which the frame code removes (see
//! `crates/impro/src/win`); everywhere the window buttons are drawn as vector glyphs.
//!
//! `bar_menu` fills the bar with menus whose popups join their item, and `titled_bar` is the same bar
//! for a secondary window, with the window's name in place of the menus.
//!
//! Left of the window buttons there is room for the update icon, which stays hidden until the
//! application, which knows about updates, calls `show_update`.
//!
//! The dock toggles, the settings cog and the title label are no longer shown. They are still
//! built, unparented, so the request signals and the state synchronisation used by the menus
//! and shortcuts keep one implementation.
use glib::subclass::prelude::*;
use gtk::{cairo, prelude::*, subclass::prelude::*};
use std::{
    cell::{Cell, OnceCell, RefCell},
    sync::OnceLock,
};
/// Height of the bar, its bottom rule included, in logical pixels.
pub const HEADER_HEIGHT: i32 = 32;
/// Width of each window button.
pub const WINDOW_BUTTON_WIDTH: i32 = 32;
/// Edge of the window button glyphs.
pub const WINDOW_ICON_SIZE: i32 = 18;
pub const GLYPH_OPACITY: f64 = 0.85;
/// Edge of the dock toggle, settings and update glyphs in logical pixels (before display scaling).
pub const GLYPH_SIZE: i32 = 16;
mod imp {
    use super::*;
    #[derive(Default)]
    pub struct TitleBar {
        pub controls: OnceCell<Controls>,
        pub update_open: Cell<bool>,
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
    impl WidgetImpl for TitleBar {
        fn draw(&self, cr: &cairo::Context) -> glib::Propagation {
            let drawn = self.parent_draw(cr);
            if let Some(controls) = self.controls.get().filter(|_| self.update_open.get()) {
                join_to_popup(self.obj().upcast_ref(), &controls.update, cr);
            }
            drawn
        }
    }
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
    update: gtk::Button,
    window_controls: gtk::Box,
    window_buttons: [gtk::Button; 3],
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
/// A flat button as tall as the bar, showing a vector glyph.
fn bar_button(glyph: &str, size: i32) -> gtk::Button {
    let button = gtk::Button::new();
    button.set_relief(gtk::ReliefStyle::None);
    button.set_focus_on_click(false);
    button.set_can_focus(false);
    button.set_valign(gtk::Align::Fill);
    button.add(&impro_ui::glyphs::image(glyph, size));
    button
}
/// Name a button for the pointer and for screen readers.
fn name_button(button: &gtk::Button, tooltip: &str, name: &str) {
    button.set_tooltip_text(Some(tooltip));
    if let Some(a) = button.accessible() {
        a.set_name(name);
    }
}
fn set_glyph(button: &gtk::Button, glyph: &str) {
    if let Some(image) = button
        .child()
        .and_then(|w| w.downcast::<gtk::DrawingArea>().ok())
    {
        impro_ui::glyphs::set_name(&image, glyph);
    }
}
/// A flat window button with a vector glyph that acts on the window it is in: `minimize`,
/// `maximize` (restore while maximised) or `close`.
fn window_button(kind: &'static str, glyph: &str, tooltip: &str) -> gtk::Button {
    let button = bar_button(glyph, WINDOW_ICON_SIZE);
    button.style_context().add_class("titlebutton");
    button.style_context().add_class(kind);
    name_button(&button, tooltip, tooltip);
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
    button
}
/// All three window buttons, in a box.
fn window_controls() -> (gtk::Box, [gtk::Button; 3]) {
    let controls = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    controls.style_context().add_class("impro-window-controls");
    let buttons = [
        window_button("minimize", "window-minimize", "Minimize"),
        window_button("maximize", "window-maximize", "Maximize"),
        window_button("close", "window-close", "Close"),
    ];
    for button in &buttons {
        controls.pack_start(button, false, false, 0);
    }
    follow_window(&controls, &buttons[1]);
    (controls, buttons)
}
/// Keep the maximise button on the state of the window that `controls` are in.
fn follow_window(controls: &gtk::Box, maximize: &gtk::Button) {
    let followed = RefCell::new(None::<(glib::WeakRef<gtk::Window>, glib::SignalHandlerId)>);
    let maximize = maximize.downgrade();
    controls.connect_hierarchy_changed(move |controls, _| {
        let window = controls
            .toplevel()
            .and_then(|w| w.downcast::<gtk::Window>().ok());
        let mut followed = followed.borrow_mut();
        let previous = followed.as_ref().and_then(|(weak, _)| weak.upgrade());
        if previous.is_some() && previous == window {
            return;
        }
        if let (Some(old), Some((_, handler))) = (previous, followed.take()) {
            old.disconnect(handler);
        }
        if let (Some(window), Some(button)) = (window, maximize.upgrade()) {
            show_maximized(&button, window.is_maximized());
            let weak = maximize.clone();
            let handler = window.connect_is_maximized_notify(move |window| {
                if let Some(button) = weak.upgrade() {
                    show_maximized(&button, window.is_maximized());
                }
            });
            *followed = Some((window.downgrade(), handler));
        }
    });
}
fn show_maximized(button: &gtk::Button, maximized: bool) {
    let (glyph, tooltip) = if maximized {
        ("window-restore", "Restore")
    } else {
        ("window-maximize", "Maximize")
    };
    set_glyph(button, glyph);
    name_button(button, tooltip, tooltip);
}
/// What every bar of the application has in common, whatever it carries.
fn style_bar(bar: &gtk::HeaderBar, docked: bool) {
    bar.style_context().add_class("impro-titlebar");
    if docked {
        bar.style_context().add_class("impro-titlebar-docked");
    }
    bar.set_spacing(0);
    // impro draws the window buttons itself, so GTK's decoration buttons stay off.
    bar.set_show_close_button(false);
    // An empty centre: without a custom title GTK would put its own title and subtitle
    // box there, two lines of text taller than the bar (and the window title on Linux).
    bar.set_custom_title(Some(&gtk::Box::new(gtk::Orientation::Horizontal, 0)));
}
/// The bar with a window's name in place of the menus, without window buttons yet.
fn named_bar(title: &str, docked: bool) -> gtk::HeaderBar {
    let bar = gtk::HeaderBar::new();
    style_bar(&bar, docked);
    // Not shown (see `style_bar`), but GTK names the window after its header bar.
    bar.set_title(Some(title));
    let label = gtk::Label::new(Some(title));
    label.style_context().add_class("impro-title");
    bar.pack_start(&label);
    bar
}
/// The bar of a secondary window, like the main window's with the window's name in place of the
/// menus, and the box holding its window buttons. `docked` says how it will be placed, as for
/// [`TitleBar::new`] and [`TitleBar::new_docked`].
pub fn titled_bar(title: &str, docked: bool) -> (gtk::HeaderBar, gtk::Box) {
    let bar = named_bar(title, docked);
    let (controls, _) = window_controls();
    if !docked || cfg!(windows) {
        bar.pack_end(&controls);
    }
    (bar, controls)
}
/// Make a dialog a flat box like the popups, under a bar like the windows', with `title` and a
/// close button; its buttons fill the row below from line to line. Call it before the dialog is
/// shown. GTK draws the frame on every platform, so none of it comes from the system's colours.
pub fn frame_dialog(dialog: &impl IsA<gtk::Dialog>, title: &str) {
    let dialog = dialog.upcast_ref::<gtk::Dialog>();
    dialog.style_context().add_class("impro-dialog");
    let bar = named_bar(title, false);
    bar.pack_end(&window_button("close", "window-close", "Close"));
    bar.show_all();
    dialog.set_titlebar(Some(&bar));
    fill_button_row(dialog.upcast_ref());
    // GTK sets a message right under the bar, with more room below it than above.
    if let Some(message) = dialog.downcast_ref::<gtk::MessageDialog>() {
        let (area, margin) = (message.message_area(), impro_ui::scale::px(18));
        area.set_margin_top(margin);
        area.set_margin_bottom(margin);
        dialog.content_area().set_spacing(0);
    }
}
/// Let the dialog's buttons share the full width, as GTK does in message dialogs only.
fn fill_button_row(widget: &gtk::Widget) {
    if let Some(row) = widget.downcast_ref::<gtk::ButtonBox>() {
        row.set_layout(gtk::ButtonBoxStyle::Expand);
    } else if let Some(container) = widget.downcast_ref::<gtk::Container>() {
        container.forall(fill_button_row);
    }
}
/// Append a menu named `label` to the menu bar and return its popup, still empty. While it is
/// open the item and the popup are one box, like the active editor tab and its page: the bar's
/// rule and the popup's border are left out between them.
pub fn bar_menu(menu_bar: &gtk::MenuBar, label: &str) -> gtk::Menu {
    let item = gtk::MenuItem::with_label(label);
    let menu = impro_ui::widgets::menu();
    item.set_submenu(Some(&menu));
    menu_bar.append(&item);
    let item = item.downgrade();
    // After the class handler, which paints the popup's border.
    menu.connect_local("draw", true, move |values| {
        if let (Ok(menu), Ok(cr), Some(item)) = (
            values[0].get::<gtk::Menu>(),
            values[1].get::<cairo::Context>(),
            item.upgrade(),
        ) {
            join_to_item(&menu, &item, &cr);
        }
        Some(false.to_value())
    });
    menu
}
/// A menu entry with its shortcut on the right, written like everywhere else in impro. GTK's own
/// label would put the modifiers in another order (`Shift+Ctrl+P`).
pub fn menu_entry(label: &str, shortcut: Option<&str>) -> gtk::MenuItem {
    let Some(shortcut) = shortcut else {
        return gtk::MenuItem::with_label(label);
    };
    let item = gtk::MenuItem::new();
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    let name = gtk::Label::new(Some(label));
    name.set_xalign(0.0);
    let keys = gtk::Label::new(Some(shortcut));
    keys.style_context().add_class("impro-shortcut");
    row.pack_start(&name, true, true, 0);
    row.pack_end(&keys, false, false, 0);
    item.add(&row);
    if let Some(a) = item.accessible() {
        a.set_name(label);
    }
    item
}
/// The name and the shortcut that a menu entry shows.
pub fn menu_entry_texts(item: &gtk::MenuItem) -> (String, Option<String>) {
    let row = item.child().and_then(|w| w.downcast::<gtk::Box>().ok());
    let Some(row) = row else {
        return (item.label().unwrap_or_default().into(), None);
    };
    let mut texts = row
        .children()
        .into_iter()
        .filter_map(|w| w.downcast::<gtk::Label>().ok())
        .map(|label| label.text().to_string());
    (texts.next().unwrap_or_default(), texts.next())
}
/// Paint the popup's background over its top border where it meets the open item.
fn join_to_item(menu: &gtk::Menu, item: &gtk::MenuItem, cr: &cairo::Context) {
    let (Some((menu_x, menu_y)), Some((item_x, item_y))) = (on_screen(menu), on_screen(item))
    else {
        return;
    };
    // Without room below the bar GTK places the popup elsewhere, with a border of its own.
    if menu_y != item_y + item.allocated_height() {
        return;
    }
    let context = menu.style_context();
    let frame = context.border(menu.state_flags());
    let dividers = item.style_context().border(item.state_flags());
    let left = (item_x + i32::from(dividers.left) - menu_x).max(i32::from(frame.left));
    let right = (item_x + item.allocated_width() - i32::from(dividers.right) - menu_x)
        .min(menu.allocated_width() - i32::from(frame.right));
    if left < right {
        gtk::render_background(
            &context,
            cr,
            f64::from(left),
            0.0,
            f64::from(right - left),
            f64::from(frame.top),
        );
    }
}
/// Paint an open button's background over the bar's rule below it, so that it runs into its popup.
fn join_to_popup(bar: &gtk::Widget, button: &gtk::Button, cr: &cairo::Context) {
    let Some((x, _)) = button.translate_coordinates(bar, 0, 0) else {
        return;
    };
    let context = button.style_context();
    let edges = context.border(button.state_flags());
    let rule = i32::from(bar.style_context().border(bar.state_flags()).bottom);
    gtk::render_background(
        &context,
        cr,
        f64::from(x + i32::from(edges.left)),
        f64::from(bar.allocated_height() - rule),
        f64::from(button.allocated_width() - i32::from(edges.left) - i32::from(edges.right)),
        f64::from(rule),
    );
}
/// Position of a widget's top-left corner on the screen.
fn on_screen(widget: &impl IsA<gtk::Widget>) -> Option<(i32, i32)> {
    let toplevel = widget.toplevel()?;
    let (x, y) = widget.translate_coordinates(&toplevel, 0, 0)?;
    let (_, left, top) = toplevel.window()?.origin();
    Some((left + x, top + y))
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
        style_bar(this.upcast_ref(), docked);
        // The items take the bar's full height, so an open one meets its popup.
        menu_bar.set_valign(gtk::Align::Fill);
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
        let update = bar_button("refresh", GLYPH_SIZE);
        update.style_context().add_class("impro-update-button");
        update.show_all();
        update.hide();
        update.set_no_show_all(true);
        // Not in the bar itself: GTK holds on to the style classes that a child of a header bar had,
        // so the icon would stay lit, and look open after its popup has closed.
        let update_box = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        update_box.pack_start(&update, false, false, 0);
        update_box.show();
        this.pack_end(&update_box);
        let _ = this.imp().controls.set(Controls {
            settings,
            dock,
            bottom,
            explorer,
            handlers: [dh, bh, eh],
            title,
            docked,
            menu_bar: menu_bar.clone(),
            update,
            window_controls,
            window_buttons,
        });
        this
    }
    fn controls(&self) -> &Controls {
        self.imp().controls.get().expect("constructed title bar")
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
    /// The update icon, left of the window buttons. Hidden until `show_update`.
    pub fn update_button(&self) -> gtk::Button {
        self.controls().update.clone()
    }
    /// Show the update icon: two arrows in a circle, as quiet as the window buttons, which look for
    /// a newer version, or, while version `offered` is newer than the running one, the download
    /// arrow in the accent colour.
    pub fn show_update(&self, offered: Option<&str>) {
        let button = &self.controls().update;
        let context = button.style_context();
        if let Some(version) = offered {
            context.add_class("impro-lit");
            set_glyph(button, "download");
            name_button(button, &format!("impro {version} is available"), "Update");
        } else {
            context.remove_class("impro-lit");
            set_glyph(button, "refresh");
            name_button(button, "Check for updates", "Check for updates");
        }
        button.set_has_tooltip(!self.imp().update_open.get());
        button.show();
    }
    /// While its popup is open the update icon and the popup are one box, like an open menu and its
    /// item: the bar's rule is left out between them.
    pub fn set_update_open(&self, open: bool) {
        let button = &self.controls().update;
        let context = button.style_context();
        // The popup says what the icon does, and the tip would lie over its close button.
        button.set_has_tooltip(!open);
        if open {
            context.add_class("impro-open");
        } else {
            context.remove_class("impro-open");
        }
        self.imp().update_open.set(open);
        self.queue_draw();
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
    impro_ui::render_css(
        concat!(include_str!("titlebar.css"), include_str!("dialog.css")),
        &ui,
    )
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
            "refresh",
            "download",
        ] {
            assert!(impro_ui::glyphs::exists(name), "{name}");
        }
    }
}
