//! Scrolled text moves on the graphics card (Windows).
//!
//! For each step of a scroll GTK paints the whole view again and copies that picture into the
//! window. On a large screen this takes longer than the time between two refreshes, however fast
//! the painting is: the compositor of Windows has to fetch all those pixels too. It can move pixels
//! that it has already at next to no cost. So as long as a text view scrolls, its picture lies on a
//! sheet in front of the window (DirectComposition). A step moves the sheet, and only what came into
//! view or changed is painted on it. Once the text has come to rest, GTK paints it in the window as
//! usual, and the sheet is taken away.
//!
//! Meanwhile nothing of it may be painted in the window, the scrollbar neither: the window waits for
//! the compositor each time. Before GDK notes that a part of a window has to be painted, it calls
//! the invalidate handler of that window. Here that takes back what is on the sheet and makes a
//! note for the sheet instead.
//!
//! Without such a compositor, and in windows with see-through parts, all this stays away.
use gdk::ffi::GdkWindow;
use glib::translate::{from_glib_none, ToGlibPtr};
use gtk::{
    cairo::{self, RectangleInt, Region},
    prelude::*,
};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::{Rc, Weak},
    sync::mpsc,
    time::{Duration, Instant},
};
use windows::{
    core::{Error, Interface, Result},
    Win32::{
        Foundation::{E_FAIL, HMODULE, HWND, POINT, RECT},
        Graphics::{
            Direct2D::Common::D2D_RECT_F,
            Direct3D::D3D_DRIVER_TYPE_HARDWARE,
            Direct3D11::{
                D3D11CreateDevice, ID3D11DeviceContext, ID3D11Texture2D, D3D11_BOX,
                D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION,
            },
            DirectComposition::{
                DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget,
                IDCompositionVirtualSurface, IDCompositionVisual,
            },
            Dxgi::{
                Common::{DXGI_ALPHA_MODE_IGNORE, DXGI_FORMAT_B8G8R8A8_UNORM},
                IDXGIDevice,
            },
        },
        UI::WindowsAndMessaging::{GetWindowLongW, GWL_EXSTYLE, WS_EX_LAYERED},
    },
};

/// The text rests when it has not moved for so long. The next turn of a wheel mostly comes within
/// this time, and finds everything in place.
const REST: Duration = Duration::from_millis(800);
/// The compositor has the picture that GTK painted in the window after this time at the latest.
const HANDOVER: Duration = Duration::from_millis(100);
/// The sheet is kept for the next scroll for so long after the last one, or after the last sign that
/// one may come.
const KEEP: Duration = Duration::from_secs(120);
/// While nothing scrolls, the sheet is painted in strips as high as this. A scroll can begin when no
/// more than that is missing.
const STRIP: i32 = 160;
/// `GTK_DEBUG_NO_PIXEL_CACHE` of gtkdebug.h.
const NO_PIXEL_CACHE: u32 = 1 << 16;
extern "C" {
    /// gdk/win32/gdkwin32window.h. The bindings have no functions of the Win32 backend.
    fn gdk_win32_window_get_handle(window: *mut GdkWindow) -> HWND;
}
thread_local! {
    /// By window: the handler that GDK calls gets no data of its own.
    static LISTENERS: RefCell<HashMap<*mut GdkWindow, Vec<Weak<Inner>>>> = RefCell::default();
    static CARD: RefCell<Making> = const { RefCell::new(Making::Not { failed: 0 }) };
    static STAGES: RefCell<HashMap<isize, Weak<Stage>>> = RefCell::default();
    static QUIET: Cell<bool> = const { Cell::new(false) };
}

