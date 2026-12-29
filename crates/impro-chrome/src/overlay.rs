//! Transparent prompt catcher, top-right, bounded notice stack, and the popup of a bar button.
use crate::{prompt_geometry, Prompt};
use gtk::prelude::*;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};
pub const MAX_NOTICES: usize = 5;
pub const NOTICE_PADDING: i32 = 10;
pub const NOTICE_GAP: i32 = 14;
pub const NOTICE_MAX_WIDTH: i32 = 300;
pub const NOTICE_SLIDE: f64 = 350.;
pub const NOTICE_LEVELS: [&str; 4] = ["info", "success", "warning", "error"];
struct NoticeInner {
    widget: gtk::EventBox,
    box_: gtk::Box,
    label: gtk::Label,
    text: String,
    level: String,
    offset: Cell<f64>,
    collapse: Cell<f64>,
    leaving: Cell<bool>,
    timer: RefCell<Option<glib::SourceId>>,
    timeout: Cell<u32>,
}
#[derive(Clone)]
pub struct Notice(Rc<NoticeInner>);
impl std::ops::Deref for Notice {
    type Target = gtk::EventBox;
    fn deref(&self) -> &Self::Target {
        &self.0.widget
    }
}
impl Notice {
    pub fn new(text: &str, level: &str) -> Self {
        let widget = gtk::EventBox::new();
        widget.set_visible_window(false);
        let bx = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        bx.style_context().add_class("impro-notice");
        bx.style_context()
            .add_class(&format!("impro-notice-{level}"));
        let label = gtk::Label::new(Some(&impro_core::text::wrappable(text)));
        label.set_xalign(0.);
        label.set_line_wrap(true);
        label.set_line_wrap_mode(pango::WrapMode::WordChar);
        bx.add(&label);
        widget.add(&bx);
        widget.add_events(gdk::EventMask::ENTER_NOTIFY_MASK | gdk::EventMask::LEAVE_NOTIFY_MASK);
        Self(Rc::new(NoticeInner {
            widget,
            box_: bx,
            label,
            text: text.into(),
            level: level.into(),
            offset: Cell::new(0.),
            collapse: Cell::new(0.),
            leaving: Cell::new(false),
            timer: RefCell::new(None),
            timeout: Cell::new(0),
        }))
    }
    pub fn widget(&self) -> &gtk::EventBox {
        &self.0.widget
    }
    pub fn box_widget(&self) -> gtk::Box {
        self.0.box_.clone()
    }
    pub fn label(&self) -> gtk::Label {
        self.0.label.clone()
    }
    pub fn text(&self) -> String {
        self.0.text.clone()
    }
    pub fn level(&self) -> &str {
        &self.0.level
    }
    pub fn offset(&self) -> f64 {
        self.0.offset.get()
    }
    pub fn collapse(&self) -> f64 {
        self.0.collapse.get()
    }
    pub fn leaving(&self) -> bool {
        self.0.leaving.get()
    }
    pub fn timer_active(&self) -> bool {
        self.0.timer.borrow().is_some()
    }
    pub fn stop_timer(&self) {
        let id = self.0.timer.borrow_mut().take();
        if let Some(id) = id {
            id.remove();
        }
    }
    fn size(&self) -> (i32, i32) {
        let bx = &self.0.box_;
        let (min, natural) = bx.preferred_width();
        let w = min.max(natural.min(NOTICE_MAX_WIDTH));
        (w, bx.preferred_height_for_width(w).1)
    }
}
impl Drop for NoticeInner {
    fn drop(&mut self) {
        if let Some(id) = self.timer.get_mut().take() {
            id.remove();
        }
    }
}
type PromptCallback = Rc<dyn Fn(&Prompt)>;
/// The popup that is open.
struct Popup {
    widget: gtk::Widget,
    anchor: glib::WeakRef<gtk::Widget>,
    /// Had the keyboard before the popup was opened.
    previous: Option<glib::WeakRef<gtk::Widget>>,
    /// Sees every press in the window.
    presses: Option<gtk::GestureMultiPress>,
}
struct Inner {
    widget: gtk::Overlay,
    catcher: gtk::EventBox,
    prompt: RefCell<Option<Prompt>>,
    cached_prompt: RefCell<Option<Prompt>>,
    previous: RefCell<Option<glib::WeakRef<gtk::Widget>>>,
    popup: RefCell<Option<Popup>>,
    popup_hidden: RefCell<Vec<Rc<dyn Fn()>>>,
    notices: RefCell<Vec<Notice>>,
    shown: RefCell<Vec<PromptCallback>>,
    hidden: RefCell<Vec<PromptCallback>>,
}
#[derive(Clone)]
pub struct OverlayHost(Rc<Inner>);
impl std::ops::Deref for OverlayHost {
    type Target = gtk::Overlay;
    fn deref(&self) -> &Self::Target {
        &self.0.widget
    }
}
impl OverlayHost {
    pub fn new(child: Option<&gtk::Widget>) -> Self {
        let widget = gtk::Overlay::new();
        widget.style_context().add_class("impro-overlay-host");
        if let Some(child) = child {
            widget.add(child);
        }
        let catcher = gtk::EventBox::new();
        catcher.set_visible_window(false);
        catcher.style_context().add_class("impro-overlay-catcher");
        let this = Self(Rc::new(Inner {
            widget,
            catcher,
            prompt: RefCell::new(None),
            cached_prompt: RefCell::new(None),
            previous: RefCell::new(None),
            popup: RefCell::new(None),
            popup_hidden: RefCell::new(vec![]),
            notices: RefCell::new(vec![]),
            shown: RefCell::new(vec![]),
            hidden: RefCell::new(vec![]),
        }));
        let weak = Rc::downgrade(&this.0);
        this.0.catcher.connect_button_press_event(move |_, _| {
            if let Some(inner) = weak.upgrade() {
                OverlayHost(inner).hide_prompt();
            }
            glib::Propagation::Stop
        });
        this.0
            .catcher
            .connect_scroll_event(|_, _| glib::Propagation::Stop);
        let weak = Rc::downgrade(&this.0);
        impro_ui::widgets::connect_child_position(&this.0.widget, move |child, rect| {
            weak.upgrade()
                .is_some_and(|inner| OverlayHost(inner).position(child, rect))
        });
        let weak = Rc::downgrade(&this.0);
        this.0.widget.connect_destroy(move |_| {
            if let Some(inner) = weak.upgrade() {
                let host = OverlayHost(inner);
                host.hide_prompt();
                host.hide_popup();
                host.clear_notices();
            }
        });
        this
    }
    pub fn widget(&self) -> &gtk::Overlay {
        &self.0.widget
    }
    pub fn prompt(&self) -> Option<Prompt> {
        self.0.prompt.borrow().clone()
    }
    /// Pre-realise one prompt after the host window has been realised. Its
    /// hidden widget tree is retained across opens; replacing the cache releases
    /// the previous hidden tree. Providers still reload on every open.
    pub fn cache_prompt(&self, prompt: &Prompt) {
        if prompt
            .parent()
            .is_some_and(|parent| parent != *self.widget().upcast_ref::<gtk::Widget>())
        {
            return;
        }
        let old = self.0.cached_prompt.replace(Some(prompt.clone()));
        if let Some(old) = old.filter(|p| p.widget() != prompt.widget() && !p.is_open()) {
            if old.parent().as_ref() == Some(self.widget().upcast_ref()) {
                self.remove(old.widget());
            }
        }
        if prompt.is_open() {
            return;
        }
        prompt.set_no_show_all(true);
        prompt.set_child_visible(false);
        if prompt.parent().is_none() {
            self.add_overlay(prompt.widget());
        }
        prompt.show();
        if self.is_realized() {
            fn realise(widget: &gtk::Widget) {
                widget.realize();
                if let Some(container) = widget.downcast_ref::<gtk::Container>() {
                    for child in container.children() {
                        realise(&child);
                    }
                }
            }
            realise(prompt.widget().upcast_ref());
            // Position uses the active prompt, so use the same geometry here.
            let (x, y, width, max_height) =
                prompt_geometry(self.allocated_width(), self.allocated_height());
            let (min, natural) = prompt.preferred_height_for_width(width);
            let allocation = gdk::Rectangle::new(x, y, width, min.max(natural.min(max_height)));
            prompt.size_allocate(&allocation);
        }
        prompt.hide();
    }

