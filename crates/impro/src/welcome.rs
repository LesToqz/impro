//! The editor's empty state: the main ways to start, and recent folders.
//!
//! Plain GTK widgets styled through `impro_ui::register_css`, so theme and accent changes
//! apply live with the rest of the application. Nothing here animates or runs a timer, the
//! rows are ordinary buttons (Tab, arrows, Enter and Space work), and construction reads no
//! file: the recent list comes from the in-memory view of `state.json` loaded in `launch`.
use crate::{app_icon, launch, window::WindowWidgets, MainWindow};
use gtk::{atk::prelude::AtkObjectExt, prelude::*};
use impro_core::themes::UiColors;
use impro_ui::{
    scale::px,
    widgets::{CenteredColumn, WrapBox},
};
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::{Rc, Weak},
};

/// Recent folders shown on the page; the File menu lists all of them.
const MAX_SHOWN: usize = 5;
const COLUMN_WIDTH: i32 = 316;
const COLUMN_GAP: i32 = 40;
/// The icon has a PNG of exactly this size at 100, 150 and 200 percent.
const LOGO_SIZE: i32 = 32;
/// Panes shorter than this (in pixels) use the compact layout.
const COMPACT_BELOW: i32 = 420;

// Secondary text is the foreground at 74% rather than the muted token: that keeps every
// bundled theme at or above 4.5:1 on the page, which `muted` does not (3.2:1 to 4.5:1 on
// several themes). Rows are flat like the file tree's: the same hover tint and focus line.
const CSS: &str = r#"
.impro-welcome, .impro-welcome viewport { background: {ui['bg']}; }
.impro-welcome-title { color: {ui['foreground']}; font-size: 18px; }
.impro-welcome-heading { color: alpha({ui['foreground']}, 0.74); font-size: 13px;
    padding: 0 8px 6px; }
button.impro-welcome-row { background: transparent; background-image: none; border: 0;
    box-shadow: none; text-shadow: none; color: {ui['foreground']}; font-size: 13px;
    min-height: 20px; padding: 5px 8px; transition: none; }
button.impro-welcome-row:hover { background: alpha({ui['overlay']}, 0.045); }
button.impro-welcome-row:active { background: alpha({ui['overlay']}, 0.095); }
button.impro-welcome-row:focus { outline: 1px solid alpha({ui['accent']}, 0.8);
    outline-offset: -1px; }
label.impro-welcome-key, label.impro-welcome-path { color: alpha({ui['foreground']}, 0.74);
    font-size: 12px; }
button.impro-welcome-row.impro-welcome-tight { padding: 2px 8px; }
label.impro-welcome-heading.impro-welcome-tight { padding-bottom: 3px; }
"#;

/// Register the welcome CSS. Call before the first theme is applied (before the window is built).
pub fn init() {
    impro_ui::register_css("app.welcome", css);
}

pub fn css(ui: &UiColors) -> String {
    impro_ui::render_css(CSS, ui)
}

struct Action {
    label: &'static str,
    /// Command-palette label that carries this action's shortcut, if it has one.
    command: &'static str,
    /// Needs the notes feature (and the explorer that hosts it).
    notes: bool,
    run: fn(&MainWindow),
}

const ACTIONS: [Action; 5] = [
    Action {
        label: "Open Folder…",
        command: "File: Open Folder",
        notes: false,
        run: MainWindow::open_folder,
    },
    Action {
        label: "Quick Switcher",
        command: "File: Quick Switcher",
        notes: false,
        run: MainWindow::open_quick_switcher,
    },
    Action {
        label: "Command Palette",
        command: "View: Command Palette",
        notes: false,
        run: MainWindow::open_command_palette,
    },
    Action {
        label: "New Note",
        command: "Notes: New note",
        notes: true,
        run: MainWindow::new_note,
    },
    Action {
        label: "Settings",
        command: "Settings: Open settings",
        notes: false,
        run: |window| window.open_settings(None),
    },
];

