//! The beat of the screen: a call for each of its refreshes, for as long as something moves.
//!
//! On Linux GTK's frame clock keeps time with the compositor. On Windows it is a timer of its own:
//! now and then the screen shows one picture twice and skips the next, and screens faster than
//! 60 Hz get a new picture only for some refreshes. So a thread waits for the compositor there, and
//! the window is painted at once, not when the frame clock gets to it.
use gtk::prelude::*;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

/// The refresh that a picture painted now is in time for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Refresh {
    /// When it is, in seconds of a clock that never goes back.
    pub time: f64,
    /// Seconds between two refreshes.
    pub period: f64,
}
impl Refresh {
    /// The refresh to make the next picture for, when the last one was for `self` and the screen
    /// says `reported`. None if that is still the same refresh.
    ///
    /// The reported times may waver, above all in virtual machines, and a step for a wavering time
    /// is seen. So this goes on by whole periods and takes over only a part of the difference.
    #[cfg_attr(not(windows), allow(dead_code))]
    fn followed_by(self, reported: Refresh) -> Option<Refresh> {
        let passed = ((reported.time - self.time) / reported.period).round();
        (passed >= 1.0).then(|| {
            let even = self.time + passed * reported.period;
            Refresh {
                time: even + (reported.time - even) * 0.25,
                period: reported.period,
            }
        })
    }
}

/// Calls its step once for each refresh of the screen.
#[derive(Clone)]
pub struct Beat(Rc<Inner>);
struct Inner {
    widget: glib::WeakRef<gtk::Widget>,
    step: Box<dyn Fn(Refresh) -> bool>,
    running: Cell<bool>,
    last: Cell<Option<Refresh>>,
    tick: RefCell<Option<gtk::TickCallbackId>>,
}
impl Beat {
    /// `step` moves something in `widget` and says whether it moves on.
    pub fn new(widget: &impl IsA<gtk::Widget>, step: impl Fn(Refresh) -> bool + 'static) -> Self {
        Self(Rc::new(Inner {
            widget: widget.upcast_ref::<gtk::Widget>().downgrade(),
            step: Box::new(step),
            running: Cell::new(false),
            last: Cell::new(None),
            tick: RefCell::new(None),
        }))
    }
    pub fn running(&self) -> bool {
        self.0.running.get()
    }
    /// Call the step for the next refresh and the ones after it, until it says that it is done.
    /// Not from inside a `draw` handler: the first picture may be painted right here.
    pub fn start(&self) {
        let inner = &self.0;
        if inner.running.replace(true) {
            return;
        }
        inner.last.set(None);
        #[cfg(windows)]
        if screen::join(inner) {
            // Now, not one refresh later.
            inner.beat();
            return;
        }
        inner.follow_frame_clock();
    }
    pub fn stop(&self) {
        self.0.running.set(false);
        if let Some(tick) = self.0.tick.take() {
            tick.remove();
        }
    }
}
impl Inner {
    /// Steps before each picture that GTK's frame clock makes.
    fn follow_frame_clock(self: &Rc<Self>) {
        let Some(widget) = self.widget.upgrade() else {
            self.running.set(false);
            return;
        };
        let weak = Rc::downgrade(self);
        let tick = widget.add_tick_callback(move |_, clock| {
            let Some(inner) = weak.upgrade().filter(|i| i.running.get()) else {
                return glib::ControlFlow::Break;
            };
            let now = clock.frame_time();
            let refresh = Refresh {
                time: now as f64 / 1e6,
                period: match clock.refresh_info(now).0 {
                    0 => 1.0 / 60.0,
                    period => period as f64 / 1e6,
                },
            };
            inner.last.set(Some(refresh));
            if (inner.step)(refresh) {
                return glib::ControlFlow::Continue;
            }
            // The callback removes itself: the handle must not do it a second time.
            inner.tick.take();
            inner.running.set(false);
            glib::ControlFlow::Break
        });
        self.tick.replace(Some(tick));
    }
    /// One step and its picture, unless the last picture was already for the coming refresh.
    #[cfg(windows)]
    fn beat(&self) {
        let widget = self.widget.upgrade().filter(|w| w.is_mapped());
        let Some(widget) = widget.filter(|_| self.running.get()) else {
            self.running.set(false);
            return;
        };
        let reported = screen::reported();
        let refresh = match self.last.get() {
            Some(last) => last.followed_by(reported),
            None => Some(reported),
        };
        let Some(refresh) = refresh else {
            return;
        };
        self.last.set(Some(refresh));
        if !(self.step)(refresh) {
            self.running.set(false);
        }
        let top = widget.toplevel();
        // What the step moved has to be in its place in the same picture.
        if let Some(top) = top
            .as_ref()
            .and_then(|top| top.downcast_ref::<gtk::Container>())
        {
            top.check_resize();
        }
        if let Some(window) = top.and_then(|top| top.window()) {
            use glib::translate::ToGlibPtr;
            // SAFETY: a live window, on the GTK thread and not while it is being painted.
            unsafe { gdk::ffi::gdk_window_process_updates(window.to_glib_none().0, 1) };
        }
    }
}

