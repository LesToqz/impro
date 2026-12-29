//! The row of tabs above the pages. The row of `GtkNotebook` shows hidden tabs only by going to
//! another page. This one moves without that: with the wheel, with the arrows at its ends, and by
//! itself, so that the tab of the current page is in view.
use gtk::prelude::*;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

/// How far one notch of the wheel moves the tabs.
const NOTCH: i32 = 90;
/// Pointer travel before a press on a tab becomes a drag.
const DRAG: f64 = 8.0;

type MenuAction = dyn Fn(&gtk::Widget, &gdk::EventButton);
type MoveAction = dyn Fn(&gtk::Widget, u32);
/// What the strip asks its owner to do; the pages belong to that one.
pub(crate) struct Actions {
    pub select: Box<dyn Fn(&gtk::Widget)>,
    pub menu: Box<MenuAction>,
    pub move_to: Box<MoveAction>,
}
#[derive(Clone)]
pub(crate) struct TabStrip(Rc<Inner>);
struct Inner {
    widget: gtk::Box,
    scroll: gtk::ScrolledWindow,
    tabs: gtk::Box,
    arrows: [gtk::Button; 2],
    /// Each page with its tab.
    headers: RefCell<Vec<(gtk::Widget, gtk::Widget)>>,
    current: RefCell<Option<gtk::Widget>>,
    /// The widths of the tabs and of the room for them when the current tab was last shown.
    shown: Cell<(i32, i32)>,
    pending: RefCell<Option<glib::SourceId>>,
    drag: RefCell<Option<Drag>>,
    actions: Actions,
}
struct Drag {
    page: gtk::Widget,
    header: gtk::Widget,
    start: f64,
    moving: bool,
    /// The tabs changed places and do not have their new positions yet.
    waiting: bool,
}
impl TabStrip {
    pub fn new(actions: Actions) -> Self {
        let widget = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        widget.style_context().add_class("impro-tabs");
        let scroll = gtk::ScrolledWindow::new(None::<&gtk::Adjustment>, None::<&gtk::Adjustment>);
        scroll.set_policy(gtk::PolicyType::Automatic, gtk::PolicyType::Never);
        scroll.set_shadow_type(gtk::ShadowType::None);
        impro_ui::widgets::hide_scrollbars(&scroll);
        scroll.add_events(gdk::EventMask::SCROLL_MASK | gdk::EventMask::SMOOTH_SCROLL_MASK);
        let tabs = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        scroll.add(&tabs);
        let arrows = [
            ("chevron-left", "Show tabs on the left"),
            ("chevron-right", "Show tabs on the right"),
        ]
        .map(|(glyph, tooltip)| {
            let button = gtk::Button::new();
            let image = impro_ui::glyphs::image(glyph, 16);
            image.show();
            button.add(&image);
            button.style_context().add_class("impro-tab-arrow");
            button.set_relief(gtk::ReliefStyle::None);
            button.set_focus_on_click(false);
            button.set_can_focus(false);
            button.set_tooltip_text(Some(tooltip));
            button.set_no_show_all(true);
            button
        });
        widget.pack_start(&arrows[0], false, false, 0);
        widget.pack_start(&scroll, true, true, 0);
        widget.pack_start(&arrows[1], false, false, 0);
        let this = Self(Rc::new(Inner {
            widget,
            scroll,
            tabs,
            arrows,
            headers: RefCell::default(),
            current: RefCell::default(),
            shown: Cell::default(),
            pending: RefCell::default(),
            drag: RefCell::default(),
            actions,
        }));
        this.connect();
        this
    }
    fn connect(&self) {
        let inner = &self.0;
        for (arrow, step) in inner.arrows.iter().zip([-0.6, 0.6]) {
            let weak = Rc::downgrade(inner);
            arrow.connect_clicked(move |_| {
                if let Some(strip) = weak.upgrade().map(Self) {
                    strip.scroll_by(strip.0.scroll.hadjustment().page_size() * step);
                }
            });
        }
        let weak = Rc::downgrade(inner);
        inner.scroll.connect_scroll_event(move |_, event| {
            let notches = match event.direction() {
                gdk::ScrollDirection::Up | gdk::ScrollDirection::Left => -1.0,
                gdk::ScrollDirection::Down | gdk::ScrollDirection::Right => 1.0,
                _ => event.delta().0 + event.delta().1,
            };
            if let Some(strip) = weak.upgrade().map(Self) {
                strip.scroll_by(notches * f64::from(impro_ui::scale::px(NOTCH)));
            }
            glib::Propagation::Stop
        });
        let bar = inner.scroll.hadjustment();
        let weak = Rc::downgrade(inner);
        bar.connect_value_changed(move |_| {
            if let Some(strip) = weak.upgrade().map(Self) {
                strip.update_arrows();
            }
        });
        let weak = Rc::downgrade(inner);
        bar.connect_changed(move |_| {
            if let Some(strip) = weak.upgrade().map(Self) {
                strip.arrange_soon();
            }
        });
        let weak = Rc::downgrade(inner);
        inner.tabs.connect_size_allocate(move |_, _| {
            if let Some(strip) = weak.upgrade().map(Self) {
                if let Some(drag) = strip.0.drag.borrow_mut().as_mut() {
                    drag.waiting = false;
                }
                strip.arrange_soon();
            }
        });
        let weak = Rc::downgrade(inner);
        inner.widget.connect_destroy(move |_| {
            if let Some(id) = weak.upgrade().and_then(|inner| inner.pending.take()) {
                id.remove();
            }
        });
    }
    pub fn widget(&self) -> &gtk::Box {
        &self.0.widget
    }
    /// The arrows at the left and the right end, shown while not all tabs fit.
    pub fn arrows(&self) -> [gtk::Button; 2] {
        self.0.arrows.clone()
    }
    pub fn scroller(&self) -> gtk::ScrolledWindow {
        self.0.scroll.clone()
    }
    pub fn header(&self, page: &gtk::Widget) -> Option<gtk::Widget> {
        let headers = self.0.headers.borrow();
        let found = headers.iter().find(|(other, _)| other == page);
        found.map(|(_, header)| header.clone())
    }
    /// Add the tab of `page` in front of the tab at `index`, or as the last one.
    pub fn insert(&self, page: &gtk::Widget, header: &gtk::EventBox, index: Option<u32>) {
        let inner = &self.0;
        inner
            .headers
            .borrow_mut()
            .push((page.clone(), header.clone().upcast()));
        inner.tabs.pack_start(header, false, false, 0);
        if let Some(index) = index {
            inner.tabs.reorder_child(header, index as i32);
        }
        let (weak, of) = (Rc::downgrade(inner), page.downgrade());
        header.connect_button_press_event(move |header, event| {
            let (Some(inner), Some(page)) = (weak.upgrade(), of.upgrade()) else {
                return glib::Propagation::Proceed;
            };
            let single = event.event_type() == gdk::EventType::ButtonPress;
            match event.button() {
                1 if single => {
                    inner.drag.replace(Some(Drag {
                        page: page.clone(),
                        header: header.clone().upcast(),
                        start: event.root().0,
                        moving: false,
                        waiting: false,
                    }));
                    (inner.actions.select)(&page);
                    glib::Propagation::Stop
                }
                3 if single => {
                    (inner.actions.menu)(&page, event);
                    glib::Propagation::Stop
                }
                _ => glib::Propagation::Proceed,
            }
        });
        let weak = Rc::downgrade(inner);
        header.connect_motion_notify_event(move |_, event| {
            if let Some(strip) = weak.upgrade().map(Self) {
                strip.drag_to(event.root().0);
            }
            glib::Propagation::Proceed
        });
        let weak = Rc::downgrade(inner);
        header.connect_button_release_event(move |_, _| {
            if let Some(inner) = weak.upgrade() {
                inner.drag.take();
            }
            glib::Propagation::Proceed
        });
    }
    pub fn remove(&self, page: &gtk::Widget) {
        let inner = &self.0;
        let Some(header) = self.header(page) else {
            return;
        };
        inner
            .headers
            .borrow_mut()
            .retain(|(other, _)| other != page);
        if inner.current.borrow().as_ref() == Some(&header) {
            inner.current.take();
        }
        inner.drag.take();
        inner.tabs.remove(&header);
    }
    pub fn reorder(&self, page: &gtk::Widget, index: u32) {
        if let Some(header) = self.header(page) {
            self.0.tabs.reorder_child(&header, index as i32);
        }
    }
    /// Keep the tab of `page` in view from now on, until the tabs are moved by hand.
    pub fn show(&self, page: Option<&gtk::Widget>) {
        let header = page.and_then(|page| self.header(page));
        if *self.0.current.borrow() == header {
            return;
        }
        self.0.current.replace(header);
        self.0.shown.set((0, 0));
        self.arrange_soon();
    }
    /// Move the tabs, by a number of pixels.
    pub fn scroll_by(&self, pixels: f64) {
        let bar = self.0.scroll.hadjustment();
        bar.set_value(bar.value() + pixels);
    }
    /// Once GTK has given the tabs their places, but before it paints them.
    fn arrange_soon(&self) {
        if self.0.pending.borrow().is_some() {
            return;
        }
        let weak = Rc::downgrade(&self.0);
        let priority = glib::Priority::from(115);
        let id = glib::idle_add_local_full(priority, move || {
            if let Some(strip) = weak.upgrade().map(Self) {
                strip.0.pending.take();
                strip.arrange();
            }
            glib::ControlFlow::Break
        });
        self.0.pending.replace(Some(id));
    }
    fn arrange(&self) {
        let inner = &self.0;
        let (wanted, room) = (
            inner.tabs.preferred_width().1,
            inner.widget.allocated_width(),
        );
        // Measured with the room of the arrows: they would come and go for ever otherwise.
        let crowded = room > 1 && wanted > room;
        for arrow in &inner.arrows {
            if arrow.is_visible() != crowded {
                arrow.set_visible(crowded);
            }
        }
        self.update_arrows();
        let bar = inner.scroll.hadjustment();
        let widths = (wanted, bar.page_size() as i32);
        let current = inner.current.borrow().clone();
        if let Some(header) = current.filter(|_| inner.shown.get() != widths) {
            let place = header.allocation();
            // Without a place yet, there is another call when it has one.
            if place.width() > 1 {
                inner.shown.set(widths);
                let left = f64::from(place.x());
                bar.clamp_page(left, left + f64::from(place.width()));
            }
        }
    }
    fn update_arrows(&self) {
        let bar = self.0.scroll.hadjustment();
        let last = bar.upper() - bar.page_size();
        self.0.arrows[0].set_sensitive(bar.value() > bar.lower());
        self.0.arrows[1].set_sensitive(bar.value() < last - 0.5);
    }
    /// Move the pressed tab along with the pointer at `root`, a place on the screen.
    fn drag_to(&self, root: f64) {
        let inner = &self.0;
        let (page, header) = {
            let mut drag = inner.drag.borrow_mut();
            let Some(drag) = drag.as_mut() else {
                return;
            };
            drag.moving |= (root - drag.start).abs() > f64::from(impro_ui::scale::px(1)) * DRAG;
            if !drag.moving || drag.waiting {
                return;
            }
            (drag.page.clone(), drag.header.clone())
        };
        let Some(window) = inner.tabs.window() else {
            return;
        };
        let x = root - f64::from(window.origin().1);
        let tabs = inner.tabs.children();
        let Some(at) = tabs.iter().position(|tab| *tab == header) else {
            return;
        };
        let middle = |tab: &gtk::Widget| {
            let place = tab.allocation();
            f64::from(place.x()) + f64::from(place.width()) / 2.0
        };
        let to = if tabs.get(at + 1).is_some_and(|next| x > middle(next)) {
            at + 1
        } else if at > 0 && x < middle(&tabs[at - 1]) {
            at - 1
        } else {
            return;
        };
        if let Some(drag) = inner.drag.borrow_mut().as_mut() {
            drag.waiting = true;
        }
        inner.shown.set((0, 0));
        (inner.actions.move_to)(&page, to as u32);
    }
}