    pub fn show_prompt(&self, prompt: &Prompt) {
        self.hide_popup();
        if self.prompt().is_some_and(|p| p.widget() == prompt.widget()) {
            prompt.focus_input();
            return;
        }
        if self.prompt().is_some() {
            self.dismiss_prompt(false);
        } else {
            let focus = self
                .toplevel()
                .and_then(|w| w.downcast::<gtk::Window>().ok())
                .and_then(|w| GtkWindowExt::focused_widget(&w));
            *self.0.previous.borrow_mut() = focus.map(|w| w.downgrade());
        }
        *self.0.prompt.borrow_mut() = Some(prompt.clone());
        if self.0.catcher.parent().is_none() {
            self.add_overlay(&self.0.catcher);
        }
        self.0.catcher.show();
        if prompt.parent().is_none() {
            self.add_overlay(prompt.widget());
        }
        prompt.set_child_visible(true);
        // A cached prompt was added before the catcher, which would cover it and take its clicks.
        self.reorder_overlay(prompt.widget(), -1);
        for n in self.all_notices() {
            self.reorder_overlay(n.widget(), -1);
        }
        let weak = Rc::downgrade(&self.0);
        let p = prompt.downgrade();
        prompt.set_host_closed(move || {
            if let (Some(inner), Some(p)) = (weak.upgrade(), p.upgrade()) {
                let host = OverlayHost(inner);
                if host
                    .prompt()
                    .is_some_and(|current| current.widget() == p.widget())
                {
                    host.dismiss_prompt(true);
                }
            }
        });
        prompt.prepare();
        prompt.show();
        // The order above is that of drawing; clicks go by the order of the windows.
        let notices = self.all_notices();
        for widget in std::iter::once(prompt.widget().upcast_ref::<gtk::Widget>())
            .chain(notices.iter().map(|n| n.widget().upcast_ref()))
        {
            if let Some(window) = widget.parent_window() {
                window.raise();
            }
        }
        prompt.focus_input();
        let callbacks = self.0.shown.borrow().clone();
        for f in callbacks {
            f(prompt);
        }
    }
    pub fn hide_prompt(&self) {
        if let Some(p) = self.prompt() {
            p.close();
        }
    }
    fn dismiss_prompt(&self, restore: bool) {
        let p = self.0.prompt.borrow_mut().take();
        let Some(p) = p else {
            return;
        };
        p.close();
        let cached = self
            .0
            .cached_prompt
            .borrow()
            .as_ref()
            .is_some_and(|cached| cached.widget() == p.widget());
        if cached {
            p.set_child_visible(false);
            p.hide();
        } else if p.parent().as_ref() == Some(self.widget().upcast_ref()) {
            self.remove(p.widget());
        }
        if restore {
            if self.0.catcher.parent().is_some() {
                self.remove(&self.0.catcher);
            }
            let previous = self
                .0
                .previous
                .borrow_mut()
                .take()
                .and_then(|w| w.upgrade());
            if let Some(w) = previous {
                if w.toplevel() == self.toplevel() && w.is_mapped() && w.is_sensitive() {
                    if let Some(e) = w.downcast_ref::<gtk::Entry>() {
                        e.grab_focus_without_selecting();
                    } else {
                        w.grab_focus();
                    }
                }
            }
        }
        let callbacks = self.0.hidden.borrow().clone();
        for f in callbacks {
            f(&p);
        }
    }
    pub fn connect_prompt_shown(&self, callback: impl Fn(&Prompt) + 'static) {
        self.0.shown.borrow_mut().push(Rc::new(callback));
    }
    pub fn connect_prompt_hidden(&self, callback: impl Fn(&Prompt) + 'static) {
        self.0.hidden.borrow_mut().push(Rc::new(callback));
    }
    /// The popup that is open.
    pub fn popup(&self) -> Option<gtk::Widget> {
        self.0.popup.borrow().as_ref().map(|p| p.widget.clone())
    }
    /// Open `popup` at the top of the content, its right edge under that of `anchor`, a button of
    /// the bar above. It stays while the person works in it, and until `hide_popup`: a press anywhere
    /// else in the window calls that too, and still does what it would have done. A press on
    /// `anchor` is left to the button. The keyboard stays where it is.
    pub fn show_popup(&self, popup: &impl IsA<gtk::Widget>, anchor: &impl IsA<gtk::Widget>) {
        self.hide_prompt();
        self.hide_popup();
        let popup = popup.upcast_ref::<gtk::Widget>();
        let window = self
            .toplevel()
            .and_then(|w| w.downcast::<gtk::Window>().ok());
        let presses = window.as_ref().map(|window| {
            let presses = gtk::GestureMultiPress::new(window);
            presses.set_propagation_phase(gtk::PropagationPhase::Capture);
            presses.set_button(0);
            let weak = Rc::downgrade(&self.0);
            presses.connect_pressed(move |_, _, x, y| {
                if let Some(inner) = weak.upgrade() {
                    OverlayHost(inner).pressed(x, y);
                }
            });
            presses
        });
        *self.0.popup.borrow_mut() = Some(Popup {
            widget: popup.clone(),
            anchor: anchor.upcast_ref::<gtk::Widget>().downgrade(),
            previous: window
                .and_then(|w| GtkWindowExt::focused_widget(&w))
                .map(|w| w.downgrade()),
            presses,
        });
        self.add_overlay(popup);
        for n in self.all_notices() {
            self.reorder_overlay(n.widget(), -1);
        }
        raise_above_native(popup);
        popup.show();
    }
    /// Close the popup; false when none was open.
    pub fn hide_popup(&self) -> bool {
        let Some(popup) = self.0.popup.borrow_mut().take() else {
            return false;
        };
        let focused = popup
            .widget
            .toplevel()
            .and_then(|w| w.downcast::<gtk::Window>().ok())
            .and_then(|w| GtkWindowExt::focused_widget(&w))
            .is_some_and(|w| w == popup.widget || w.is_ancestor(&popup.widget));
        if popup.widget.parent().as_ref() == Some(self.widget().upcast_ref()) {
            self.remove(&popup.widget);
        }
        if focused {
            let previous = popup.previous.and_then(|w| w.upgrade());
            if let Some(w) = previous.filter(|w| w.is_mapped() && w.is_sensitive()) {
                w.grab_focus();
            }
        }
        // This may run in a handler of the gesture itself.
        glib::idle_add_local_once(move || drop(popup.presses));
        let callbacks = self.0.popup_hidden.borrow().clone();
        for f in callbacks {
            f();
        }
        true
    }
    pub fn connect_popup_hidden(&self, callback: impl Fn() + 'static) {
        self.0.popup_hidden.borrow_mut().push(Rc::new(callback));
    }
    /// A press at a point of the window.
    fn pressed(&self, x: f64, y: f64) {
        let inside = |widget: &gtk::Widget| {
            let origin = widget
                .toplevel()
                .and_then(|window| widget.translate_coordinates(&window, 0, 0));
            origin.is_some_and(|(left, top)| {
                let (x, y) = (x - f64::from(left), y - f64::from(top));
                (0.0..f64::from(widget.allocated_width())).contains(&x)
                    && (0.0..f64::from(widget.allocated_height())).contains(&y)
            })
        };
        let elsewhere = self.0.popup.borrow().as_ref().is_some_and(|popup| {
            !inside(&popup.widget) && !popup.anchor.upgrade().is_some_and(|w| inside(&w))
        });
        if elsewhere {
            self.hide_popup();
        }
    }
    fn all_notices(&self) -> Vec<Notice> {
        self.0.notices.borrow().clone()
    }
    pub fn notices(&self) -> Vec<Notice> {
        self.all_notices()
            .into_iter()
            .filter(|n| !n.leaving())
            .collect()
    }
    /// Show a notice with the shared default hold duration.
    pub fn notify_default(&self, text: &str, level: &str) -> Result<Notice, String> {
        self.notify(
            text,
            impro_ui::motion::DURATIONS["notice_autohide"] as i32,
            level,
        )
    }
    /// Show a notice; zero timeout stays until dismissed. Invalid inputs are errors.
    pub fn notify(&self, text: &str, timeout: i32, level: &str) -> Result<Notice, String> {
        if !NOTICE_LEVELS.contains(&level) {
            return Err(format!("unknown notice level {}", quoted(level)));
        }
        if timeout < 0 {
            return Err("timeout must be nonnegative".into());
        }
        let notice = Notice::new(text, level);
        notice.0.timeout.set(timeout as u32);
        let weak = Rc::downgrade(&self.0);
        let n = Rc::downgrade(&notice.0);
        notice.connect_button_press_event(move |_, _| {
            if let (Some(inner), Some(n)) = (weak.upgrade(), n.upgrade()) {
                OverlayHost(inner).dismiss(&Notice(n));
            }
            glib::Propagation::Stop
        });
        let n = Rc::downgrade(&notice.0);
        notice.connect_enter_notify_event(move |_, e| {
            if e.detail() != gdk::NotifyType::Inferior {
                if let Some(n) = n.upgrade() {
                    Notice(n).stop_timer();
                }
            }
            glib::Propagation::Proceed
        });
        let weak = Rc::downgrade(&self.0);
        let n = Rc::downgrade(&notice.0);
        notice.connect_leave_notify_event(move |_, e| {
            if e.detail() != gdk::NotifyType::Inferior {
                if let (Some(inner), Some(n)) = (weak.upgrade(), n.upgrade()) {
                    let timeout = n.timeout.get();
                    if timeout > 0 {
                        OverlayHost(inner).start_timer(
                            &Notice(n),
                            timeout.min(impro_ui::motion::DURATIONS["notice_hover_grace"]),
                        );
                    }
                }
            }
            glib::Propagation::Proceed
        });
        self.0.notices.borrow_mut().push(notice.clone());
        self.add_overlay(notice.widget());
        notice.show_all();
        let visible = self.notices();
        for old in visible
            .iter()
            .take(visible.len().saturating_sub(MAX_NOTICES))
        {
            self.dismiss(old);
        }
        self.start_timer(&notice, timeout as u32);
        notice.0.offset.set(NOTICE_SLIDE);
        let weak = Rc::downgrade(&self.0);
        let n = Rc::downgrade(&notice.0);
        impro_ui::motion::animate(
            notice.widget(),
            "notice_enter",
            move |p| {
                if let (Some(inner), Some(n)) = (weak.upgrade(), n.upgrade()) {
                    n.offset.set(NOTICE_SLIDE * (1. - p));
                    inner.widget.queue_allocate();
                }
            },
            impro_ui::motion::AnimateOptions {
                easing: impro_ui::motion::easing("ease_in_out").expect("built-in curve"),
                key: impro_ui::motion::MotionKey::unique(),
                ..Default::default()
            },
        );
        Ok(notice)
    }
    pub fn dismiss(&self, notice: &Notice) {
        if notice.leaving()
            || !self
                .all_notices()
                .iter()
                .any(|n| Rc::ptr_eq(&n.0, &notice.0))
        {
            return;
        }
        notice.0.leaving.set(true);
        notice.stop_timer();
        let weak = Rc::downgrade(&self.0);
        let done = weak.clone();
        let n = Rc::downgrade(&notice.0);
        let done_n = n.clone();
        impro_ui::motion::animate(
            notice.widget(),
            "notice_exit",
            move |p| {
                if let (Some(inner), Some(n)) = (weak.upgrade(), n.upgrade()) {
                    n.collapse.set(p);
                    n.widget.set_opacity((1. - p).max(0.));
                    inner.widget.queue_allocate();
                }
            },
            impro_ui::motion::AnimateOptions {
                easing: impro_ui::motion::easing("ease_in_out").expect("built-in curve"),
                key: impro_ui::motion::MotionKey::unique(),
                on_done: Some(Box::new(move || {
                    if let (Some(inner), Some(n)) = (done.upgrade(), done_n.upgrade()) {
                        OverlayHost(inner).remove_notice(&Notice(n));
                    }
                })),
                ..Default::default()
            },
        );
    }
    fn remove_notice(&self, notice: &Notice) {
        notice.stop_timer();
        self.0
            .notices
            .borrow_mut()
            .retain(|n| !Rc::ptr_eq(&n.0, &notice.0));
        if notice.parent().is_some() {
            self.remove(notice.widget());
        }
        self.queue_allocate();
    }
    pub fn clear_notices(&self) {
        for n in self.all_notices() {
            self.remove_notice(&n);
        }
    }
    fn start_timer(&self, notice: &Notice, delay: u32) {
        notice.stop_timer();
        if delay == 0 || notice.leaving() {
            return;
        }
        let weak = Rc::downgrade(&self.0);
        let n = Rc::downgrade(&notice.0);
        let id = glib::timeout_add_local_once(Duration::from_millis(delay as u64), move || {
            if let (Some(inner), Some(n)) = (weak.upgrade(), n.upgrade()) {
                n.timer.borrow_mut().take();
                OverlayHost(inner).dismiss(&Notice(n));
            }
        });
        *notice.0.timer.borrow_mut() = Some(id);
    }
    fn position(&self, child: &gtk::Widget, rect: &mut gdk::Rectangle) -> bool {
        let (width, height) = (self.allocated_width(), self.allocated_height());
        if child == self.0.catcher.upcast_ref::<gtk::Widget>() {
            *rect = gdk::Rectangle::new(0, 0, width, height);
            return true;
        }
        if self
            .prompt()
            .is_some_and(|p| p.widget().upcast_ref::<gtk::Widget>() == child)
        {
            let (x, y, w, max_h) = prompt_geometry(width, height);
            let (min, natural) = child.preferred_height_for_width(w);
            *rect = gdk::Rectangle::new(x, y, w, min.max(natural.min(max_h)));
            return true;
        }
        let anchor = self
            .0
            .popup
            .borrow()
            .as_ref()
            .filter(|popup| popup.widget == *child)
            .map(|popup| popup.anchor.upgrade());
        if let Some(anchor) = anchor {
            let right = anchor
                .and_then(|w| w.translate_coordinates(self.widget(), w.allocated_width(), 0))
                .map_or(width, |(x, _)| x);
            let (min, natural) = child.preferred_width();
            let w = natural.min(width).max(min);
            let h = child.preferred_height_for_width(w).1;
            *rect = gdk::Rectangle::new((right - w).max(0), 0, w, h);
            return true;
        }
        let mut y = NOTICE_PADDING as f64;
        let mut index = 0;
        loop {
            let n = self.0.notices.borrow().get(index).cloned();
            let Some(n) = n else {
                break;
            };
            index += 1;
            let (w, h) = n.size();
            if n.widget().upcast_ref::<gtk::Widget>() == child {
                *rect = gdk::Rectangle::new(
                    (width - NOTICE_PADDING - w) + (n.offset().round() as i32),
                    y.round() as i32,
                    w,
                    h,
                );
                return true;
            }
            y += (h + NOTICE_GAP) as f64 * (1. - n.collapse());
        }
        false
    }
}
/// On Windows the Git pages are native child windows, which cover whatever GTK draws in the main
/// window and take its clicks. A native window of its own, on top of theirs, spares a popup that.
fn raise_above_native(popup: &gtk::Widget) {
    #[cfg(windows)]
    if let Some(window) = popup.parent_window() {
        window.ensure_native();
        // GDK activates a window that accepts the focus instead of raising it, which leaves a child
        // window where it was made: at the bottom.
        window.set_accept_focus(false);
        window.raise();
        window.set_accept_focus(true);
    }
    #[cfg(not(windows))]
    let _ = popup;
}

pub fn css(ui: &impro_core::themes::UiColors) -> String {
    impro_ui::render_css(include_str!("overlay.css"), ui)
}

fn quoted(text: &str) -> String {
    let quote = if text.contains('\'') && !text.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::new();
    out.push(quote);
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}