/// The compositor of Windows.
#[cfg(windows)]
mod screen {
    use super::{Inner, Refresh};
    use std::{
        cell::RefCell,
        rc::{Rc, Weak},
        sync::{Condvar, Mutex, MutexGuard, OnceLock, PoisonError},
        time::Duration,
    };
    use windows_sys::Win32::{
        Graphics::Dwm::{DwmGetCompositionTimingInfo, DWM_TIMING_INFO},
        System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency},
    };

    /// The best moment for a new picture, as a share of the time from one refresh to the next. The
    /// compositor collects what is new around the refresh itself: a picture that comes just then is
    /// in time once and late the next time.
    const BEST: f64 = 0.3;

    /// What the GTK thread and the one that waits for the screen tell each other.
    struct Shared {
        /// Something moves.
        wanted: bool,
        /// A call for the GTK thread waits there.
        called: bool,
    }
    static SHARED: Mutex<Shared> = Mutex::new(Shared {
        wanted: false,
        called: false,
    });
    static CHANGED: Condvar = Condvar::new();
    thread_local! {
        /// Everything that moves (GTK thread).
        static MOVING: RefCell<Vec<Weak<Inner>>> = const { RefCell::new(Vec::new()) };
    }
    fn shared() -> MutexGuard<'static, Shared> {
        SHARED.lock().unwrap_or_else(PoisonError::into_inner)
    }
    /// Call this one for each refresh from now on. False if there is no thread for it.
    pub fn join(inner: &Rc<Inner>) -> bool {
        static STARTED: OnceLock<bool> = OnceLock::new();
        let thread = || std::thread::Builder::new().name("impro-refresh".into());
        if !STARTED.get_or_init(|| thread().spawn(wait_for_refreshes).is_ok()) {
            return false;
        }
        MOVING.with_borrow_mut(|moving| {
            moving.retain(|m| m.as_ptr() != Rc::as_ptr(inner));
            moving.push(Rc::downgrade(inner));
        });
        shared().wanted = true;
        CHANGED.notify_one();
        true
    }
    /// The thread. It sleeps while nothing moves.
    fn wait_for_refreshes() {
        loop {
            let waiting = CHANGED.wait_while(shared(), |shared| !shared.wanted);
            drop(waiting.unwrap_or_else(PoisonError::into_inner));
            let (now, refresh) = (now(), reported());
            let mut next = refresh.time + BEST * refresh.period;
            if next <= now {
                next += refresh.period;
            }
            // As exact as half a millisecond: Rust asks Windows for its better timer.
            std::thread::sleep(Duration::from_secs_f64((next - now).clamp(0.0, 0.1)));
            let mut shared = shared();
            if shared.wanted && !std::mem::replace(&mut shared.called, true) {
                // As urgent as input, so that neither keeps the other waiting.
                glib::idle_add_full(glib::Priority::DEFAULT, || {
                    refreshed();
                    glib::ControlFlow::Break
                });
            }
        }
    }
    /// A refresh has passed (GTK thread).
    fn refreshed() {
        shared().called = false;
        let moving = MOVING.with_borrow(|moving| moving.clone());
        for inner in moving.iter().filter_map(Weak::upgrade) {
            inner.beat();
        }
        let none = MOVING.with_borrow_mut(|moving| {
            moving.retain(|m| m.upgrade().is_some_and(|inner| inner.running.get()));
            moving.is_empty()
        });
        if none {
            shared().wanted = false;
        }
    }
    fn ticks_per_second() -> f64 {
        static TICKS: OnceLock<f64> = OnceLock::new();
        *TICKS.get_or_init(|| {
            let mut ticks = 0;
            // SAFETY: writes the one number.
            unsafe { QueryPerformanceFrequency(&mut ticks) };
            ticks.max(1) as f64
        })
    }
    /// Seconds on the clock of the compositor.
    fn now() -> f64 {
        let mut now = 0;
        // SAFETY: writes the one number.
        unsafe { QueryPerformanceCounter(&mut now) };
        now as f64 / ticks_per_second()
    }
    /// The last refresh. A picture painted now is in time for the one after it.
    pub fn reported() -> Refresh {
        let mut info = DWM_TIMING_INFO {
            cbSize: std::mem::size_of::<DWM_TIMING_INFO>() as u32,
            ..Default::default()
        };
        // SAFETY: writes the structure, whose size it is told.
        let known = unsafe { DwmGetCompositionTimingInfo(std::ptr::null_mut(), &mut info) } >= 0;
        let ticks = ticks_per_second();
        let period = info.qpcRefreshPeriod as f64 / ticks;
        let usual = known && (0.001..0.1).contains(&period);
        super::latest(
            if known {
                info.qpcVBlank as f64 / ticks
            } else {
                0.0
            },
            if usual { period } else { 1.0 / 60.0 },
            now(),
        )
    }
}
/// The last refresh before `now`, when one of them was, or will be, at `one`. The compositor names
/// the one that shows its latest picture, and it makes none while nothing changes.
#[cfg_attr(not(windows), allow(dead_code))]
fn latest(one: f64, period: f64, now: f64) -> Refresh {
    Refresh {
        time: one + ((now - one) / period).floor() * period,
        period,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const PERIOD: f64 = 1.0 / 60.0;

    fn at(time: f64) -> Refresh {
        Refresh {
            time,
            period: PERIOD,
        }
    }
    #[test]
    fn each_refresh_gets_one_picture() {
        let last = at(5.0);
        assert_eq!(last.followed_by(at(5.0)), None);
        assert_eq!(last.followed_by(at(5.0 + 0.3 * PERIOD)), None);
        assert_eq!(last.followed_by(at(4.0)), None);
        let next = last.followed_by(at(5.0 + PERIOD)).unwrap();
        assert!((next.time - 5.0 - PERIOD).abs() < 1e-9);
        // One was missed: the next picture is for the time that it is shown at.
        let later = last.followed_by(at(5.0 + 3.0 * PERIOD)).unwrap();
        assert!((later.time - 5.0 - 3.0 * PERIOD).abs() < 1e-9);
    }
    #[test]
    fn wavering_times_make_even_steps() {
        let mut last = at(0.0);
        for i in 1..200 {
            let waver = if i % 2 == 0 { 0.004 } else { -0.004 };
            let next = last
                .followed_by(at(f64::from(i) * PERIOD + waver))
                .expect("no refresh is left out");
            let step = next.time - last.time;
            assert!((step / PERIOD - 1.0).abs() < 0.16, "step {i}: {step}");
            last = next;
        }
        assert!((last.time - 199.0 * PERIOD).abs() < 0.004);
    }
    #[test]
    fn the_latest_refresh_is_in_the_past() {
        let refresh = |one| latest(one, PERIOD, 10.0).time;
        assert!((refresh(9.99) - 9.99).abs() < 1e-9);
        // The compositor sleeps, or tells of a refresh that is still to come.
        assert!((refresh(9.99 - 40.0 * PERIOD) - 9.99).abs() < 1e-9);
        assert!((refresh(9.99 + 2.0 * PERIOD) - 9.99).abs() < 1e-9);
        // It tells nothing.
        assert!((0.0..PERIOD).contains(&(10.0 - refresh(0.0))));
    }
    /// The period that the compositor names is not exactly the one it keeps.
    #[test]
    fn a_wrong_period_does_not_add_up() {
        for real in [0.96, 1.04] {
            let mut last = at(0.0);
            for i in 1..2000 {
                let time = f64::from(i) * PERIOD * real;
                last = last.followed_by(at(time)).expect("no refresh is left out");
                assert!((last.time - time).abs() < 0.004, "refresh {i}");
            }
        }
    }
}