fn class(widget: &impl IsA<gtk::Widget>, name: &str) {
    widget.style_context().add_class(name);
}

fn label(text: &str, style: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(text));
    label.set_xalign(0.0);
    class(&label, style);
    label
}

fn row_button() -> gtk::Button {
    let button = gtk::Button::new();
    button.set_relief(gtk::ReliefStyle::None);
    // Keyboard focus shows the ring; a mouse click should not leave one behind.
    button.set_focus_on_click(false);
    class(&button, "impro-welcome-row");
    button
}

fn name_button(button: &gtk::Button, name: &str, description: Option<&str>) {
    if let Some(accessible) = button.accessible() {
        accessible.set_name(name);
        if let Some(description) = description {
            accessible.set_description(description);
        }
    }
}

fn action_row(text: &str, shortcut: Option<&str>) -> gtk::Button {
    let button = row_button();
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    let title = label(text, "impro-welcome-label");
    row.pack_start(&title, true, true, 0);
    if let Some(shortcut) = shortcut {
        row.pack_end(&label(shortcut, "impro-welcome-key"), false, false, 0);
    }
    button.add(&row);
    let spoken = text.trim_end_matches('…');
    match shortcut {
        Some(shortcut) => name_button(&button, &format!("{spoken}, {shortcut}"), None),
        None => name_button(&button, spoken, None),
    }
    button
}

fn recent_row(path: &std::path::Path, home: Option<&std::path::Path>) -> gtk::Button {
    let button = row_button();
    let rows = gtk::Box::new(gtk::Orientation::Vertical, 1);
    let name = launch::folder_name(path);
    let title = label(&name, "impro-welcome-label");
    // An ellipsized label still reports its full text as its natural width; cap it so a
    // long path cannot widen the column (and push the two columns apart).
    title.set_ellipsize(gtk::pango::EllipsizeMode::End);
    title.set_max_width_chars(32);
    let shown = launch::display_path(path, home, cfg!(windows));
    let detail = label(&shown, "impro-welcome-path");
    detail.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
    detail.set_max_width_chars(36);
    rows.pack_start(&title, false, false, 0);
    rows.pack_start(&detail, false, false, 0);
    button.add(&rows);
    button.set_tooltip_text(Some(&impro_core::text::wrappable(&shown)));
    name_button(&button, &name, Some(&shown));
    button
}

/// The application icon, the one the taskbar shows. It is decoded at the first draw, at the size
/// it has on this screen, so it is sharp at every display scale.
fn logo() -> gtk::DrawingArea {
    let area = gtk::DrawingArea::new();
    area.set_size_request(px(LOGO_SIZE), px(LOGO_SIZE));
    area.set_valign(gtk::Align::Center);
    let decoded = RefCell::new((0, None));
    area.connect_draw(move |area, cr| {
        let factor = area.scale_factor();
        let size = px(LOGO_SIZE) * factor;
        let mut decoded = decoded.borrow_mut();
        if decoded.0 != size {
            *decoded = (size, app_icon::at_size(size));
        }
        if let Some(icon) = &decoded.1 {
            cr.scale(1.0 / f64::from(factor), 1.0 / f64::from(factor));
            cr.set_source_pixbuf(icon, 0.0, 0.0);
            let _ = cr.paint();
        }
        glib::Propagation::Proceed
    });
    area
}

struct Inner {
    window: Weak<WindowWidgets>,
    density: Density,
    actions: Vec<(gtk::Button, bool)>,
    recents: gtk::Box,
    list: gtk::Box,
    shown: RefCell<Vec<PathBuf>>,
}

/// Handle to the installed welcome page.
#[derive(Clone)]
pub struct Welcome {
    root: gtk::Widget,
    inner: Rc<Inner>,
}