// ------------------------------------------------------------------ the compositor
/// The graphics card, for painting on sheets and for moving them.
struct Card {
    context: ID3D11DeviceContext,
    compositor: IDCompositionDevice,
}
impl Card {
    fn make() -> Result<Self> {
        let (mut device, mut context) = (None, None);
        // SAFETY: the calls write to the variables given to them. What they make counts its users.
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
            let nothing = || Error::from(E_FAIL);
            let device: IDXGIDevice = device.ok_or_else(nothing)?.cast()?;
            Ok(Self {
                context: context.ok_or_else(nothing)?,
                compositor: DCompositionCreateDevice(&device)?,
            })
        }
    }
}
/// On its way to the GTK thread.
struct Made(Option<Card>);
// SAFETY: Direct3D 11 and DirectComposition let any thread use what they made, one at a time.
unsafe impl Send for Made {}
/// It takes a tenth of a second to get at the card, so another thread does that.
enum Making {
    Not {
        failed: u32,
    },
    Now {
        answer: mpsc::Receiver<Made>,
        failed: u32,
    },
    Done(Rc<Card>),
}
/// The card, once it is there. The first call asks for it.
fn card() -> Option<Rc<Card>> {
    CARD.with_borrow_mut(|making| {
        if let Making::Now { answer, failed } = making {
            let failed = *failed;
            *making = match answer.try_recv() {
                Ok(Made(Some(card))) => Making::Done(Rc::new(card)),
                Ok(Made(None)) | Err(mpsc::TryRecvError::Disconnected) => {
                    Making::Not { failed: failed + 1 }
                }
                Err(mpsc::TryRecvError::Empty) => return None,
            };
        }
        match making {
            Making::Done(card) => return Some(card.clone()),
            Making::Not { failed } if *failed < 3 => {
                let failed = *failed;
                let (made, answer) = mpsc::channel();
                let thread = std::thread::Builder::new().name("impro-card".into());
                let started = thread.spawn(move || {
                    let _ = made.send(Made(Card::make().ok()));
                });
                *making = match started {
                    Ok(_) => Making::Now { answer, failed },
                    Err(_) => Making::Not { failed: failed + 1 },
                };
            }
            _ => {}
        }
        None
    })
}
/// The card does not work any more: it was reset, or its driver was replaced. Nor do the sheets.
fn lose_card() {
    CARD.with_borrow_mut(|making| {
        if let Making::Done(_) = making {
            *making = Making::Not { failed: 1 };
        }
    });
    glib::idle_add_local_once(|| {
        let all: Vec<_> = LISTENERS.with_borrow(|all| all.values().flatten().cloned().collect());
        all.iter()
            .filter_map(Weak::upgrade)
            .for_each(|inner| inner.end());
    });
}
/// The sheets on a window of the screen. They lie on its picture and behind the windows in it.
struct Stage {
    card: Rc<Card>,
    target: IDCompositionTarget,
    root: IDCompositionVisual,
}
impl Stage {
    fn of(card: &Rc<Card>, handle: HWND) -> Result<Rc<Self>> {
        let key = handle.0 as isize;
        let there = STAGES.with_borrow(|stages| stages.get(&key).and_then(Weak::upgrade));
        if let Some(stage) = there {
            return Ok(stage);
        }
        // SAFETY: a live window. DirectComposition checks it.
        let stage = unsafe {
            let target = card.compositor.CreateTargetForHwnd(handle, false)?;
            let root = card.compositor.CreateVisual()?;
            target.SetRoot(&root)?;
            Rc::new(Self {
                card: card.clone(),
                target,
                root,
            })
        };
        STAGES.with_borrow_mut(|stages| {
            stages.retain(|_, stage| stage.strong_count() > 0);
            stages.insert(key, Rc::downgrade(&stage));
        });
        Ok(stage)
    }
}
impl Drop for Stage {
    fn drop(&mut self) {
        // SAFETY: live objects.
        unsafe {
            let _ = self.target.SetRoot(None);
            let _ = self.card.compositor.Commit();
        }
    }
}
/// The pixels of a part. What goes out at one side makes room for what comes in at the other, so
/// that the surface is used in a circle, and it is a little larger than the part. One that is as
/// long as the way needs new memory now and then, and getting that takes as long as a refresh.
struct Ring {
    surface: IDCompositionVirtualSurface,
    size: Way,
}
/// A rectangle of the scrolled window in which a part is seen.
struct Frame {
    part: usize,
    rect: RectangleInt,
    outer: IDCompositionVisual,
    /// The ring, and what follows on it to the right and down: the ring again.
    rings: Vec<(IDCompositionVisual, Way)>,
}
struct Sheet {
    stage: Rc<Stage>,
    rings: [Option<Ring>; 3],
    frames: Vec<Frame>,
    /// Where the scrolled window was in the window of the screen when these were made.
    at: Way,
    /// The size of the scrolled window, and pixels of the screen for one of GTK's.
    size: Way,
    scale: i32,
    /// What is painted lies here before the card gets it.
    picture: cairo::Surface,
}
impl Sheet {
    fn new(spot: &Spot) -> Option<Self> {
        let card = card()?;
        let (top, _) = native(&spot.window)?;
        // SAFETY: a live window of the Win32 backend, the only one on Windows. This only reads.
        let handle = unsafe { gdk_win32_window_get_handle(top.to_glib_none().0) };
        // GDK gives Windows the whole picture of a window with see-through parts.
        // SAFETY: Windows checks the handle.
        let style = unsafe { GetWindowLongW(handle, GWL_EXSTYLE) } as u32;
        if handle.is_invalid() || style & WS_EX_LAYERED.0 != 0 {
            return None;
        }
        let stage = Stage::of(&card, handle).map_err(|_| lose_card()).ok()?;
        let (size, color) = (spot.size, cairo::Content::ColorAlpha);
        Some(Self {
            stage,
            rings: [None, None, None],
            frames: Vec::new(),
            at: (0, 0),
            size,
            scale: spot.window.scale_factor(),
            picture: spot.window.create_similar_surface(color, size.0, size.1)?,
        })
    }
    fn fits(&self, spot: &Spot) -> bool {
        self.size == spot.size && self.scale == spot.window.scale_factor()
    }
    fn compositor(&self) -> &IDCompositionDevice {
        &self.stage.card.compositor
    }
    /// Give the card what was painted of a part in `rect`.
    fn hand_over(&mut self, index: usize, part: &Part, rect: &RectangleInt) -> Result<()> {
        let size = part.ring.get();
        if self.rings[index]
            .as_ref()
            .is_none_or(|ring| ring.size != size)
        {
            self.take_off()?;
            let [width, height] = [size.0, size.1].map(|n| (n * self.scale) as u32);
            // SAFETY: a live object.
            let surface = unsafe {
                self.compositor().CreateVirtualSurface(
                    width,
                    height,
                    DXGI_FORMAT_B8G8R8A8_UNORM,
                    DXGI_ALPHA_MODE_IGNORE,
                )?
            };
            self.rings[index] = Some(Ring { surface, size });
        }
        let (right, bottom) = (rect.x() + rect.width(), rect.y() + rect.height());
        let mut y = rect.y();
        while y < bottom {
            let mut height = bottom - y;
            let mut x = rect.x();
            while x < right {
                let at = part.on_ring(x, y);
                let width = (size.0 - at.0).min(right - x);
                height = height.min(size.1 - at.1);
                self.copy(index, &RectangleInt::new(x, y, width, height), at)?;
                x += width;
            }
            y += height;
        }
        Ok(())
    }
    fn copy(&self, index: usize, rect: &RectangleInt, at: Way) -> Result<()> {
        let nothing = || Error::from(E_FAIL);
        let ring = self.rings[index].as_ref().ok_or_else(nothing)?;
        let [x, y, width, height, left, top] =
            [rect.x(), rect.y(), rect.width(), rect.height(), at.0, at.1].map(|n| n * self.scale);
        let place = RECT {
            left,
            top,
            right: left + width,
            bottom: top + height,
        };
        let image = self.picture.map_to_image(None).map_err(|_| nothing())?;
        let raw = image.to_raw_none();
        // SAFETY: the image is as large as the scrolled window, and so `rect` is in it. It lives
        // until the card has copied the pixels, which it does before the call returns.
        unsafe {
            let data = cairo::ffi::cairo_image_surface_get_data(raw);
            let stride = cairo::ffi::cairo_image_surface_get_stride(raw);
            if data.is_null() {
                return Err(nothing());
            }
            let pixels = data.offset(y as isize * stride as isize + x as isize * 4);
            let mut at = POINT::default();
            let texture: ID3D11Texture2D = ring.surface.BeginDraw(Some(&place), &mut at)?;
            let area = D3D11_BOX {
                left: at.x as u32,
                top: at.y as u32,
                front: 0,
                right: (at.x + width) as u32,
                bottom: (at.y + height) as u32,
                back: 1,
            };
            let context = &self.stage.card.context;
            let (pixels, stride) = (pixels.cast(), stride as u32);
            context.UpdateSubresource(&texture, 0, Some(&area), pixels, stride, 0);
            ring.surface.EndDraw()
        }
    }
    /// The parts are seen in these rectangles.
    fn frame(&mut self, rects: &[(usize, RectangleInt)], spot: &Spot) -> Result<()> {
        let (_, at) = native(&spot.window).ok_or_else(|| Error::from(E_FAIL))?;
        let at = (at.0 + spot.at.0, at.1 + spot.at.1);
        let frames = self.frames.iter().map(|frame| (frame.part, frame.rect));
        if self.at == at && frames.eq(rects.iter().copied()) {
            return Ok(());
        }
        self.take_off()?;
        self.at = at;
        let pixels = |n: i32| (n * self.scale) as f32;
        for (part, rect) in rects {
            let Some(ring) = &self.rings[*part] else {
                continue;
            };
            // SAFETY: live objects.
            unsafe {
                let outer = self.compositor().CreateVisual()?;
                outer.SetOffsetX2(pixels(at.0 + rect.x()))?;
                outer.SetOffsetY2(pixels(at.1 + rect.y()))?;
                outer.SetClip2(&D2D_RECT_F {
                    left: 0.0,
                    top: 0.0,
                    right: pixels(rect.width()),
                    bottom: pixels(rect.height()),
                })?;
                let mut rings = Vec::new();
                for at in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let visual = self.compositor().CreateVisual()?;
                    visual.SetContent(&ring.surface)?;
                    outer.AddVisual(&visual, true, None)?;
                    rings.push((visual, (at.0 * ring.size.0, at.1 * ring.size.1)));
                }
                self.stage.root.AddVisual(&outer, true, None)?;
                self.frames.push(Frame {
                    part: *part,
                    rect: *rect,
                    outer,
                    rings,
                });
            }
        }
        Ok(())
    }
    fn take_off(&mut self) -> Result<()> {
        for frame in self.frames.drain(..) {
            // SAFETY: live objects.
            unsafe { self.stage.root.RemoveVisual(&frame.outer)? };
        }
        Ok(())
    }
    /// Show the parts where they are now.
    fn show(&self, parts: &[Part; 3]) -> Result<()> {
        for frame in &self.frames {
            let (x, y) = parts[frame.part].on_ring(frame.rect.x(), frame.rect.y());
            for (visual, (right, down)) in &frame.rings {
                // SAFETY: live objects.
                unsafe {
                    visual.SetOffsetX2(((right - x) * self.scale) as f32)?;
                    visual.SetOffsetY2(((down - y) * self.scale) as f32)?;
                }
            }
        }
        // SAFETY: a live object.
        unsafe { self.compositor().Commit() }
    }
}
impl Drop for Sheet {
    fn drop(&mut self) {
        if !self.frames.is_empty() {
            let _ = self.take_off();
            // SAFETY: a live object.
            let _ = unsafe { self.compositor().Commit() };
        }
    }
}

