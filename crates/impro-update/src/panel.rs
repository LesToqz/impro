//! The popup of the update icon: a look for a newer version when none is known, then that version and
//! the way to it, one text and one button for each step of the updater. The updater goes on while
//! the popup is closed.
use crate::{
    platform::open_page,
    release::RELEASE_PAGE,
    updater::{Step, Updater},
    view::{describe, Action, View},
};
use gtk::{atk::prelude::*, prelude::*};
use impro_ui::{glyphs, scale::px};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};

/// Of the popup, at 100 percent.
pub const WIDTH: i32 = 360;
const MARGIN: i32 = 12;
/// Lines of text the popup has room for: its height does not change from step to step.
const LINES: i32 = 3;
/// The second half of a double-click on "Update now" is not a click on "Cancel".
const DOUBLE_CLICK: Duration = Duration::from_millis(500);

pub fn init() {
    impro_ui::register_css("update", css);
}

pub fn css(ui: &impro_core::themes::UiColors) -> String {
    impro_ui::render_css(include_str!("update.css"), ui)
}

/// Opens an address; false when that did not work.
type PageOpener = Rc<dyn Fn(&str) -> bool>;

struct Parts {
    updater: Rc<Updater>,
    widget: gtk::EventBox,
    heading: gtk::Label,
    text: gtk::Label,
    version: gtk::Label,
    progress: gtk::ProgressBar,
    close: gtk::Button,
    news: gtk::Button,
    action: gtk::Button,
    /// What is shown, and since when its button does what it does.
    view: RefCell<Option<View>>,
    since: Cell<Instant>,
    /// The native handle of the window, for the installer to open in front of.
    parent: Box<dyn Fn() -> isize>,
    pages: RefCell<PageOpener>,
    on_close: RefCell<Option<Rc<dyn Fn()>>>,
}

#[derive(Clone)]
pub struct UpdatePanel(Rc<Parts>);

fn class<W: IsA<gtk::Widget>>(widget: W, name: &str) -> W {
    widget.style_context().add_class(name);
    widget
}

fn label(name: &str) -> gtk::Label {
    let label = class(gtk::Label::new(None), name);
    label.set_xalign(0.0);
    label.set_yalign(0.0);
    label
}

fn button(text: &str) -> gtk::Button {
    let button = gtk::Button::with_label(text);
    button.set_relief(gtk::ReliefStyle::None);
    button.set_focus_on_click(false);
    button
}

