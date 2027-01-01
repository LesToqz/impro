//! Scrolling that glides, in a real window.
mod common;
#[path = "common/screen.rs"]
mod screen;
use common::*;
use gtk::prelude::*;
use impro_ui::{glide::Glide, motion};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};

const LINE: f64 = 20.0;

struct Page {
    window: gtk::Window,
    scroller: gtk::ScrolledWindow,
    view: gtk::TextView,
    glide: Glide,
}
impl Page {
    fn new() -> Self {
        let view = gtk::TextView::new();
        view.set_border_window_size(gtk::TextWindowType::Left, 40);
        let text: String = (0..600)
            .map(|i| format!("{i} {}\n", "the quick brown fox ".repeat(i % 9)))
            .collect();
        view.buffer().unwrap().set_text(&text);
        let scroller = gtk::ScrolledWindow::builder()
            .overlay_scrolling(false)
            .build();
        let glide = Glide::add(&scroller, &view, || LINE);
        let over = gtk::Overlay::new();
        over.add(&scroller);
        let window = window(&over);
        let settings = gtk::Settings::default().unwrap();
        settings.set_gtk_cursor_blink(false);
        settings.set_gtk_enable_animations(true);
        window.resize(500, 300);
        view.grab_focus();
        let page = Self {
            window,
            scroller,
            view,
            glide,
        };
        // GTK measures the lines bit by bit.
        until("the text is measured", || page.bar().upper() > 9_000.0);
        pump(200);
        page
    }
    fn bar(&self) -> gtk::Adjustment {
        self.scroller.vadjustment()
    }
    /// The wheel as GDK delivers it: 1 is one notch towards the end of the text.
    fn turn(&self, notches: f64) {
        let none = gdk::ModifierType::empty();
        screen::turn(self.view.upcast_ref(), notches, none);
    }
    fn rest(&self) {
        until("it comes to rest", || !self.glide.moving());
    }
}
impl Drop for Page {
    fn drop(&mut self) {
        unsafe { self.window.destroy() };
        pump(20);
    }
}
fn until(what: &str, done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(10), "waiting: {what}");
        pump(5);
    }
}
/// The settings of Windows say how far a notch goes.
fn notch(page: &Page) -> f64 {
    let from = page.bar().value();
    page.turn(1.0);
    page.rest();
    let notch = page.bar().value() - from;
    assert!(notch >= LINE, "{notch}");
    page.turn(-1.0);
    page.rest();
    assert_eq!(page.bar().value(), from);
    notch
}

#[test]
fn a_notch_glides_to_its_place() {
    run(|| {
        let page = Page::new();
        let notch = notch(&page);
        let places = Rc::new(RefCell::new(vec![page.bar().value()]));
        let log = places.clone();
        page.bar()
            .connect_value_changed(move |bar| log.borrow_mut().push(bar.value()));
        page.turn(1.0);
        page.turn(1.0);
        page.rest();
        let places = places.borrow();
        assert!(places.len() > 4, "it jumps: {places:?}");
        assert!(places.windows(2).all(|p| p[1] >= p[0]), "{places:?}");
        assert!(places.iter().all(|place| place.fract() == 0.0));
        assert_eq!(places.last().copied(), Some(places[0] + 2.0 * notch));
    });
}

#[test]
fn it_ends_where_the_text_ends() {
    run(|| {
        let page = Page::new();
        page.turn(-3.0);
        page.rest();
        assert_eq!(page.bar().value(), 0.0);
        page.turn(10_000.0);
        page.rest();
        assert_eq!(
            page.bar().value(),
            page.bar().upper() - page.bar().page_size()
        );
        // And back from there at once: the way beyond the end does not count.
        let end = page.bar().value();
        let notch = notch_back(&page);
        assert_eq!(page.bar().value(), end - notch);
    });
}
fn notch_back(page: &Page) -> f64 {
    let from = page.bar().value();
    page.turn(-1.0);
    page.rest();
    from - page.bar().value()
}

#[test]
fn parts_of_a_notch_add_up() {
    run(|| {
        let page = Page::new();
        let notch = notch(&page);
        for _ in 0..40 {
            page.turn(0.1);
            pump(3);
        }
        page.rest();
        let way = page.bar().value();
        assert!((way - 4.0 * notch).abs() <= 1.0, "{way} for 4 x {notch}");
    });
}

