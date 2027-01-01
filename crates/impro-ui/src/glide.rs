//! Scrolling that glides: the wheel moves a goal, and the view follows it in step with the screen
//! (see [`crate::refresh`]).
//!
//! GTK jumps by the whole distance of a notch at once. The eye loses its place each time, and a
//! turning wheel looks like a row of jumps.
use crate::{
    motion,
    refresh::{Beat, Refresh},
};
use gtk::prelude::*;
use std::{
    cell::{Cell, OnceCell, RefCell},
    rc::Rc,
};

/// How hard the view is pulled to its goal, per second. After a notch of the wheel nine tenths of
/// the way are done in 0.12 s, and the notches of a turning wheel melt into one movement.
const WHEEL: f64 = 35.0;
/// Fingers on a touchpad move smoothly by themselves. This only evens out that their steps and the
/// refreshes of the screen do not fall together. The view is 8 ms behind the fingers.
const FINGERS: f64 = 120.0;
/// For so many seconds after a step of the fingers a whole notch is one of their steps too.
const TOUCH: f64 = 0.15;

/// Something that is pulled to its goal and never swings past it (a critically damped spring).
#[derive(Clone, Copy, Debug, Default)]
struct Spring {
    goal: f64,
    place: f64,
    speed: f64,
    pull: f64,
}
impl Spring {
    fn resting(place: f64) -> Self {
        Self {
            goal: place,
            place,
            speed: 0.0,
            pull: WHEEL,
        }
    }
    /// The goal moves on by `by`.
    fn push(&mut self, by: f64, pull: f64) {
        if (self.goal - self.place) * by < 0.0 {
            // Back at once, not after the rest of the way.
            self.goal = self.place;
            self.speed = 0.0;
        }
        self.goal += by;
        self.pull = pull;
    }
    fn advance(&mut self, seconds: f64) {
        let away = self.place - self.goal;
        // Faster than this, or away from the goal, it would swing.
        let fastest = self.pull * away.abs();
        let speed = if self.speed * away < 0.0 {
            self.speed.clamp(-fastest, fastest)
        } else {
            0.0
        };
        let push = speed + self.pull * away;
        let fade = (-self.pull * seconds).exp();
        self.place = self.goal + (away + push * seconds) * fade;
        self.speed = (speed - self.pull * push * seconds) * fade;
    }
    fn arrived(&self) -> bool {
        (self.place - self.goal).abs() < 0.5
    }
    /// The same movement, elsewhere.
    fn shift(&mut self, by: f64) {
        self.goal += by;
        self.place += by;
    }
}

#[derive(Default)]
struct Axis {
    spring: Cell<Spring>,
    moving: Cell<bool>,
    /// How far the hand went since the last step, and how hard that pulls.
    push: Cell<(f64, f64)>,
}
/// Run `change`, which puts a widget into a container on a text that may be scrolling, or takes one
/// out that is not seen. GTK takes all of the container for changed then. It is not, and a new
/// widget is painted once it has its place. Without this the whole text would be painted again for
/// each widget near it.
pub fn quietly<T>(change: impl FnOnce() -> T) -> T {
    #[cfg(windows)]
    return crate::layer::quietly(change);
    #[cfg(not(windows))]
    change()
}