// ------------------------------------------------------------------ what is on the sheet
/// Pixels to the right and down.
type Way = (i32, i32);

/// The text, the line numbers beside it, or all around them: the scrollbars. All places are as seen
/// from the scrolled window.
struct Part {
    /// None for what does not scroll.
    kind: Option<gtk::TextWindowType>,
    /// Where the text was before the scroll that GTK hears of just now.
    from: Cell<Option<Way>>,
    area: RefCell<Region>,
    /// The size of its surface on the card, and how far its pixels have moved there.
    ring: Cell<Way>,
    moved: Cell<Way>,
    /// What still has to be painted on the sheet.
    missing: RefCell<Region>,
}
impl Part {
    fn new(kind: Option<gtk::TextWindowType>) -> Self {
        Self {
            kind,
            from: Cell::new(None),
            area: RefCell::new(Region::create()),
            ring: Cell::new((1, 1)),
            moved: Cell::new((0, 0)),
            missing: RefCell::new(Region::create()),
        }
    }
    /// Nothing of it is on the sheet.
    fn begin(&self, area: Region) {
        // The card keeps pixels in tiles. At least one row of them is left for what comes in.
        let size = |n: i32| (n / 256 + 2) * 256;
        let (mut width, mut height) = (0, 0);
        for rect in rectangles(&area) {
            width = width.max(rect.x() + rect.width());
            height = height.max(rect.y() + rect.height());
        }
        self.ring.set((size(width), size(height)));
        self.moved.set((0, 0));
        self.missing.replace(area.copy());
        self.area.replace(area);
    }
    /// Where the pixel that is seen at `x`, `y` is on its surface.
    fn on_ring(&self, x: i32, y: i32) -> Way {
        let ((width, height), (right, down)) = (self.ring.get(), self.moved.get());
        ((x - right).rem_euclid(width), (y - down).rem_euclid(height))
    }
    /// It moves on by `way`.
    fn scroll(&self, way: Way) {
        let ((width, height), (x, y)) = (self.ring.get(), self.moved.get());
        self.moved.set((
            (x + way.0 % width).rem_euclid(width),
            (y + way.1 % height).rem_euclid(height),
        ));
        let area = self.area.borrow();
        let (strip, there) = (area.copy(), area.copy());
        // Farther than its size is as good as gone.
        let way = (way.0.clamp(-width, width), way.1.clamp(-height, height));
        there.translate(way.0, way.1);
        let _ = strip.subtract(&there);
        let missing = self.missing.borrow();
        missing.translate(way.0, way.1);
        let _ = missing.union(&strip);
        let _ = missing.intersect(&area);
    }
    /// It looks different in `region` now.
    fn change(&self, region: &Region) {
        let changed = region.copy();
        let _ = changed.intersect(&self.area.borrow());
        let _ = self.missing.borrow().union(&changed);
    }
    fn rows_missing(&self) -> i32 {
        let missing = self.missing.borrow();
        let rows = rectangles(&missing).map(|rect| rect.height()).sum();
        rows
    }
    /// What has to be painted now, because it is seen.
    fn take(&self, seen: &Region) -> Region {
        let missing = self.missing.borrow();
        let now = missing.copy();
        let _ = now.intersect(seen);
        let _ = missing.subtract(&now);
        now
    }
}