#[test]
fn without_animations_it_is_there_at_once() {
    run(|| {
        let page = Page::new();
        let notch = notch(&page);
        gtk::Settings::default()
            .unwrap()
            .set_gtk_enable_animations(false);
        assert!(!motion::animations_enabled());
        let changes = Rc::new(Cell::new(0));
        let count = changes.clone();
        page.bar()
            .connect_value_changed(move |_| count.set(count.get() + 1));
        page.turn(1.0);
        page.rest();
        assert_eq!(page.bar().value(), notch);
        assert_eq!(changes.get(), 1);
        gtk::Settings::default()
            .unwrap()
            .set_gtk_enable_animations(true);
    });
}

#[test]
fn a_jump_ends_the_glide() {
    run(|| {
        let page = Page::new();
        page.turn(20.0);
        until("it moves", || page.bar().value() > 0.0);
        assert!(page.glide.moving());
        page.bar().set_value(3_000.0);
        assert!(!page.glide.moving());
        pump(150);
        assert_eq!(page.bar().value(), 3_000.0);
        // So does a wish to stay.
        page.turn(20.0);
        until("it moves", || page.bar().value() > 3_000.0);
        page.glide.stop();
        let here = page.bar().value();
        pump(150);
        assert_eq!(page.bar().value(), here);
    });
}

#[test]
fn text_that_grows_above_the_view_does_not_end_it() {
    run(|| {
        let page = Page::new();
        page.bar().set_value(4_000.0);
        pump(400);
        let notch = notch(&page);
        // The line at the top of the view, and how far its beginning is above it.
        let top = || {
            let seen = page.view.visible_rect();
            let (line, y) = page.view.line_at_y(seen.y());
            (line.line(), seen.y() - y)
        };
        let height = page.view.line_yrange(&page.view.line_at_y(4_000).0).1;
        let (line, rest) = top();
        page.turn(10.0);
        until("it moves", || top().0 != line);
        let buffer = page.view.buffer().unwrap();
        buffer.insert(&mut buffer.iter_at_line(3), "one\ntwo\nthree\n");
        page.rest();
        pump(200);
        let (now, inside) = top();
        let way = f64::from((now - 3 - line) * height + inside - rest);
        assert_eq!(
            way,
            10.0 * notch,
            "from line {line}+{rest} to {now}+{inside}"
        );
    });
}

#[test]
fn the_wheel_over_the_scrollbar_and_with_shift() {
    run(|| {
        let page = Page::new();
        let notch = notch(&page);
        let bar = page.scroller.vscrollbar().unwrap();
        screen::turn(&bar, 1.0, gdk::ModifierType::empty());
        page.rest();
        assert_eq!(page.bar().value(), notch);
        let long = "a long line ".repeat(200);
        page.view.buffer().unwrap().insert_at_cursor(&long);
        until("the long line is measured", || {
            page.scroller.hadjustment().upper() > 5_000.0
        });
        page.bar().set_value(0.0);
        screen::turn(page.view.upcast_ref(), 1.0, gdk::ModifierType::SHIFT_MASK);
        page.rest();
        assert_eq!(page.bar().value(), 0.0);
        assert_eq!(page.scroller.hadjustment().value(), notch);
    });
}

#[test]
fn a_hand_on_the_wheel_is_told() {
    run(|| {
        let page = Page::new();
        let told = Rc::new(Cell::new(0));
        let count = told.clone();
        page.glide
            .connect_by_hand(move || count.set(count.get() + 1));
        page.bar().set_value(100.0);
        assert_eq!(told.get(), 0);
        page.turn(1.0);
        assert_eq!(told.get(), 1);
        page.rest();
    });
}

/// What Windows shows, against what GTK paints.
#[cfg(windows)]
mod on_the_card {
    use super::*;
    use crate::screen::Shot;

    /// Longer than the picture stays on the graphics card after a scroll.
    fn settle() {
        pump(1_200);
    }
    /// The compositor needs some time to show what it was told.
    fn seen(page: &Page) -> Shot {
        pump(60);
        Shot::take(&page.window, true)
    }