/// Makes the wheel and the touchpad glide in a scrolled window. The window keeps it alive.
#[derive(Clone)]
pub struct Glide(Rc<Inner>);
struct Inner {
    scroller: glib::WeakRef<gtk::ScrolledWindow>,
    line: Box<dyn Fn() -> f64>,
    by_hand: RefCell<Vec<Rc<dyn Fn()>>>,
    vertical: Axis,
    horizontal: Axis,
    beat: OnceCell<Beat>,
    /// Shows a text view while it moves.
    #[cfg(windows)]
    layer: OnceCell<crate::layer::Layer>,
    /// The refresh that the last step was for.
    last: Cell<Option<f64>>,
    /// The adjustments get their values from here just now.
    own: Cell<bool>,
    /// Where the text of a text view begins, as seen from the view.
    origin: Cell<Option<i32>>,
    /// When fingers were last seen on a touchpad.
    touched: Cell<f64>,
}
impl Glide {
    /// Put `child` into `scroller`, and make it glide there. `line` is the height of a line in
    /// pixels: a notch scrolls as many lines as it does in other programs.
    pub fn add(
        scroller: &gtk::ScrolledWindow,
        child: &impl IsA<gtk::Widget>,
        line: impl Fn() -> f64 + 'static,
    ) -> Self {
        // Before the child is there, see `changed`.
        let glide = Self::new(scroller, line);
        #[cfg(windows)]
        if let Some(view) = child.dynamic_cast_ref::<gtk::TextView>() {
            let _ = glide.0.layer.set(crate::layer::Layer::add(scroller, view));
            return glide;
        }
        scroller.add(child);
        glide
    }
    fn new(scroller: &gtk::ScrolledWindow, line: impl Fn() -> f64 + 'static) -> Self {
        let inner = Rc::new(Inner {
            scroller: scroller.downgrade(),
            line: Box::new(line),
            by_hand: RefCell::new(Vec::new()),
            vertical: Axis::default(),
            horizontal: Axis::default(),
            beat: OnceCell::new(),
            #[cfg(windows)]
            layer: OnceCell::new(),
            last: Cell::new(None),
            own: Cell::new(false),
            origin: Cell::new(None),
            touched: Cell::new(f64::MIN),
        });
        let weak = Rc::downgrade(&inner);
        let beat = Beat::new(scroller, move |refresh| {
            weak.upgrade().is_some_and(|glide| glide.beat_of(refresh))
        });
        let _ = inner.beat.set(beat);
        for adjustment in [scroller.vadjustment(), scroller.hadjustment()] {
            let weak = Rc::downgrade(&inner);
            adjustment.connect_value_changed(move |_| {
                if let Some(glide) = weak.upgrade() {
                    glide.changed();
                }
            });
        }
        let glide = inner.clone();
        scroller.connect_scroll_event(move |_, event| glide.turned(event, None));
        for bar in [scroller.vscrollbar(), scroller.hscrollbar()] {
            let Some(bar) = bar.and_then(|bar| bar.downcast::<gtk::Scrollbar>().ok()) else {
                continue;
            };
            let weak = Rc::downgrade(&inner);
            let along = bar.orientation();
            bar.connect_scroll_event(move |_, event| match weak.upgrade() {
                Some(glide) => glide.turned(event, Some(along)),
                None => glib::Propagation::Proceed,
            });
        }
        Self(inner)
    }
    /// Call `f` whenever a person scrolls here, before the view moves.
    pub fn connect_by_hand(&self, f: impl Fn() + 'static) {
        self.0.by_hand.borrow_mut().push(Rc::new(f));
    }
    /// The wheel was turned over something else, like what lies over the content. `Proceed` leaves
    /// it to the caller.
    pub fn turn(&self, event: &gdk::EventScroll) -> glib::Propagation {
        self.0.turned(event, None)
    }
    pub fn moving(&self) -> bool {
        self.0.beat().running()
    }
    /// Stay here.
    pub fn stop(&self) {
        self.0.stop();
    }
}
impl Inner {
    fn beat(&self) -> &Beat {
        self.beat.get().expect("made with the glide")
    }
    fn stop(&self) {
        self.beat().stop();
        for axis in [&self.vertical, &self.horizontal] {
            axis.moving.set(false);
            axis.push.take();
        }
    }
    /// The wheel was turned, or fingers moved on a touchpad, over the content or along a scrollbar.
    fn turned(&self, event: &gdk::EventScroll, bar: Option<gtk::Orientation>) -> glib::Propagation {
        let Some(scroller) = self.scroller.upgrade() else {
            return glib::Propagation::Proceed;
        };
        let listeners = self.by_hand.borrow().clone();
        listeners.iter().for_each(|f| f());
        let (x, y) = match event.direction() {
            gdk::ScrollDirection::Up => (0.0, -1.0),
            gdk::ScrollDirection::Down => (0.0, 1.0),
            gdk::ScrollDirection::Left => (-1.0, 0.0),
            gdk::ScrollDirection::Right => (1.0, 0.0),
            _ => event.delta(),
        };
        // GTK follows the fingers here and lets the content coast after they are gone. On Windows
        // the system does that, and a touchpad cannot be told from a wheel.
        if cfg!(not(windows)) && from_touchpad(event) {
            return glib::Propagation::Proceed;
        }
        let shift = event.state().contains(gdk::ModifierType::SHIFT_MASK);
        let some = |one: f64, other: f64| if one != 0.0 { one } else { other };
        let (x, y) = match bar {
            Some(gtk::Orientation::Vertical) => (0.0, some(y, x)),
            Some(_) => (some(x, y), 0.0),
            None if shift => (y, x),
            None => (x, y),
        };
        let now = glib::monotonic_time() as f64 / 1e6;
        if [x, y].iter().any(|by| (by - by.round()).abs() > 1e-3) {
            self.touched.set(now);
        }
        let pull = if now - self.touched.get() < TOUCH {
            FINGERS
        } else {
            WHEEL
        };
        let mut taken = false;
        for (axis, adjustment, by) in [
            (&self.vertical, scroller.vadjustment(), y),
            (&self.horizontal, scroller.hadjustment(), x),
        ] {
            let page = adjustment.page_size();
            if by == 0.0 || adjustment.upper() - adjustment.lower() <= page {
                continue;
            }
            if !self.beat().running() || !axis.moving.replace(true) {
                axis.moving.set(true);
                axis.push.take();
                // Where the last glide wanted to go, unless something else scrolled meanwhile:
                // slow fingers move the view by less than a pixel at a time.
                let (value, goal) = (adjustment.value(), axis.spring.get().goal);
                let exact = (goal - value).abs() <= 0.5;
                axis.spring
                    .set(Spring::resting(if exact { goal } else { value }));
            }
            let line = (self.line)();
            let whole = (page - line).max(line);
            let notch = wheel_lines().map_or(whole, |lines| (lines * line).min(whole));
            axis.push.set((axis.push.get().0 + by * notch, pull));
            taken = true;
        }
        if !taken {
            return glib::Propagation::Proceed;
        }
        if !self.beat().running() {
            self.last.set(None);
            self.origin.set(self.origin());
            self.beat().start();
        }
        glib::Propagation::Stop
    }
    fn beat_of(&self, refresh: Refresh) -> bool {
        #[cfg(windows)]
        if let Some(layer) = self.layer.get() {
            let on = Cell::new(false);
            layer.step(|| on.set(self.step(refresh)));
            return on.get();
        }
        self.step(refresh)
    }
    fn step(&self, refresh: Refresh) -> bool {
        let Some(scroller) = self.scroller.upgrade() else {
            return false;
        };
        // The first picture already shows some of the way.
        let last = self.last.replace(Some(refresh.time));
        let passed = last.map_or(refresh.period, |last| refresh.time - last);
        let still = !motion::animations_enabled();
        for (axis, adjustment) in [
            (&self.vertical, scroller.vadjustment()),
            (&self.horizontal, scroller.hadjustment()),
        ] {
            if !axis.moving.get() {
                continue;
            }
            let mut spring = axis.spring.get();
            let (by, pull) = axis.push.take();
            if by != 0.0 {
                spring.push(by, pull);
            }
            let low = adjustment.lower();
            let high = (adjustment.upper() - adjustment.page_size()).max(low);
            spring.goal = spring.goal.clamp(low, high);
            spring.advance(passed);
            if still || spring.arrived() {
                spring = Spring::resting(spring.goal);
                axis.moving.set(false);
            }
            // Text is drawn at whole pixels.
            let value = spring.place.round();
            self.own.set(true);
            adjustment.set_value(value);
            self.own.set(false);
            // Meanwhile GTK may have measured lines above the view that it only guessed before.
            // They push the text down, and GTK scrolls as much, so that nothing moves.
            spring.shift(adjustment.value() - value);
            axis.spring.set(spring);
        }
        self.origin.set(self.origin());
        self.vertical.moving.get() || self.horizontal.moving.get()
    }
    /// Something else scrolls. That ends the glide, except when GTK measured lines above the view
    /// that it only guessed before: they push the text down, and GTK scrolls as much. A text view
    /// is at the new place already then, before it could hear of it, and nothing moves on the
    /// screen. This has to be called before the view hears of it, so its handler is the first one.
    fn changed(&self) {
        if self.own.get() || !self.beat().running() {
            return;
        }
        let origin = self.origin();
        match (self.origin.replace(origin), origin) {
            (Some(before), Some(now)) if before != now => {
                let mut spring = self.vertical.spring.get();
                spring.shift(f64::from(before - now));
                self.vertical.spring.set(spring);
            }
            _ => self.stop(),
        }
    }
    fn origin(&self) -> Option<i32> {
        let view = self.scroller.upgrade()?.child()?;
        let view = view.downcast::<gtk::TextView>().ok()?;
        let text = gtk::TextWindowType::Text;
        Some(view.buffer_to_window_coords(text, 0, 0).1)
    }
}
fn from_touchpad(event: &gdk::EventScroll) -> bool {
    let event: &gdk::Event = event;
    let device = event.source_device().or_else(|| event.device());
    device.is_some_and(|device| device.source() == gdk::InputSource::Touchpad)
}
/// The lines that a notch scrolls, as chosen in the settings of Windows. None is a page.
#[cfg(windows)]
fn wheel_lines() -> Option<f64> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SystemParametersInfoW, SPI_GETWHEELSCROLLLINES,
    };
    /// "One screen at a time" (`WHEEL_PAGESCROLL`).
    const PAGE: u32 = u32::MAX;
    let mut lines: u32 = 3;
    // SAFETY: this action writes one u32 through pvParam, and `lines` is one.
    unsafe {
        SystemParametersInfoW(
            SPI_GETWHEELSCROLLLINES,
            0,
            std::ptr::from_mut(&mut lines).cast(),
            0,
        )
    };
    (lines != PAGE).then_some(f64::from(lines))
}
#[cfg(not(windows))]
fn wheel_lines() -> Option<f64> {
    Some(3.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    const REFRESH: f64 = 1.0 / 60.0;

    /// The places at each refresh until it arrives.
    fn way(mut spring: Spring) -> Vec<f64> {
        let mut places = vec![spring.place];
        while !spring.arrived() {
            spring.advance(REFRESH);
            places.push(spring.place);
            assert!(places.len() < 200, "it never arrives");
        }
        places
    }
    #[test]
    fn a_notch_moves_at_once_and_settles_softly() {
        let mut spring = Spring::resting(100.0);
        spring.push(72.0, WHEEL);
        let places = way(spring);
        let steps: Vec<f64> = places.windows(2).map(|p| p[1] - p[0]).collect();
        assert!(steps[0] > 5.0, "{steps:?}");
        assert!(steps.iter().all(|step| *step >= 0.0), "{steps:?}");
        let fastest = steps.iter().copied().fold(0.0, f64::max);
        assert!(fastest < 72.0 / 4.0, "{steps:?}");
        assert!(*steps.last().unwrap() < 2.0, "{steps:?}");
        assert!(places.iter().all(|place| *place <= 172.0));
        // Nine tenths of the way in an eighth of a second.
        assert!(places[8] > 100.0 + 72.0 * 0.9, "{places:?}");
    }
    #[test]
    fn a_turning_wheel_is_one_movement() {
        let mut spring = Spring::resting(0.0);
        let mut steps = Vec::new();
        for refresh in 0..60 {
            // A notch every 50 ms.
            if refresh % 3 == 0 {
                spring.push(72.0, WHEEL);
            }
            let before = spring.place;
            spring.advance(REFRESH);
            steps.push(spring.place - before);
        }
        for step in &steps[15..] {
            assert!((step / 24.0 - 1.0).abs() < 0.2, "{steps:?}");
        }
    }
    #[test]
    fn it_never_swings_past_the_goal() {
        // Fast fingers, and then the softer pull of the wheel with little way left.
        let mut spring = Spring::resting(0.0);
        for _ in 0..10 {
            spring.push(100.0, FINGERS);
            spring.advance(REFRESH);
        }
        spring.pull = WHEEL;
        spring.goal = spring.place + 3.0;
        let goal = spring.goal;
        assert!(way(spring).iter().all(|place| *place <= goal));
        // The goal is behind it: the content became shorter.
        spring.goal = spring.place - 50.0;
        let places = way(spring);
        assert!(places.windows(2).all(|p| p[1] <= p[0]), "{places:?}");
    }
    #[test]
    fn turning_back_goes_back_at_once() {
        let mut spring = Spring::resting(0.0);
        spring.push(720.0, WHEEL);
        for _ in 0..4 {
            spring.advance(REFRESH);
        }
        let turned = spring.place;
        assert!(turned > 100.0);
        spring.push(-72.0, WHEEL);
        let places = way(spring);
        assert!(places.windows(2).all(|p| p[1] <= p[0]), "{places:?}");
        assert!((places.last().unwrap() - (turned - 72.0)).abs() < 0.5);
    }
    #[test]
    fn long_and_short_refreshes_lead_the_same_way() {
        let mut spring = Spring::resting(0.0);
        spring.push(500.0, WHEEL);
        let (mut one, mut many) = (spring, spring);
        one.advance(0.1);
        for _ in 0..100 {
            many.advance(0.001);
        }
        assert!((one.place - many.place).abs() < 1e-6);
        assert!((one.speed - many.speed).abs() < 1e-6);
    }
}
