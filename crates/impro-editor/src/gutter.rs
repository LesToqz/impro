//! Line numbers beside the visible text, and the marks of the caret's line and of its bracket.
//!
//! The numbers are painted along with the text, into the window that GTK keeps for them beside it.
//! As a widget of their own they had to be put in place anew after each scroll step, and that made
//! GTK lay out the window and paint it a second time.
use gtk::prelude::*;
use impro_core::themes::UiColors;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
pub const BRACKET_RANGE: i32 = 20_000;
pub const PADDING_LEFT: i32 = 10;
pub const PADDING_RIGHT: i32 = 24;
pub fn digits_for(lines: i32) -> i32 {
    lines.max(1).to_string().len().max(3) as i32
}
pub fn valid_color(value: &str) -> bool {
    gdk::RGBA::parse(value).is_ok()
}
pub fn find_match(text: &str, index: usize) -> Option<usize> {
    let c = text.chars().nth(index)?;
    let (other, forward) = match c {
        '(' => (')', true),
        '[' => (']', true),
        '{' => ('}', true),
        ')' => ('(', false),
        ']' => ('[', false),
        '}' => ('{', false),
        _ => return None,
    };
    let mut depth = 0;
    if forward {
        for (i, ch) in text.chars().enumerate().skip(index) {
            if ch == c {
                depth += 1;
            } else if ch == other {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
        }
    } else {
        let end = text
            .char_indices()
            .nth(index)
            .map(|(i, c)| i + c.len_utf8())?;
        for (i, ch) in text[..end].chars().rev().enumerate() {
            if ch == c {
                depth += 1;
            } else if ch == other {
                depth -= 1;
                if depth == 0 {
                    return Some(index - i);
                }
            }
        }
    }
    None
}
pub fn layout_for(view: &gtk::TextView, text: &str) -> pango::Layout {
    let layout = view.create_pango_layout(Some(text));
    let font: pango::FontDescription = view.style_context().font(gtk::StateFlags::NORMAL);
    layout.set_font_description(Some(&font));
    layout
}
/// The font a gutter label resolves to: a throwaway label with the same
/// low-priority fallback rule (the view's family, 12px) beneath the screen's
/// rules, so an explicit interface family (`* {font-family}`) wins exactly as
/// it does for the labels of the reference gutter. The 12 pixels go with text of
/// the usual size; `size` is the one of the text in points.
fn label_font(view: &gtk::TextView, size: i32) -> pango::FontDescription {
    let family = view
        .style_context()
        .font(gtk::StateFlags::NORMAL)
        .family()
        .map(|f| f.to_string())
        .unwrap_or_default();
    let provider = gtk::CssProvider::new();
    let css = format!(
        "label.impro-gutter-num {{font-family: \"{}\"; font-size: 12px; font-feature-settings: \"tnum\";}}",
        family.replace('\\', "\\\\").replace('"', "\\\"")
    );
    let _ = provider.load_from_data(impro_ui::scale::css(&css).as_bytes());
    let label = gtk::Label::new(None);
    let context = label.style_context();
    context.add_class("impro-gutter-num");
    context.add_provider(&provider, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION - 1);
    let mut font = context.font(gtk::StateFlags::NORMAL);
    let zoom = f64::from(size) / f64::from(crate::DEFAULT_FONT_SIZE);
    font.set_absolute_size(12.0 * zoom * impro_ui::scale::factor() * pango::SCALE as f64);
    font
}
fn caret_line(buffer: &gtk::TextBuffer) -> i32 {
    let caret = buffer.get_insert().expect("buffer insert mark");
    buffer.iter_at_mark(&caret).line()
}
/// A drawn row in viewport coordinates, exposed for geometry/accessibility adapters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GutterRow {
    pub line: i32,
    pub y: i32,
    pub height: i32,
    pub active: bool,
}
/// A bracket next to the caret and its partner, if both are near enough.
fn bracket_pair(buffer: &gtk::TextBuffer, caret: &gtk::TextIter) -> Option<[i32; 2]> {
    for back in [false, true] {
        let mut here = *caret;
        if back && !here.backward_char() {
            continue;
        }
        let Some(c) = here.char().filter(|c| "()[]{}".contains(*c)) else {
            continue;
        };
        let mut a = here;
        let mut z = here;
        if "([{".contains(c) {
            z.forward_chars(BRACKET_RANGE);
        } else {
            a.backward_chars(BRACKET_RANGE);
            z.forward_char();
        }
        let text = buffer.text(&a, &z, true).unwrap_or_default();
        let index = (here.offset() - a.offset()) as usize;
        if let Some(other) = find_match(&text, index) {
            return Some([here.offset(), a.offset() + other as i32]);
        }
    }
    None
}
type Range = (gtk::TextIter, gtk::TextIter);
/// Where a tag is. It is only moved if it has to go elsewhere: GTK measures and paints all lines
/// again that a tag is taken from or given to, and the caret stays in its line for most keys.
struct Place {
    tag: gtk::TextTag,
    ends: [gtk::TextMark; 2],
    shown: Cell<bool>,
}
impl Place {
    fn now(&self, buffer: &gtk::TextBuffer) -> Range {
        let [a, z] = &self.ends;
        (buffer.iter_at_mark(a), buffer.iter_at_mark(z))
    }
    /// The tag is there, and on all of it: text typed at its very beginning does not get the tag.
    fn is(&self, buffer: &gtk::TextBuffer, range: Option<Range>) -> bool {
        self.shown.get()
            && range == Some(self.now(buffer))
            && range
                .is_some_and(|(a, z)| a.starts_tag(Some(&self.tag)) && z.ends_tag(Some(&self.tag)))
    }
    fn leave(&self, buffer: &gtk::TextBuffer, range: Option<Range>) {
        if !self.is(buffer, range) && self.shown.replace(false) {
            let (a, z) = self.now(buffer);
            buffer.remove_tag(&self.tag, &a, &z);
        }
    }
    fn take(&self, buffer: &gtk::TextBuffer, range: Option<Range>) {
        if let Some((a, z)) = range.filter(|_| !self.shown.replace(true)) {
            let [from, to] = &self.ends;
            buffer.move_mark(from, &a);
            buffer.move_mark(to, &z);
            buffer.apply_tag(&self.tag, &a, &z);
        }
    }
}
#[derive(Clone)]
pub struct ViewChrome(Rc<Inner>);
struct Inner {
    view: glib::WeakRef<gtk::TextView>,
    buffer: glib::WeakRef<gtk::TextBuffer>,
    pub line_tag: gtk::TextTag,
    pub bracket_tag: gtk::TextTag,
    /// The caret's line, a bracket next to the caret, and its partner.
    places: [Place; 3],
    colors: RefCell<UiColors>,
    foreground: Cell<gdk::RGBA>,
    active_foreground: Cell<gdk::RGBA>,
    line_numbers: Cell<bool>,
    highlight_line: Cell<bool>,
    font_size: Cell<i32>,
    font_family: RefCell<Option<String>>,
    digits: Cell<i32>,
    width: Cell<i32>,
    measured: Cell<i32>,
    layouts: RefCell<Vec<pango::Layout>>,
    digit_width: Cell<i32>,
    provider: gtk::CssProvider,
    refreshing: Cell<bool>,
    /// The caret's line, whose number stands out, and how many lines there are.
    active: Cell<i32>,
    lines: Cell<i32>,
    painted_lines: Cell<usize>,
    rows: RefCell<[GutterRow; 1024]>,
    destroyed: Cell<bool>,
}
impl ViewChrome {
    pub fn new(view: &gtk::TextView, colors: &UiColors) -> Self {
        let buffer = view.buffer().expect("text view buffer");
        let line_tag = gtk::TextTag::new(Some("impro-current-line"));
        let bracket_tag = gtk::TextTag::new(Some("impro-bracket"));
        buffer.tag_table().expect("buffer tag table").add(&line_tag);
        buffer
            .tag_table()
            .expect("buffer tag table")
            .add(&bracket_tag);
        line_tag.set_priority(0);
        let provider = gtk::CssProvider::new();
        view.style_context()
            .add_provider(&provider, gtk::STYLE_PROVIDER_PRIORITY_USER);
        let default = impro_core::themes::get_theme(Some("dark-plus"))
            .chrome
            .clone();
        let fallback = gdk::RGBA::parse("#858585").expect("constant color");
        let mark = || {
            buffer
                .create_mark(None, &buffer.start_iter(), true)
                .expect("buffer mark")
        };
        let places = [&line_tag, &bracket_tag, &bracket_tag].map(|tag| Place {
            tag: tag.clone(),
            ends: [mark(), mark()],
            shown: Cell::new(false),
        });
        let this = Self(Rc::new(Inner {
            view: view.downgrade(),
            buffer: buffer.downgrade(),
            line_tag,
            bracket_tag,
            places,
            colors: RefCell::new(default),
            foreground: Cell::new(fallback),
            active_foreground: Cell::new(fallback),
            line_numbers: Cell::new(true),
            highlight_line: Cell::new(true),
            font_size: Cell::new(11),
            font_family: RefCell::new(None),
            digits: Cell::new(0),
            width: Cell::new(0),
            measured: Cell::new(0),
            layouts: RefCell::new(Vec::new()),
            digit_width: Cell::new(8),
            provider,
            refreshing: Cell::new(false),
            active: Cell::new(0),
            lines: Cell::new(buffer.line_count()),
            painted_lines: Cell::new(0),
            rows: RefCell::new([GutterRow::default(); 1024]),
            destroyed: Cell::new(false),
        }));
        // After GTK has drawn the backgrounds and the text.
        let weak = Rc::downgrade(&this.0);
        view.connect_local("draw", true, move |values| {
            if let (Some(i), Ok(cr)) = (weak.upgrade(), values[1].get::<cairo::Context>()) {
                Self(i).draw(&cr);
            }
            Some(false.to_value())
        });
        let weak = Rc::downgrade(&this.0);
        buffer.connect_changed(move |_| {
            if let Some(i) = weak.upgrade() {
                let h = Self(i);
                h.update_width();
                h.refresh_tags();
                h.lines_changed();
            }
        });
        let weak = Rc::downgrade(&this.0);
        buffer.connect_mark_set(move |b, _, mark| {
            if mark == &b.get_insert().expect("buffer insert mark")
                || Some(mark) == b.selection_bound().as_ref()
            {
                if let Some(i) = weak.upgrade() {
                    let h = Self(i);
                    h.refresh_tags();
                    h.caret_moved();
                }
            }
        });
        let weak = Rc::downgrade(&this.0);
        view.connect_style_updated(move |_| {
            if let Some(i) = weak.upgrade() {
                let h = Self(i);
                h.rebuild_layouts();
                h.refresh_colors();
                h.update_width();
            }
        });
        // A click on a number selects its line.
        let weak = Rc::downgrade(&this.0);
        view.connect_button_press_event(move |view, event| {
            let left = TextViewExt::window(view, gtk::TextWindowType::Left);
            if event.button() != 1 || left.is_none() || event.window() != left {
                return glib::Propagation::Proceed;
            }
            if let Some(b) = weak.upgrade().and_then(|i| i.buffer.upgrade()) {
                let y = event.position().1 as i32;
                let (_, y) = view.window_to_buffer_coords(gtk::TextWindowType::Left, 0, y);
                let (first, _) = view.line_at_y(y);
                let mut last = first;
                if !last.forward_line() {
                    last = b.end_iter();
                }
                b.select_range(&last, &first);
                view.grab_focus();
            }
            glib::Propagation::Stop
        });
        let weak = Rc::downgrade(&this.0);
        view.connect_destroy(move |_| {
            if let Some(i) = weak.upgrade() {
                Self(i).destroy();
            }
        });
        this.apply(colors);
        this.set_font_size(11);
        this.refresh_tags();
        this
    }
    pub fn width(&self) -> i32 {
        self.0.width.get()
    }
    /// Width and height of a digit of the line numbers.
    pub fn digit_size(&self) -> (i32, i32) {
        let layouts = self.0.layouts.borrow();
        layouts.first().map_or((0, 0), |digit| digit.pixel_size())
    }
    pub fn painted_lines(&self) -> usize {
        self.0.painted_lines.get()
    }
    pub fn painted_rows(&self) -> Vec<GutterRow> {
        self.0.rows.borrow()[..self.0.painted_lines.get().min(1024)].to_vec()
    }
    pub fn line_tag(&self) -> gtk::TextTag {
        self.0.line_tag.clone()
    }
    pub fn bracket_tag(&self) -> gtk::TextTag {
        self.0.bracket_tag.clone()
    }
    pub fn colors(&self) -> UiColors {
        self.0.colors.borrow().clone()
    }
    pub fn provider(&self) -> gtk::CssProvider {
        self.0.provider.clone()
    }
    pub fn set_line_numbers(&self, enabled: bool) {
        self.0.line_numbers.set(enabled);
        self.update_width();
        self.update_labels();
    }
    pub fn set_highlight_line(&self, enabled: bool) {
        self.0.highlight_line.set(enabled);
        self.refresh_tags();
    }
    pub fn set_font_size(&self, size: i32) {
        let family = self.0.font_family.borrow().clone();
        self.set_font(size, family.as_deref());
    }
    pub fn set_font_family(&self, family: Option<&str>) {
        self.set_font(self.0.font_size.get(), family);
    }
    /// GTK measures all of the text again for this.
    pub fn set_font(&self, size: i32, family: Option<&str>) {
        self.0.font_size.set(size);
        self.0.font_family.replace(family.map(str::to_owned));
        self.load_css();
        self.rebuild_layouts();
        self.update_width();
    }
    fn load_css(&self) {
        let family = self.0.font_family.borrow().clone();
        let family = family
            .map(|s| {
                let families = impro_core::platform::with_fallbacks(&s);
                format!(
                    "font-family: \"{}\";",
                    families.replace('\\', "\\\\").replace('"', "\\\"")
                )
            })
            .unwrap_or_default();
        let _=self.0.provider.load_from_data(format!("textview, textview text {{font-size: {}pt; {family}}} textview border.left {{background-color: transparent; border: 0;}}",self.0.font_size.get()).as_bytes());
    }
    pub fn apply(&self, colors: &UiColors) {
        {
            let mut current = self.0.colors.borrow_mut();
            for (k, v) in colors {
                if current.contains_key(k) && valid_color(v) {
                    current.insert(k.clone(), v.clone());
                }
            }
        }
        let current = self.colors();
        if let Some(c) = current.get("current_line_bg") {
            self.0.line_tag.set_paragraph_background(Some(c));
        }
        if let Some(c) = current.get("bracket_bg") {
            self.0.bracket_tag.set_background(Some(c));
        }
        self.refresh_colors();
        self.update_labels();
    }
    fn refresh_colors(&self) {
        let colors = self.colors();
        let theme = impro_ui::current_theme();
        let foreground = theme
            .as_ref()
            .and_then(|t| t.ui.get("faint"))
            .or_else(|| colors.get("gutter_fg"));
        let active = theme
            .as_ref()
            .and_then(|t| t.ui.get("muted"))
            .or_else(|| colors.get("gutter_fg_active"));
        if let Some(c) = foreground.and_then(|s| gdk::RGBA::parse(s).ok()) {
            self.0.foreground.set(c);
        }
        if let Some(c) = active.and_then(|s| gdk::RGBA::parse(s).ok()) {
            self.0.active_foreground.set(c);
        }
    }
    fn rebuild_layouts(&self) {
        let Some(view) = self.0.view.upgrade() else {
            return;
        };
        let font = label_font(&view, self.0.font_size.get());
        let tabular = pango::AttrList::new();
        tabular.insert(pango::AttrFontFeatures::new("tnum"));
        let layouts: Vec<_> = (0..10)
            .map(|d| {
                let l = view.create_pango_layout(Some(&d.to_string()));
                l.set_font_description(Some(&font));
                l.set_attributes(Some(&tabular));
                l
            })
            .collect();
        self.0.digit_width.set(layouts[0].pixel_size().0);
        self.0.layouts.replace(layouts);
        self.0.digits.set(0);
    }
    pub fn update_width(&self) {
        let (Some(v), Some(b)) = (self.0.view.upgrade(), self.0.buffer.upgrade()) else {
            return;
        };
        let digits = digits_for(b.line_count());
        if self.0.layouts.borrow().is_empty() {
            self.rebuild_layouts();
        }
        if digits != self.0.digits.get() {
            self.0.digits.set(digits);
            self.0.measured.set(
                layout_for(&v, &"0".repeat(digits as usize)).pixel_size().0
                    + PADDING_LEFT
                    + PADDING_RIGHT,
            );
        }
        let width = if self.0.line_numbers.get() {
            self.0.measured.get()
        } else {
            0
        };
        if self.0.width.replace(width) != width {
            v.set_border_window_size(gtk::TextWindowType::Left, width);
            self.update_labels();
        }
    }
    /// Paint all numbers again.
    pub fn update_labels(&self) {
        if let Some(window) = self.window() {
            window.invalidate_rect(None, false);
        }
    }
    /// Beside the text, while it is shown. GTK has no such window for a width of 0.
    fn window(&self) -> Option<gdk::Window> {
        let view = self.0.view.upgrade()?;
        TextViewExt::window(&view, gtk::TextWindowType::Left)
    }
    /// The numbers below an added or removed line go elsewhere. GTK moves them along with the text,
    /// but it does not know that they are other numbers then.
    fn lines_changed(&self) {
        let Some(b) = self.0.buffer.upgrade() else {
            return;
        };
        if self.0.lines.replace(b.line_count()) != b.line_count() {
            self.update_labels();
        }
        self.caret_moved();
    }
    /// Another number stands out now.
    fn caret_moved(&self) {
        let (Some(v), Some(b)) = (self.0.view.upgrade(), self.0.buffer.upgrade()) else {
            return;
        };
        let line = caret_line(&b);
        let before = self.0.active.replace(line);
        let Some(window) = self.window().filter(|_| before != line) else {
            return;
        };
        for line in [before, line] {
            let (y, height) = v.line_yrange(&b.iter_at_line(line));
            let (_, y) = v.buffer_to_window_coords(gtk::TextWindowType::Left, 0, y);
            let row = gdk::Rectangle::new(0, y, self.width(), height);
            window.invalidate_rect(Some(&row), false);
        }
    }
    fn draw(&self, cr: &cairo::Context) {
        let (Some(v), Some(b)) = (self.0.view.upgrade(), self.0.buffer.upgrade()) else {
            return;
        };
        let Some(window) = self.window().filter(|_| self.0.line_numbers.get()) else {
            return;
        };
        let layouts = self.0.layouts.borrow();
        if !gtk::cairo_should_draw_window(cr, &window) || layouts.len() != 10 {
            return;
        }
        let trace_start = std::time::Instant::now();
        let _ = cr.save();
        gtk::cairo_transform_to_window(cr, &v, &window);
        cr.rectangle(0.0, 0.0, window.width().into(), window.height().into());
        cr.clip();
        // The parts to paint: often only a line or two that came into view.
        let parts = cr.copy_clip_rectangle_list().map(|list| {
            let part = |r: &cairo::Rectangle| (r.y(), r.y() + r.height());
            list.iter().map(part).collect::<Vec<_>>()
        });
        if parts.as_ref().is_ok_and(|parts| parts.is_empty()) {
            let _ = cr.restore();
            return;
        }
        let rect = v.visible_rect();
        let (mut iter, _) = v.line_at_y(rect.y());
        let active = caret_line(&b);
        let dw = self.0.digit_width.get();
        let digit_height = layouts[0].pixel_size().1;
        let mut count = 0;
        let mut rows = self.0.rows.borrow_mut();
        let mut previous = -1;
        loop {
            let (top, height) = v.line_yrange(&iter);
            if top >= rect.y() + rect.height() || height <= 0 || top <= previous {
                break;
            }
            previous = top;
            let row = GutterRow {
                line: iter.line(),
                y: top - rect.y(),
                height,
                active: iter.line() == active,
            };
            let (above, below) = (f64::from(row.y), f64::from(row.y + height));
            let wanted = parts.as_ref().map_or(true, |parts| {
                parts.iter().any(|(y1, y2)| *y1 < below && *y2 > above)
            });
            if wanted {
                let color = if row.active {
                    self.0.active_foreground.get()
                } else {
                    self.0.foreground.get()
                };
                cr.set_source_rgba(color.red(), color.green(), color.blue(), color.alpha());
                let mut n = row.line + 1;
                let mut x = self.width() - PADDING_RIGHT - dw;
                let y = row.y + (height - digit_height) / 2;
                loop {
                    cr.move_to(x as f64, y as f64);
                    pangocairo::functions::show_layout(cr, &layouts[(n % 10) as usize]);
                    n /= 10;
                    if n == 0 {
                        break;
                    }
                    x -= dw;
                }
            }
            if let Some(slot) = rows.get_mut(count) {
                *slot = row;
            }
            count += 1;
            iter.forward_line();
            if iter.line() == row.line {
                break;
            }
        }
        self.0.painted_lines.set(count);
        let _ = cr.restore();
        if std::env::var_os("IMPRO_EDITOR_TRACE").is_some() {
            eprintln!("gutter draw {:?}", trace_start.elapsed());
        }
    }
    pub fn refresh_tags(&self) {
        if self.0.destroyed.get() || self.0.refreshing.replace(true) {
            return;
        }
        let Some(b) = self.0.buffer.upgrade() else {
            self.0.refreshing.set(false);
            return;
        };
        let cursor = b.iter_at_mark(&b.get_insert().expect("buffer insert mark"));
        let selection = b.selection_bounds();
        let one_line = selection.is_none_or(|(a, z)| a.line() == z.line());
        let line = (self.0.highlight_line.get() && one_line).then(|| {
            let mut a = cursor;
            a.set_line_offset(0);
            let mut z = a;
            if !z.forward_line() {
                z = b.end_iter();
            }
            (a, z)
        });
        let pair = selection.is_none().then(|| bracket_pair(&b, &cursor));
        let bracket = |index: usize| {
            pair.flatten().map(|pair| {
                let a = b.iter_at_offset(pair[index]);
                let mut z = a;
                z.forward_char();
                (a, z)
            })
        };
        let places = &self.0.places;
        // First away from the old places: the new partner may stand where the old one was.
        for (place, range) in places.iter().zip([line, bracket(0), bracket(1)]) {
            place.leave(&b, range);
        }
        for (place, range) in places.iter().zip([line, bracket(0), bracket(1)]) {
            place.take(&b, range);
        }
        self.0.refreshing.set(false);
    }
    pub fn destroy(&self) {
        if self.0.destroyed.replace(true) {
            return;
        }
        if let Some(b) = self.0.buffer.upgrade() {
            for m in self.0.places.iter().flat_map(|place| &place.ends) {
                if !m.is_deleted() {
                    b.delete_mark(m);
                }
            }
        }
    }
}
pub fn css(ui: &UiColors) -> String {
    impro_ui::render_css(include_str!("gutter.css"), ui)
}