impl Welcome {
    pub fn widget(&self) -> &gtk::Widget {
        &self.root
    }
    /// The start actions in display order (hidden ones included).
    pub fn action_buttons(&self) -> Vec<gtk::Button> {
        self.inner.actions.iter().map(|(b, _)| b.clone()).collect()
    }
    /// Buttons of the recent-folder rows currently built.
    pub fn recent_buttons(&self) -> Vec<gtk::Button> {
        self.inner
            .list
            .children()
            .into_iter()
            .filter_map(|c| c.downcast().ok())
            .collect()
    }
    /// The "Recent folders" section.
    pub fn recent_section(&self) -> gtk::Widget {
        self.inner.recents.clone().upcast()
    }
    /// Re-read the recent list and feature switches (also done whenever the page maps).
    pub fn refresh(&self) {
        self.inner.refresh();
    }
    /// Force the compact (short pane) or the roomy layout; the page switches by itself
    /// when its height crosses a threshold.
    pub fn set_compact(&self, compact: bool) {
        self.inner.density.apply(compact);
    }
}

impl Inner {
    fn refresh(&self) {
        let Some(window) = self.window.upgrade().map(MainWindow) else {
            return;
        };
        let notes = window.feature_enabled("notes") && window.feature_enabled("explorer");
        for (button, needs_notes) in &self.actions {
            button.set_visible(!needs_notes || notes);
        }
        let recent: Vec<PathBuf> = launch::recent_excluding(&window.root())
            .into_iter()
            .take(MAX_SHOWN)
            .collect();
        self.recents.set_visible(!recent.is_empty());
        if *self.shown.borrow() == recent {
            return;
        }
        for child in self.list.children() {
            self.list.remove(&child);
        }
        let home = impro_core::platform::home_dir();
        for path in &recent {
            let button = recent_row(path, home.as_deref());
            let weak = self.window.clone();
            let path = path.clone();
            button.connect_clicked(move |_| {
                if let Some(window) = weak.upgrade().map(MainWindow) {
                    window.switch_folder(&path);
                }
            });
            self.density.restyle(&button);
            self.list.pack_start(&button, false, false, 0);
        }
        self.list.show_all();
        *self.shown.borrow_mut() = recent;
    }
}

/// The widgets that change between the roomy and the compact layout.
#[derive(Clone)]
struct Density {
    content: gtk::Box,
    /// Restyled one by one: a style class set on an ancestor does not reach the rows,
    /// because style invalidation stops at the custom wrapping container.
    tight: Vec<gtk::Widget>,
    compact: Rc<Cell<bool>>,
}

impl Density {
    fn apply(&self, compact: bool) {
        self.compact.set(compact);
        let (gap, edge) = if compact { (12, 6) } else { (24, 28) };
        self.content.set_spacing(px(gap));
        self.content.set_margin_top(px(edge));
        self.content.set_margin_bottom(px(edge));
        for widget in &self.tight {
            self.restyle(widget);
        }
    }

    /// Give `widget` the style of the current layout (also used for rows built later).
    fn restyle(&self, widget: &impl IsA<gtk::Widget>) {
        let style = widget.style_context();
        if self.compact.get() {
            style.add_class("impro-welcome-tight");
        } else {
            style.remove_class("impro-welcome-tight");
        }
    }
}

/// A titled column: the column, its row container and its heading.
fn column(title: &str) -> (gtk::Box, gtk::Box, gtk::Label) {
    let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
    column.set_size_request(px(COLUMN_WIDTH), -1);
    column.set_valign(gtk::Align::Start);
    let heading = label(title, "impro-welcome-heading");
    column.pack_start(&heading, false, false, 0);
    let list = gtk::Box::new(gtk::Orientation::Vertical, 0);
    column.pack_start(&list, false, false, 0);
    (column, list, heading)
}