impl UpdatePanel {
    /// `parent` gives the native handle of the window the popup is in, 0 for none.
    pub fn new(updater: Rc<Updater>, parent: impl Fn() -> isize + 'static) -> Self {
        // With a window of its own, so that nothing below the popup gets its clicks.
        let widget = class(gtk::EventBox::new(), "impro-update");
        widget.set_size_request(px(WIDTH), -1);
        let heading = label("impro-update-heading");
        heading.set_ellipsize(pango::EllipsizeMode::End);
        heading.set_valign(gtk::Align::Center);
        let close = class(gtk::Button::new(), "impro-icon-button");
        close.set_relief(gtk::ReliefStyle::None);
        close.set_focus_on_click(false);
        close.add(&glyphs::image("close", 16));
        close.set_tooltip_text(Some("Close"));
        if let Some(accessible) = close.accessible() {
            accessible.set_name("Close");
        }
        let top = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        top.pack_start(&heading, true, true, 0);
        top.pack_end(&close, false, false, 0);
        // The cross stands as far from the right edge as the text from the left one.
        top.set_margin_top(px(6));
        top.set_margin_start(px(MARGIN));
        top.set_margin_end(px(MARGIN - 4));

        let text = label("impro-update-text");
        text.set_line_wrap(true);
        text.set_line_wrap_mode(pango::WrapMode::WordChar);
        // The popup has the width it asks for, however long a line is.
        text.set_width_chars(1);
        text.set_max_width_chars(1);
        let version = label("impro-update-version");
        let progress = gtk::ProgressBar::new();
        progress.set_margin_top(px(8));
        let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
        body.pack_start(&text, false, false, 0);
        body.pack_start(&version, false, false, 0);
        body.pack_start(&progress, false, false, 0);
        body.set_margin_top(px(4));
        body.set_margin_bottom(px(MARGIN));
        body.set_margin_start(px(MARGIN));
        body.set_margin_end(px(MARGIN));
        // Room for the longest text, measured in the font the theme gives it.
        body.connect_style_updated({
            let text = text.downgrade();
            move |body| {
                if let Some(text) = text.upgrade() {
                    let line = text.create_pango_layout(Some("X")).pixel_size().1;
                    body.set_size_request(-1, LINES * line);
                }
            }
        });

        let news = button("What's new");
        news.set_tooltip_text(Some(
            "Open the newest version's page on GitHub in the browser",
        ));
        let icon = glyphs::image("share", 14);
        icon.set_margin_end(px(6));
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        row.set_halign(gtk::Align::Center);
        if let Some(words) = news.child() {
            news.remove(&words);
            row.pack_start(&icon, false, false, 0);
            row.pack_start(&words, false, false, 0);
        }
        news.add(&row);
        let action = class(button(""), "impro-update-action");
        let buttons = class(
            gtk::Box::new(gtk::Orientation::Horizontal, 0),
            "impro-update-buttons",
        );
        buttons.set_homogeneous(true);
        buttons.pack_start(&news, true, true, 0);
        buttons.pack_start(&action, true, true, 0);

        let all = gtk::Box::new(gtk::Orientation::Vertical, 0);
        all.pack_start(&top, false, false, 0);
        all.pack_start(&body, true, true, 0);
        all.pack_start(&buttons, false, false, 0);
        widget.add(&all);
        all.show_all();
        for optional in [
            version.upcast_ref::<gtk::Widget>(),
            progress.upcast_ref(),
            news.upcast_ref(),
        ] {
            optional.set_no_show_all(true);
        }

        let this = Self(Rc::new(Parts {
            updater,
            widget,
            heading,
            text,
            version,
            progress,
            close,
            news,
            action,
            view: RefCell::new(None),
            since: Cell::new(Instant::now()),
            parent: Box::new(parent),
            pages: RefCell::new(Rc::new(|url: &str| open_page(url, None))),
            on_close: RefCell::new(None),
        }));
        let weak = Rc::downgrade(&this.0);
        this.0.close.connect_clicked(move |_| {
            if let Some(parts) = weak.upgrade() {
                Self(parts).close();
            }
        });
        let weak = Rc::downgrade(&this.0);
        this.0.news.connect_clicked(move |_| {
            if let Some(parts) = weak.upgrade() {
                Self(parts).open_release_page();
            }
        });
        let weak = Rc::downgrade(&this.0);
        this.0.action.connect_clicked(move |_| {
            if let Some(parts) = weak.upgrade() {
                Self(parts).act();
            }
        });
        this
    }

    pub fn widget(&self) -> &gtk::EventBox {
        &self.0.widget
    }
    pub fn heading(&self) -> gtk::Label {
        self.0.heading.clone()
    }
    pub fn text(&self) -> gtk::Label {
        self.0.text.clone()
    }
    pub fn version(&self) -> gtk::Label {
        self.0.version.clone()
    }
    pub fn progress(&self) -> gtk::ProgressBar {
        self.0.progress.clone()
    }
    pub fn close_button(&self) -> gtk::Button {
        self.0.close.clone()
    }
    pub fn news_button(&self) -> gtk::Button {
        self.0.news.clone()
    }
    pub fn action_button(&self) -> gtk::Button {
        self.0.action.clone()
    }

    /// Whether a download under way is what it showed last.
    pub fn shows_download(&self) -> bool {
        let view = self.0.view.borrow();
        view.as_ref()
            .is_some_and(|view| view.action == Action::Cancel)
    }

    /// Called when the popup wants to be closed.
    pub fn connect_close(&self, f: impl Fn() + 'static) {
        *self.0.on_close.borrow_mut() = Some(Rc::new(f));
    }

    /// Open pages with `f` and not in the browser. For tests.
    #[doc(hidden)]
    pub fn set_page_opener(&self, f: impl Fn(&str) -> bool + 'static) {
        *self.0.pages.borrow_mut() = Rc::new(f);
    }