#[derive(Clone, Copy, PartialEq)]
enum State {
    /// GTK paints in the window.
    Away,
    /// The sheet is seen, and GTK does not paint what is on it.
    Shown,
    /// GTK paints in the window again, behind the sheet.
    Leaving,
}
/// A scrolled text view whose picture lies on a sheet while it moves.
#[derive(Clone)]
pub(crate) struct Layer(Rc<Inner>);
struct Inner {
    scroller: glib::WeakRef<gtk::ScrolledWindow>,
    view: glib::WeakRef<gtk::TextView>,
    parts: [Part; 3],
    sheet: RefCell<Option<Sheet>>,
    state: Cell<State>,
    /// When the text last moved, or GTK had painted all of it behind the sheet.
    since: Cell<Instant>,
    watched: Cell<bool>,
    /// When the sheet was last of use.
    used: Cell<Instant>,
    preparing: Cell<bool>,
    /// The next picture is made as soon as the scroll step is done, not by the frame clock.
    stepping: Cell<bool>,
    /// GTK is told to paint everything in the window. That changes nothing on the sheet.
    handing_over: Cell<bool>,
    behind: Cell<bool>,
    debug_flags: Cell<u32>,
}
/// Where a scrolled window and its text view are.
struct Spot {
    view: gtk::TextView,
    /// The one that the scrolled window paints in, and its corner there.
    window: gdk::Window,
    at: Way,
    size: Way,
    /// The view's own, and its corner in the scrolled window.
    own: gdk::Window,
    inside: Way,
}
/// See [`crate::glide::quietly`].
pub(crate) fn quietly<T>(change: impl FnOnce() -> T) -> T {
    let before = QUIET.replace(true);
    let result = change();
    QUIET.set(before);
    result
}
impl Layer {
    /// Put `view` into `scroller`.
    pub(crate) fn add(scroller: &gtk::ScrolledWindow, view: &gtk::TextView) -> Self {
        let inner = Rc::new(Inner {
            scroller: scroller.downgrade(),
            view: view.downgrade(),
            parts: [
                Part::new(Some(gtk::TextWindowType::Left)),
                Part::new(Some(gtk::TextWindowType::Text)),
                Part::new(None),
            ],
            sheet: RefCell::new(None),
            state: Cell::new(State::Away),
            since: Cell::new(Instant::now()),
            watched: Cell::new(false),
            used: Cell::new(Instant::now()),
            preparing: Cell::new(false),
            stepping: Cell::new(false),
            handing_over: Cell::new(false),
            behind: Cell::new(false),
            debug_flags: Cell::new(0),
        });
        // GTK's own handler comes with the view. One before it notes where the text is, and one
        // after it ends that: later on, a part that has to be painted as a whole is just that.
        let adjustments = [scroller.hadjustment(), scroller.vadjustment()];
        for adjustment in &adjustments {
            let inner = inner.clone();
            adjustment.connect_value_changed(move |_| {
                let origin = inner.view.upgrade().map(|view| origin(&view));
                inner.parts.iter().for_each(|part| part.from.set(origin));
            });
        }
        scroller.add(view);
        for adjustment in &adjustments {
            let inner = inner.clone();
            adjustment.connect_value_changed(move |_| {
                inner.parts.iter().for_each(|part| part.from.set(None));
            });
        }
        let i = inner.clone();
        view.connect_draw(move |_, _| {
            // GTK keeps a picture of the text and of some lines around it, to scroll by copying
            // from there. Here that only makes each picture take longer.
            i.debug_flags.set(gtk::debug_flags());
            gtk::set_debug_flags(gtk::debug_flags() | NO_PIXEL_CACHE);
            glib::Propagation::Proceed
        });
        let i = inner.clone();
        view.connect_local("draw", true, move |_| {
            gtk::set_debug_flags(i.debug_flags.get());
            Some(false.to_value())
        });
        let i = inner.clone();
        scroller.connect_local("draw", true, move |values| {
            if let Ok(cr) = values[1].get::<cairo::Context>() {
                i.painted(&cr);
            }
            Some(false.to_value())
        });
        let i = inner.clone();
        view.connect_motion_notify_event(move |_, _| {
            i.prepare();
            glib::Propagation::Proceed
        });
        let i = inner.clone();
        view.connect_key_press_event(move |_, _| {
            i.prepare();
            glib::Propagation::Proceed
        });
        let i = inner.clone();
        view.connect_unmap(move |_| i.end());
        if view.is_realized() {
            inner.watch();
        }
        let i = inner.clone();
        view.connect_realize(move |_| i.watch());
        Self(inner)
    }
    /// Scroll with `step`, and show the result at once.
    pub(crate) fn step(&self, step: impl FnOnce()) {
        self.0.stepping.set(true);
        step();
        self.0.stepping.set(false);
        self.0.paint();
    }
}
unsafe extern "C" fn invalidated(window: *mut GdkWindow, region: *mut cairo::ffi::cairo_region_t) {
    let listeners = LISTENERS.with_borrow(|listeners| listeners.get(&window).cloned());
    let region = Region::from_raw_borrow(region);
    for inner in listeners.iter().flatten().filter_map(Weak::upgrade) {
        inner.invalidated(window, &region);
    }
}
fn listen(window: &gdk::Window, inner: &Rc<Inner>) {
    let window: *mut GdkWindow = window.to_glib_none().0;
    LISTENERS.with_borrow_mut(|listeners| {
        let listeners = listeners.entry(window).or_default();
        listeners.push(Rc::downgrade(inner));
    });
    // SAFETY: a live window. GTK uses the handler for the windows of the parts of a text view and
    // for those in a viewport, and neither is one of the two that are listened to here.
    unsafe { gdk::ffi::gdk_window_set_invalidate_handler(window, Some(invalidated)) };
}
fn stop_listening(window: &gdk::Window, inner: &Rc<Inner>) {
    let window: *mut GdkWindow = window.to_glib_none().0;
    let last = LISTENERS.with_borrow_mut(|listeners| {
        let there = listeners.get_mut(&window)?;
        there.retain(|other| other.as_ptr() != Rc::as_ptr(inner));
        there.is_empty().then(|| listeners.remove(&window))
    });
    if last.is_some() {
        // SAFETY: as above.
        unsafe { gdk::ffi::gdk_window_set_invalidate_handler(window, None) };
    }
}
impl Inner {
    /// The view got its windows.
    fn watch(self: &Rc<Self>) {
        let Some(spot) = self.spot() else {
            return;
        };
        let windows = [spot.own, spot.window];
        windows.iter().for_each(|window| listen(window, self));
        // Everything but a glide is painted when GTK paints the window. It may be the window that
        // changed, too: something may have come in front of the text.
        let clock = spot.view.frame_clock();
        let handler = clock.as_ref().map(|clock| {
            let weak = Rc::downgrade(self);
            clock.connect_paint(move |_| {
                if let Some(inner) = weak.upgrade() {
                    inner.paint();
                }
            })
        });
        let once = Cell::new(Some((windows, clock.zip(handler))));
        let inner = self.clone();
        let handler = Rc::new(Cell::new(None));
        let own = handler.clone();
        handler.set(Some(spot.view.connect_unrealize(move |view| {
            inner.end();
            if let Some((windows, clock)) = once.take() {
                windows.iter().for_each(|w| stop_listening(w, &inner));
                if let Some((clock, handler)) = clock {
                    clock.disconnect(handler);
                }
            }
            if let Some(own) = own.take() {
                view.disconnect(own);
            }
        })));
    }
    fn spot(&self) -> Option<Spot> {
        let (scroller, view) = (self.scroller.upgrade()?, self.view.upgrade()?);
        let own = WidgetExt::window(&view)?;
        let window = scroller.window()?;
        let place = scroller.allocation();
        let at = if scroller.has_window() {
            (0, 0)
        } else {
            (place.x(), place.y())
        };
        let inside = area(&own, &window)?;
        Some(Spot {
            view,
            window,
            at,
            size: (place.width(), place.height()),
            own,
            inside: (inside.x() - at.0, inside.y() - at.1),
        })
    }
    /// GDK is about to note that `region` of `window` has to be painted.
    fn invalidated(self: &Rc<Self>, window: *mut GdkWindow, region: &Region) {
        // Mostly there is no sheet, and then only a scroll is of interest.
        let scrolls = self.parts.iter().any(|part| part.from.get().is_some());
        if self.handing_over.get() || !(scrolls || self.sheet.borrow().is_some()) {
            return;
        }
        let Some(spot) = self.spot() else {
            return;
        };
        let own: *mut GdkWindow = spot.own.to_glib_none().0;
        let (right, down) = if window == own {
            spot.inside
        } else {
            (-spot.at.0, -spot.at.1)
        };
        let changed = region.copy();
        changed.translate(right, down);
        let scrolled = (window == own).then(|| self.scrolled(&changed, &spot));
        match scrolled.flatten() {
            Some((part, way)) => {
                let area = region.rectangle(0);
                let near = way.0.unsigned_abs() < area.width() as u32
                    && way.1.unsigned_abs() < area.height() as u32;
                // Nothing on the screen could move along when it jumps farther.
                if self.state.get() != State::Shown && !(near && self.begin(&spot)) {
                    if self.sheet.borrow().is_some() {
                        part.scroll(way);
                    }
                    return;
                }
                part.scroll(way);
                self.since.set(Instant::now());
                self.used.set(Instant::now());
            }
            None if self.sheet.borrow().is_none() => return,
            None if QUIET.get() => {}
            None => self.parts.iter().for_each(|part| part.change(&changed)),
        }
        if self.state.get() == State::Away {
            return;
        }
        if self.state.get() == State::Shown {
            // What is in front of the text is in the window, and the text around it as well.
            let hidden =
                Region::create_rectangle(&RectangleInt::new(0, 0, spot.size.0, spot.size.1));
            for rect in in_front(&spot) {
                let _ = hidden.subtract_rectangle(&rect);
            }
            hidden.translate(-right, -down);
            let _ = region.subtract(&hidden);
        }
        if !self.stepping.get() {
            if let Some(clock) = spot.view.frame_clock() {
                clock.request_phase(gdk::FrameClockPhase::PAINT);
            }
        }
    }
    /// The part whose pixels move, and how far, if that is why GTK wants to paint `region`.
    fn scrolled(&self, region: &Region, spot: &Spot) -> Option<(&Part, Way)> {
        for part in self.parts.iter().filter(|part| part.from.get().is_some()) {
            let place = part.kind.map(|kind| spot.part(kind));
            if place.is_none_or(|place| place.is_empty() || place != *region) {
                continue;
            }
            let to = origin(&spot.view);
            let from = part.from.take().unwrap_or(to);
            let way = (to.0 - from.0, to.1 - from.1);
            if self.sheet.borrow().is_none() {
                part.area.replace(region.copy());
            }
            return (way != (0, 0) && *part.area.borrow() == *region).then_some((part, way));
        }
        None
    }
    /// Get a sheet. Nothing is on it yet.
    fn get_sheet(self: &Rc<Self>, spot: &Spot) -> bool {
        if self.sheet.borrow().as_ref().is_some_and(|s| s.fits(spot)) {
            return true;
        }
        let sheet = Sheet::new(spot);
        let there = sheet.is_some();
        if self.sheet.replace(sheet).is_none() && there {
            self.keep(KEEP);
        }
        for (part, area) in self.parts.iter().zip(spot.areas(&self.parts)) {
            part.begin(area);
        }
        there
    }
    /// Take the sheet away when it has not been of use for long enough.
    fn keep(self: &Rc<Self>, time: Duration) {
        let weak = Rc::downgrade(self);
        glib::timeout_add_local_once(time, move || {
            let Some(inner) = weak.upgrade().filter(|i| i.sheet.borrow().is_some()) else {
                return;
            };
            let left = KEEP.saturating_sub(inner.used.get().elapsed());
            if left.is_zero() && inner.state.get() == State::Away {
                inner.sheet.take();
            } else {
                inner.keep(left.max(REST));
            }
        });
    }
    /// The pointer moves over the text, or a key was pressed there: a scroll may come next. All of
    /// the text has to be on the sheet then, and painting it takes longer than a refresh.
    fn prepare(self: &Rc<Self>) {
        self.used.set(Instant::now());
        if self.preparing.get() || self.state.get() != State::Away {
            return;
        }
        if self.sheet.borrow().is_some() && self.parts.iter().all(|p| p.rows_missing() <= STRIP) {
            return;
        }
        if !self.spot().is_some_and(|spot| self.get_sheet(&spot)) {
            return;
        }
        self.preparing.set(true);
        let weak = Rc::downgrade(self);
        glib::idle_add_local_full(glib::Priority::LOW, move || {
            let inner = weak.upgrade();
            let more = inner.as_ref().is_some_and(|inner| inner.prepare_strip());
            if let Some(inner) = inner.filter(|_| !more) {
                inner.preparing.set(false);
            }
            more.into()
        });
    }
    /// Paint one more strip while nothing moves. False if there is nothing to do.
    fn prepare_strip(&self) -> bool {
        let first = self.parts.iter().filter_map(|part| {
            let missing = part.missing.borrow();
            let first = rectangles(&missing).map(|rect| rect.y()).min();
            first
        });
        let Some((y, spot)) = first.min().zip(self.ready_to_paint()) else {
            return false;
        };
        if self.state.get() != State::Away {
            return false;
        }
        let strip = Region::create_rectangle(&RectangleInt::new(0, y, spot.size.0, STRIP));
        let mut painted = self.fill(&spot, &strip).is_some();
        if let Some(sheet) = self.sheet.borrow().as_ref().filter(|_| painted) {
            // SAFETY: a live object.
            painted = unsafe { sheet.compositor().Commit() }.is_ok();
        }
        if !painted {
            self.end();
        }
        painted
    }
    /// The sheet comes in front of the window. False if there is none.
    fn begin(self: &Rc<Self>, spot: &Spot) -> bool {
        if !self.get_sheet(spot) {
            return false;
        }
        self.state.set(State::Shown);
        // It will not be painted in the window.
        spot.own.update_area();
        if !self.watched.replace(true) {
            let weak = Rc::downgrade(self);
            glib::timeout_add_local(HANDOVER / 2, move || match weak.upgrade() {
                Some(inner) => inner.look(),
                None => glib::ControlFlow::Break,
            });
        }
        true
    }
    /// From time to time, as long as the sheet is seen.
    fn look(&self) -> glib::ControlFlow {
        let past = self.since.get().elapsed();
        match self.state.get() {
            State::Shown if past >= REST => self.leave(),
            State::Leaving if past >= HANDOVER => {
                self.state.set(State::Away);
                if let Some(sheet) = &mut *self.sheet.borrow_mut() {
                    let _ = sheet.take_off();
                    let _ = sheet.show(&self.parts);
                }
            }
            _ => {}
        }
        if self.state.get() != State::Away {
            return glib::ControlFlow::Continue;
        }
        self.watched.set(false);
        glib::ControlFlow::Break
    }
    /// The text has come to rest: GTK paints it in the window, behind the sheet.
    fn leave(&self) {
        let Some(scroller) = self.scroller.upgrade() else {
            return;
        };
        let top = scroller.toplevel().and_then(|top| top.window());
        self.state.set(State::Leaving);
        self.behind.set(false);
        self.handing_over.set(true);
        scroller.queue_draw();
        self.handing_over.set(false);
        if let Some(top) = top {
            // SAFETY: a live window, on the GTK thread and not while it is being painted.
            unsafe { gdk::ffi::gdk_window_process_updates(top.to_glib_none().0, 1) };
        }
        self.since.set(Instant::now());
        if !self.behind.get() {
            // The window is not painted just now. Once more, later.
            self.state.set(State::Shown);
        }
    }
    /// Everything was painted with `cr`.
    fn painted(&self, cr: &cairo::Context) {
        if self.state.get() != State::Leaving || self.behind.get() {
            return;
        }
        let Some(spot) = self.spot() else {
            return;
        };
        let Some((top, at)) = native(&spot.window) else {
            return;
        };
        if let Some((painted, seen)) = painted_in(cr, &top).zip(spot.seen()) {
            seen.translate(at.0 + spot.at.0, at.1 + spot.at.1);
            let _ = seen.subtract(&painted);
            self.behind.set(seen.is_empty());
        }
    }
    /// Take the sheet away at once, and GTK paints everything.
    fn end(&self) {
        let shown = self.state.replace(State::Away) == State::Shown;
        self.sheet.take();
        if let Some(scroller) = self.scroller.upgrade().filter(|_| shown) {
            scroller.queue_draw();
        }
    }
    /// Bring the sheet up to date.
    fn paint(&self) {
        if self.state.get() != State::Away && self.paint_sheet().is_none() {
            self.end();
        }
    }
    /// Where everything is now, if it can be painted.
    fn ready_to_paint(&self) -> Option<Spot> {
        let scroller = self.scroller.upgrade().filter(|s| s.is_drawable())?;
        // What moves along with the text has to be in its place in the same picture.
        if let Some(top) = scroller.toplevel()?.downcast_ref::<gtk::Container>() {
            top.check_resize();
        }
        let spot = self.spot()?;
        if !self.sheet.borrow().as_ref()?.fits(&spot) {
            return None;
        }
        for (part, area) in self.parts.iter().zip(spot.areas(&self.parts)) {
            if area != *part.area.borrow() {
                part.begin(area);
            }
        }
        Some(spot)
    }
    fn paint_sheet(&self) -> Option<()> {
        let spot = self.ready_to_paint()?;
        let seen = spot.seen()?;
        for rect in in_front(&spot) {
            seen.subtract_rectangle(&rect).ok()?;
        }
        self.fill(&spot, &seen)?;
        let mut frames = Vec::new();
        for (index, part) in self.parts.iter().enumerate() {
            let area = part.area.borrow().copy();
            area.intersect(&seen).ok()?;
            frames.extend(rectangles(&area).map(|rect| (index, rect)));
        }
        let mut sheet = self.sheet.borrow_mut();
        let sheet = sheet.as_mut()?;
        let shown = sheet
            .frame(&frames, &spot)
            .and_then(|()| sheet.show(&self.parts));
        shown.map_err(|_| lose_card()).ok()
    }
    /// Paint what is missing in `seen`.
    fn fill(&self, spot: &Spot, seen: &Region) -> Option<()> {
        let scroller = self.scroller.upgrade()?;
        let missing = self.parts.each_ref().map(|part| {
            let missing = part.take(seen);
            rectangles(&missing).collect::<Vec<_>>()
        });
        // Not while the sheet is borrowed: lines may be measured only when they are painted.
        let picture = self.sheet.borrow().as_ref()?.picture.clone();
        let (text, around) = (missing[..2].concat(), &missing[2]);
        for (rects, widget, at) in [
            (&text, spot.view.upcast_ref::<gtk::Widget>(), spot.inside),
            (around, scroller.upcast_ref(), (0, 0)),
        ] {
            if rects.is_empty() {
                continue;
            }
            let cr = cairo::Context::new(&picture).ok()?;
            for rect in rects {
                let [x, y, width, height] =
                    [rect.x(), rect.y(), rect.width(), rect.height()].map(f64::from);
                cr.rectangle(x, y, width, height);
            }
            cr.clip();
            paint_around(&scroller, &cr);
            cr.translate(at.0.into(), at.1.into());
            widget.draw(&cr);
        }
        picture.flush();
        let mut sheet = self.sheet.borrow_mut();
        let sheet = sheet.as_mut()?;
        for (index, rects) in missing.iter().enumerate() {
            for rect in rects {
                let done = sheet.hand_over(index, &self.parts[index], rect);
                done.map_err(|_| lose_card()).ok()?;
            }
        }
        Some(())
    }
}
impl Spot {
    /// Where a part of the view is.
    fn part(&self, kind: gtk::TextWindowType) -> Region {
        let window = TextViewExt::window(&self.view, kind);
        match window.and_then(|window| area(&window, &self.own)) {
            Some(area) => Region::create_rectangle(&moved_by(&area, self.inside)),
            None => Region::create(),
        }
    }
    /// Where all parts are. The last one is what the others leave.
    fn areas(&self, parts: &[Part; 3]) -> [Region; 3] {
        let rest = Region::create_rectangle(&RectangleInt::new(0, 0, self.size.0, self.size.1));
        parts.each_ref().map(|part| match part.kind {
            Some(kind) => {
                let area = self.part(kind);
                let _ = rest.subtract(&area);
                area
            }
            None => rest.copy(),
        })
    }
    /// What the windows around it leave of the scrolled window.
    fn seen(&self) -> Option<Region> {
        let seen = self.window.clip_region()?;
        seen.translate(-self.at.0, -self.at.1);
        let all = RectangleInt::new(0, 0, self.size.0, self.size.1);
        seen.intersect_rectangle(&all).ok()?;
        Some(seen)
    }
}
fn rectangles(region: &Region) -> impl Iterator<Item = RectangleInt> + '_ {
    (0..region.num_rectangles()).map(|i| region.rectangle(i))
}
fn moved_by(rect: &RectangleInt, way: Way) -> RectangleInt {
    let (x, y) = (rect.x() + way.0, rect.y() + way.1);
    RectangleInt::new(x, y, rect.width(), rect.height())
}
/// Where the text begins, as seen from its part of the view.
fn origin(view: &gtk::TextView) -> Way {
    view.buffer_to_window_coords(gtk::TextWindowType::Text, 0, 0)
}
/// The window on the screen that `window` is in, and where it is there.
fn native(window: &gdk::Window) -> Option<(gdk::Window, Way)> {
    let mut window = window.clone();
    let mut at = (0, 0);
    while !window.has_native() {
        let (x, y) = window.position();
        at = (at.0 + x, at.1 + y);
        window = window.parent()?;
    }
    Some((window, at))
}
/// The rectangle of `window`, as seen from `outer`, one of the windows around it.
fn area(window: &gdk::Window, outer: &gdk::Window) -> Option<RectangleInt> {
    let (width, height) = (window.width(), window.height());
    let mut window = window.clone();
    let mut at = (0, 0);
    while window != *outer {
        let (x, y) = window.position();
        at = (at.0 + x, at.1 + y);
        window = window.parent()?;
    }
    Some(RectangleInt::new(at.0, at.1, width, height))
}
/// What is painted with `cr`, if that is a picture for the window `top`.
fn painted_in(cr: &cairo::Context, top: &gdk::Window) -> Option<Region> {
    // SAFETY: a live context. The result belongs to GDK, or is null for a picture of another kind.
    let context: Option<gdk::DrawingContext> =
        unsafe { from_glib_none(gdk::ffi::gdk_cairo_get_drawing_context(cr.to_raw_none())) };
    let context = context.filter(|context| context.window().as_ref() == Some(top))?;
    context.clip().map(|clip| clip.copy())
}
/// All that may be in front of the scrolled window, as seen from there.
fn in_front(spot: &Spot) -> Vec<RectangleInt> {
    let mut found = Vec::new();
    let mut inner = spot.own.clone();
    let mut at = (-spot.inside.0, -spot.inside.1);
    while !inner.has_native() {
        let Some(outer) = inner.parent() else {
            break;
        };
        let (x, y) = inner.position();
        at = (at.0 + x, at.1 + y);
        // The topmost comes first.
        for window in outer.peek_children() {
            if window == inner {
                break;
            }
            if window.is_visible() && !window.is_input_only() {
                let (x, y) = window.position();
                found.push(moved_by(&reach(&window), (x - at.0, y - at.1)));
            }
        }
        inner = outer;
    }
    found
}
/// All that is painted for `window`, as seen from its corner. The shadow of what is in it lies around
/// it: the windows in a window of the screen do not cut off anything.
fn reach(window: &gdk::Window) -> RectangleInt {
    let mut data = std::ptr::null_mut();
    // SAFETY: a live window. Its data is the widget that it belongs to, or null.
    let widget: Option<gtk::Widget> = unsafe {
        gdk::ffi::gdk_window_get_user_data(window.to_glib_none().0, &mut data);
        from_glib_none(data.cast::<gtk::ffi::GtkWidget>())
    };
    let mut all = gdk::Rectangle::new(0, 0, window.width(), window.height());
    if let Some(container) = widget.and_downcast::<gtk::Container>() {
        container.forall(|child| {
            if child.is_drawable() && child.parent_window().as_ref() == Some(window) {
                all = all.union(&child.clip());
            }
        });
    }
    RectangleInt::new(all.x(), all.y(), all.width(), all.height())
}
/// The backgrounds of all that `scroller` is in: it may be see-through, and the text too.
fn paint_around(scroller: &gtk::ScrolledWindow, cr: &cairo::Context) {
    let mut around = Vec::new();
    let mut widget = Some(scroller.clone().upcast::<gtk::Widget>());
    while let Some(outer) = widget {
        widget = outer.parent();
        around.push(outer);
    }
    for widget in around.iter().rev() {
        if let Some((x, y)) = widget.translate_coordinates(scroller, 0, 0) {
            let (width, height) = (widget.allocated_width(), widget.allocated_height());
            let [x, y, width, height] = [x, y, width, height].map(f64::from);
            gtk::render_background(&widget.style_context(), cr, x, y, width, height);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIDTH: i32 = 24;
    const HEIGHT: i32 = 40;

    /// A window with a scrolled text and things in front of it, and what lies on the sheet.
    struct Model {
        part: Part,
        /// Where the text is.
        origin: Way,
        /// How often each place of the text was changed.
        text: HashMap<Way, u32>,
        in_front: Vec<RectangleInt>,
        sheet: HashMap<Way, u64>,
    }
    impl Model {
        /// What belongs there.
        fn pixel(&self, x: i32, y: i32) -> u64 {
            let (x, y) = (x - self.origin.0, y - self.origin.1);
            let changes = self.text.get(&(x, y)).copied().unwrap_or(0);
            ((x + 1000) as u64) << 40 | ((y + 1000) as u64) << 20 | u64::from(changes)
        }
        fn scroll(&mut self, way: Way) {
            self.origin = (self.origin.0 + way.0, self.origin.1 + way.1);
            self.part.scroll(way);
        }
        fn paint(&mut self) {
            let seen = Region::create_rectangle(&RectangleInt::new(0, 0, WIDTH, HEIGHT));
            for rect in &self.in_front {
                seen.subtract_rectangle(rect).unwrap();
            }
            let now = self.part.take(&seen);
            let area = self.part.area.borrow().copy();
            for y in 0..HEIGHT {
                for x in 0..WIDTH {
                    let place = self.part.on_ring(x, y);
                    if now.contains_point(x, y) {
                        assert!(area.contains_point(x, y));
                        self.sheet.insert(place, self.pixel(x, y));
                    }
                    if seen.contains_point(x, y) && area.contains_point(x, y) {
                        let there = self.sheet.get(&place).copied();
                        assert_eq!(there, Some(self.pixel(x, y)), "at {x}, {y}");
                    }
                }
            }
        }
    }
    /// Scrolls, edits and things in front of the text in any order leave the right pixels.
    #[test]
    fn the_sheet_shows_what_belongs_there() {
        let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
        let mut random = |below: i32| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % below as u64) as i32
        };
        for _ in 0..60 {
            let mut model = Model {
                part: Part::new(Some(gtk::TextWindowType::Text)),
                origin: (0, 0),
                text: HashMap::new(),
                in_front: Vec::new(),
                sheet: HashMap::new(),
            };
            let area = RectangleInt::new(3, 2, WIDTH - 5, HEIGHT - 4);
            model.part.begin(Region::create_rectangle(&area));
            model.paint();
            for _ in 0..60 {
                let (x, y) = (random(WIDTH), random(HEIGHT));
                let rect = RectangleInt::new(x, y, 1 + random(8), 1 + random(6));
                match random(8) {
                    0..=2 => model.scroll((0, random(19) - 9)),
                    3 => model.scroll((random(9) - 4, 0)),
                    // Farther than its size.
                    4 => model.scroll((0, HEIGHT + random(9))),
                    // Some text is another one now.
                    5 => {
                        for y in rect.y()..rect.y() + rect.height() {
                            for x in rect.x()..rect.x() + rect.width() {
                                let place = (x - model.origin.0, y - model.origin.1);
                                *model.text.entry(place).or_default() += 1;
                            }
                        }
                        model.part.change(&Region::create_rectangle(&rect));
                    }
                    // Something comes in front of it, or goes.
                    6 if model.in_front.len() < 3 => model.in_front.push(rect),
                    6 => {
                        model.in_front.remove(0);
                    }
                    _ => model.paint(),
                }
            }
            model.paint();
        }
    }
    /// A scroll of a few pixels leaves just that strip to paint.
    #[test]
    fn only_the_strip_is_painted() {
        let part = Part::new(Some(gtk::TextWindowType::Text));
        let area = RectangleInt::new(0, 0, 100, 1000);
        let all = Region::create_rectangle(&area);
        part.begin(all.copy());
        assert_eq!(part.take(&all), all);
        part.scroll((0, -30));
        // Once more, before the first one was painted.
        part.scroll((0, -30));
        let strip = part.take(&all);
        assert_eq!(strip.num_rectangles(), 1);
        assert_eq!(strip.rectangle(0), RectangleInt::new(0, 940, 100, 60));
        assert!(part.take(&all).is_empty());
    }
    /// However far it is, no pixel that is seen shares its place with another one.
    #[test]
    fn a_long_way_goes_in_circles() {
        let part = Part::new(Some(gtk::TextWindowType::Text));
        let area = RectangleInt::new(40, 0, 300, 1000);
        part.begin(Region::create_rectangle(&area));
        let (width, height) = part.ring.get();
        assert!(width >= 340 + 100 && height >= 1000 + 100);
        for way in [
            -30,
            900_000,
            i32::MIN,
            i32::MAX,
            i32::MIN,
            17,
            -1_000_000_000,
        ] {
            part.scroll((way / 7, way));
            let ((x, y), (right, bottom)) = (part.on_ring(40, 0), part.on_ring(339, 999));
            assert_eq!((right - x).rem_euclid(width), 299);
            assert_eq!((bottom - y).rem_euclid(height), 999);
        }
        // Nothing is left of it after such a way.
        let all = Region::create_rectangle(&area);
        assert_eq!(part.take(&all), all);
    }
}