fn build(window: &MainWindow) -> Welcome {
    let shortcut = |command: &str| {
        window
            .commands()
            .into_iter()
            .find(|c| c.label == command)
            .and_then(|c| c.hotkey.first().cloned())
    };
    let weak = window.weak();

    let title = label("impro", "impro-welcome-title");
    let header = gtk::Box::new(gtk::Orientation::Horizontal, px(10));
    header.set_margin_start(px(8));
    header.pack_start(&logo(), false, false, 0);
    header.pack_start(&title, false, false, 0);

    let (start, start_list, start_heading) = column("Start");
    let mut actions = Vec::new();
    for action in &ACTIONS {
        let button = action_row(action.label, shortcut(action.command).as_deref());
        let run = action.run;
        let weak = weak.clone();
        button.connect_clicked(move |_| {
            if let Some(window) = weak.upgrade().map(MainWindow) {
                run(&window);
            }
        });
        start_list.pack_start(&button, false, false, 0);
        actions.push((button, action.notes));
    }
    let (recents, list, recents_heading) = column("Recent folders");

    let columns = WrapBox::new(px(COLUMN_GAP), px(28));
    columns.add(&start);
    columns.add(&recents);
    let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
    // Natural width, centered: a lone "Start" column sits in the middle of the page.
    content.set_halign(gtk::Align::Center);
    content.set_valign(gtk::Align::Center);
    content.pack_start(&header, false, false, 0);
    content.pack_start(&columns, false, false, 0);

    let centered = CenteredColumn::new(px(2 * COLUMN_WIDTH + COLUMN_GAP), px(32), 0, 0);
    centered.add(&content);
    let scroller = gtk::ScrolledWindow::new(None::<&gtk::Adjustment>, None::<&gtk::Adjustment>);
    scroller.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    impro_ui::widgets::hide_scrollbars(&scroller);
    scroller.set_shadow_type(gtk::ShadowType::None);
    class(&scroller, "impro-welcome");
    scroller.add(&centered);
    let mut tight: Vec<gtk::Widget> = vec![start_heading.upcast(), recents_heading.upcast()];
    tight.extend(actions.iter().map(|(button, _)| button.clone().upcast()));
    let density = Density {
        content,
        tight,
        compact: Rc::new(Cell::new(false)),
    };
    density.apply(false);
    // Keep the focused row on screen when the page is shorter than its content.
    let vadjustment = scroller.vadjustment();
    for container in [&start, &recents, &start_list, &list] {
        container.set_focus_vadjustment(&vadjustment);
    }
    scroller.show_all();

    // A short pane (a small window with the terminal open) gets tighter spacing so the
    // start actions stay on screen. Hysteresis keeps it from flapping at the boundary.
    let compact = Cell::new(false);
    let adapt = density.clone();
    scroller.connect_size_allocate(move |_, rect| {
        let was = compact.get();
        let now = rect.height()
            < if was {
                px(COMPACT_BELOW + 40)
            } else {
                px(COMPACT_BELOW)
            };
        if now != was {
            compact.set(now);
            let density = adapt.clone();
            // Never restyle in the middle of an allocation pass.
            glib::idle_add_local_once(move || density.apply(now));
        }
    });

    let inner = Rc::new(Inner {
        window: weak,
        density,
        actions,
        recents,
        list,
        shown: RefCell::new(Vec::new()),
    });
    // The map handler owns the page state for as long as the page lives.
    let owner = inner.clone();
    scroller.connect_map(move |_| owner.refresh());
    let observer = Rc::downgrade(&inner);
    launch::connect_recent_changed(move || match observer.upgrade() {
        Some(inner) => {
            inner.refresh();
            true
        }
        None => false,
    });
    inner.refresh();
    Welcome {
        root: scroller.upcast(),
        inner,
    }
}

/// Replace the editor's one-line placeholder with the welcome page.
pub fn install(window: &MainWindow) -> Welcome {
    let welcome = build(window);
    window.editor.set_empty_widget(welcome.widget());
    welcome
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn css_renders_without_placeholders() {
        let theme = impro_core::themes::get_theme(Some("impro-dark"));
        let css = css(&theme.ui);
        assert!(!css.contains("{ui["), "{css}");
        assert!(
            css.contains(&theme.ui["accent"]),
            "the focus line follows the accent"
        );
        assert!(css.contains(&theme.ui["bg"]));
    }
}