    /// The popup is about to be shown: look for a newer version unless one is known.
    pub fn prepare(&self) {
        if self.0.updater.offered().is_none() {
            self.0.updater.check_now();
        }
        // Anew, also when nothing has changed: see `open_release_page`.
        self.0.view.replace(None);
        self.refresh();
    }

    /// Give the keyboard to the main button, or to the one beside it while that has nothing to do.
    pub fn grab_focus(&self) {
        let parts = &self.0;
        let target = [&parts.action, &parts.news, &parts.close]
            .into_iter()
            .find(|button| button.is_sensitive() && button.get_visible());
        if let Some(button) = target {
            button.grab_focus();
        }
    }

    /// Show where the updater is. Closes the popup when there is nothing left to say, which
    /// happens when the version it offered was taken back.
    pub fn refresh(&self) {
        let parts = &self.0;
        let updater = &parts.updater;
        let offered = updater.offered();
        let view = describe(
            &updater.step(),
            offered.as_deref(),
            updater.version(),
            updater.installs(),
        );
        if *parts.view.borrow() == view {
            return;
        }
        let Some(view) = view else {
            return self.close();
        };
        let before = parts.view.replace(Some(view.clone()));
        if before.map(|view| view.action) != Some(view.action) {
            parts.since.set(Instant::now());
        }
        parts.heading.set_text(&view.heading);
        parts.text.set_text(&view.text);
        let context = parts.text.style_context();
        if view.problem {
            context.add_class("impro-update-problem");
        } else {
            context.remove_class("impro-update-problem");
        }
        parts.version.set_text(&view.version);
        parts.version.set_visible(!view.version.is_empty());
        parts.progress.set_fraction(view.progress.unwrap_or(0.0));
        parts.progress.set_visible(view.progress.is_some());
        parts.action.set_label(view.button);
        // The way on stands out, the way out does not.
        let context = parts.action.style_context();
        if matches!(view.action, Action::Cancel | Action::Close) {
            context.remove_class("impro-update-action");
        } else {
            context.add_class("impro-update-action");
        }
        // Where the main button opens the release's page, one is enough.
        parts.news.set_visible(view.action != Action::OpenPage);
        let waits = view.action == Action::Wait;
        let focused = parts.action.has_focus();
        parts.action.set_sensitive(!waits);
        if waits && focused {
            self.grab_focus(); // someone who came by keyboard stays in the popup
        }
        if let Some(accessible) = parts.widget.accessible() {
            accessible.set_name(&view.heading);
            accessible.set_description(format!("{} {}", view.text, view.version).trim());
        }
    }

    fn close(&self) {
        let close = self.0.on_close.borrow().clone();
        if let Some(close) = close {
            close();
        }
    }

    fn open_release_page(&self) {
        let open = self.0.pages.borrow().clone();
        if !open(RELEASE_PAGE) {
            let text = &self.0.text;
            text.set_text(&format!(
                "The browser could not be opened. The page is {RELEASE_PAGE}"
            ));
            text.style_context().add_class("impro-update-problem");
        }
    }

    fn act(&self) {
        let parts = &self.0;
        let action = parts.view.borrow().as_ref().map(|view| view.action);
        match action {
            None | Some(Action::Wait) => {}
            Some(Action::Check) => parts.updater.check_now(),
            Some(Action::Download) => parts.updater.download(),
            Some(Action::Cancel) => {
                if parts.since.get().elapsed() > DOUBLE_CLICK {
                    parts.updater.cancel_download();
                }
            }
            Some(Action::StartInstaller) => parts.updater.start_installer((parts.parent)()),
            Some(Action::OpenPage) => self.open_release_page(),
            Some(Action::Close) => self.close(),
        }
        self.refresh();
    }
}

/// How a download that went on behind the closed popup has ended, when `step` says so.
pub fn news_of(step: &Step) -> Option<String> {
    match step {
        Step::Ready { .. } | Step::Failed(_) => {
            describe(step, None, "", true).map(|view| view.heading)
        }
        _ => None,
    }
}