    #[test]
    fn while_it_scrolls_it_looks_as_gtk_paints_it() {
        run(|| {
            let page = Page::new();
            // The graphics card is asked for with the first scroll at the latest.
            page.turn(1.0);
            pump(600);
            page.turn(1.0);
            page.rest();
            let card = Shot::take(&page.window, true) != Shot::take(&page.window, false);
            if !card {
                eprintln!("no compositor for this: nothing to compare");
                return;
            }
            let buffer = page.view.buffer().unwrap();
            let over = page.scroller.parent().unwrap().downcast::<gtk::Overlay>();
            let notice = gtk::Button::with_label("in front");
            notice.set_halign(gtk::Align::End);
            notice.set_valign(gtk::Align::Start);
            over.unwrap().add_overlay(&notice);
            type Change<'a> = (&'a str, Box<dyn Fn() + 'a>);
            let changes: [Change; 10] = [
                ("nothing", Box::new(|| ())),
                ("a turn back", Box::new(|| page.turn(-2.0))),
                (
                    "typing",
                    Box::new(|| {
                        let line = page.view.line_at_y(page.view.visible_rect().y() + 90).0;
                        buffer.place_cursor(&line);
                        buffer.insert_at_cursor("typed ");
                    }),
                ),
                (
                    "a selection",
                    Box::new(|| {
                        let seen = page.view.visible_rect();
                        let from = page.view.line_at_y(seen.y() + 40).0;
                        let to = page.view.line_at_y(seen.y() + 140).0;
                        buffer.select_range(&from, &to);
                    }),
                ),
                ("something in front", Box::new(|| notice.show())),
                ("a turn below it", Box::new(|| page.turn(1.0))),
                ("nothing in front", Box::new(|| notice.hide())),
                (
                    "a line less",
                    Box::new(|| {
                        let from = page.view.line_at_y(page.view.visible_rect().y() + 60).0;
                        let mut to = from;
                        to.forward_line();
                        buffer.delete(&mut from.clone(), &mut to);
                    }),
                ),
                (
                    "a jump",
                    Box::new(|| page.bar().set_value(page.bar().value() + 2_000.0)),
                ),
                ("another size", Box::new(|| page.window.resize(560, 330))),
            ];
            for (what, change) in &changes {
                // The change comes while the text is on the graphics card, and the picture with it
                // has to look like the one that GTK paints when all is over.
                page.turn(1.5);
                page.rest();
                change();
                page.rest();
                let shown = seen(&page);
                settle();
                let painted = seen(&page);
                let window = Shot::take(&page.window, false);
                assert_eq!(
                    painted.difference(&window),
                    None,
                    "{what}: it is still there"
                );
                assert_eq!(shown.difference(&painted), None, "{what}");
            }
        });
    }
    /// GTK paints none of it in the window as long as it scrolls: that is what it is for.
    #[test]
    fn a_scroll_paints_only_what_comes_into_view() {
        run(|| {
            let page = Page::new();
            page.turn(1.0);
            pump(600);
            page.turn(1.0);
            page.rest();
            if Shot::take(&page.window, true) == Shot::take(&page.window, false) {
                eprintln!("no compositor for this: nothing to count");
                return;
            }
            // Taking the picture made Windows ask for all of the window.
            pump(50);
            page.turn(1.0);
            page.rest();
            let (sheet, window) = (Rc::new(Cell::new(0.0)), Rc::new(Cell::new(0.0)));
            let counts = (sheet.clone(), window.clone());
            page.view.connect_draw(move |view, cr| {
                let list = cr.copy_clip_rectangle_list().unwrap();
                let area: f64 = list.iter().map(|r| r.width() * r.height()).sum();
                let context = unsafe { gdk::ffi::gdk_cairo_get_drawing_context(cr.to_raw_none()) };
                let count = if context.is_null() {
                    &counts.0
                } else {
                    &counts.1
                };
                count.set(count.get() + area / f64::from(view.allocated_width()));
                glib::Propagation::Proceed
            });
            let from = page.bar().value();
            page.turn(5.0);
            page.rest();
            let way = page.bar().value() - from;
            assert_eq!(window.get(), 0.0);
            assert_eq!(sheet.get(), way);
        });
    }
}
