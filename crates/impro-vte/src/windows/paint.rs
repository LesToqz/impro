//! Painting for the ConPTY terminal widget. A paint covers only the cells inside the clip
//! rectangles. Backgrounds are merged per row, and the text of consecutive cells that share a
//! font and a colour is drawn as one glyph string. The glyphs pango chooses for each character
//! and style are cached, so a paint shapes no text once the characters on screen were seen.
use gtk::{cairo, pango};
use std::{collections::HashMap, rc::Rc};

/// What a cell shows: its character, with any zero-width characters that follow it.
#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) enum CellGlyph {
    Char(char),
    Cluster(String),
}
impl CellGlyph {
    pub fn text(&self) -> std::borrow::Cow<'_, str> {
        match self {
            Self::Char(c) => c.to_string().into(),
            Self::Cluster(text) => text.as_str().into(),
        }
    }
}

/// How one cell's text is drawn.
pub(super) enum GlyphEntry {
    /// Glyphs of a single font, positioned relative to the cell's origin: drawn within a run.
    Run {
        font: pango::Font,
        parts: Vec<GlyphPart>,
        /// Distance from the cell's top to its baseline, in pango units.
        baseline: i32,
    },
    /// Text that pango splits across fonts: drawn as a layout of its own.
    Layout(pango::Layout),
    /// Nothing visible.
    Empty,
}
pub(super) struct GlyphPart {
    info: pango::GlyphInfo,
    /// The glyph's origin relative to the cell's left edge, in pango units.
    x: i32,
}
impl GlyphEntry {
    /// The glyphs of `layout`, a single line of one cell's text.
    pub fn from_layout(layout: pango::Layout) -> Self {
        let Some(line) = layout.line_readonly(0) else {
            return Self::Empty;
        };
        let runs = line.runs();
        match runs.as_slice() {
            [] => Self::Empty,
            [run] => {
                let glyphs = run.glyph_string();
                let mut pen = 0;
                let parts = glyphs
                    .glyph_info()
                    .iter()
                    .map(|info| {
                        let geometry = info.geometry();
                        let part = GlyphPart {
                            info: *info,
                            x: pen + geometry.x_offset(),
                        };
                        pen += geometry.width();
                        part
                    })
                    .collect();
                Self::Run {
                    font: run.item().analysis().font(),
                    parts,
                    baseline: layout.baseline(),
                }
            }
            _ => Self::Layout(layout),
        }
    }
}

/// Font styles a cell can ask for: bit 0 bold, bit 1 italic.
pub(super) const STYLES: usize = 4;
/// Most non-ASCII entries kept; the least recently used quarter goes when it is reached.
const CAPACITY: usize = 4096;

/// Glyph entries by style and text. ASCII is a plain table; everything else is an LRU map.
#[derive(Default)]
pub(super) struct GlyphCache {
    ascii: Vec<Option<Rc<GlyphEntry>>>,
    other: HashMap<(u8, CellGlyph), (Rc<GlyphEntry>, u64)>,
    tick: u64,
}
impl GlyphCache {
    pub fn clear(&mut self) {
        *self = Self::default();
    }
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.ascii.iter().flatten().count() + self.other.len()
    }
    pub fn get(
        &mut self,
        style: u8,
        glyph: &CellGlyph,
        make: impl FnOnce() -> GlyphEntry,
    ) -> Rc<GlyphEntry> {
        if let CellGlyph::Char(c) = glyph {
            if c.is_ascii() {
                if self.ascii.is_empty() {
                    self.ascii = vec![None; STYLES * 128];
                }
                let slot = &mut self.ascii[usize::from(style) * 128 + *c as usize];
                return slot.get_or_insert_with(|| Rc::new(make())).clone();
            }
        }
        self.tick += 1;
        let key = (style, glyph.clone());
        if let Some((entry, used)) = self.other.get_mut(&key) {
            *used = self.tick;
            return entry.clone();
        }
        if self.other.len() >= CAPACITY {
            self.evict();
        }
        let entry = Rc::new(make());
        self.other.insert(key, (entry.clone(), self.tick));
        entry
    }
    fn evict(&mut self) {
        let mut ages: Vec<u64> = self.other.values().map(|(_, used)| *used).collect();
        ages.sort_unstable();
        let cutoff = ages[(ages.len() / 4).saturating_sub(1)];
        self.other.retain(|_, (_, used)| *used > cutoff);
    }
}

/// One cell as it is painted, with every colour already resolved.
pub(super) struct PaintCell {
    pub column: usize,
    pub wide: bool,
    pub glyph: Option<CellGlyph>,
    pub style: u8,
    pub fg: gdk::RGBA,
    pub bg: gdk::RGBA,
    pub underline: Option<gdk::RGBA>,
    pub strike: Option<gdk::RGBA>,
}
/// The cells of one row that a paint covers, left to right.
pub(super) struct PaintRow {
    pub top: f64,
    pub cells: Vec<PaintCell>,
}

/// For each row the clip touches, the columns to paint: one more on each side than the clip
/// covers, for glyphs that overhang their cell.
pub(super) fn clip_spans(
    cr: &cairo::Context,
    cell: (f64, f64),
    grid: (usize, usize),
) -> Vec<(usize, usize, usize)> {
    let (cw, ch) = cell;
    let (columns, rows) = grid;
    let rectangles: Vec<(f64, f64, f64, f64)> = match cr.copy_clip_rectangle_list() {
        Ok(list) => list
            .iter()
            .map(|r| (r.x(), r.y(), r.x() + r.width(), r.y() + r.height()))
            .collect(),
        Err(_) => cr.clip_extents().into_iter().collect(),
    };
    let mut spans: Vec<Option<(usize, usize)>> = vec![None; rows];
    for (x1, y1, x2, y2) in rectangles {
        if x2 <= x1 || y2 <= y1 {
            continue;
        }
        let first_row = (y1 / ch).floor().max(0.) as usize;
        let end_row = ((y2 / ch).ceil().max(0.) as usize).min(rows);
        let first = ((x1 / cw).floor().max(0.) as usize).saturating_sub(1);
        let end = ((x2 / cw).ceil().max(0.) as usize + 1).min(columns);
        for span in &mut spans[first_row.min(end_row)..end_row] {
            *span = Some(span.map_or((first, end), |(a, b)| (a.min(first), b.max(end))));
        }
    }
    spans
        .into_iter()
        .enumerate()
        .filter_map(|(row, span)| span.filter(|(a, b)| a < b).map(|(a, b)| (row, a, b)))
        .collect()
}

pub(super) fn color(cr: &cairo::Context, c: &gdk::RGBA) {
    cr.set_source_rgba(c.red(), c.green(), c.blue(), c.alpha());
}

/// Fills the row's non-default backgrounds, one rectangle per stretch of equal colour.
pub(super) fn backgrounds(
    cr: &cairo::Context,
    row: &PaintRow,
    cell: (f64, f64),
    default: &gdk::RGBA,
) {
    let (cw, ch) = cell;
    let mut stretch: Option<(f64, f64, gdk::RGBA)> = None;
    let fill = |stretch: Option<(f64, f64, gdk::RGBA)>| {
        if let Some((x1, x2, bg)) = stretch {
            color(cr, &bg);
            cr.rectangle(x1, row.top, x2 - x1, ch);
            let _ = cr.fill();
        }
    };
    for c in &row.cells {
        let x = c.column as f64 * cw;
        let end = x + if c.wide { 2. * cw } else { cw };
        match &mut stretch {
            Some((_, x2, bg)) if *bg == c.bg && *x2 == x => *x2 = end,
            _ => {
                fill(stretch.take());
                if c.bg != *default {
                    stretch = Some((x, end, c.bg));
                }
            }
        }
    }
    fill(stretch);
}

/// Underlines (`strike` false) or strike-through lines, one stroke per stretch of equal colour.
pub(super) fn lines(cr: &cairo::Context, row: &PaintRow, cell: (f64, f64), strike: bool) {
    let (cw, ch) = cell;
    let y = row.top + if strike { ch * 0.55 } else { ch - 2. };
    let mut stretch: Option<(f64, f64, gdk::RGBA)> = None;
    let stroke = |stretch: Option<(f64, f64, gdk::RGBA)>| {
        if let Some((x1, x2, fg)) = stretch {
            color(cr, &fg);
            cr.set_line_width(1.);
            cr.move_to(x1, y);
            cr.line_to(x2, y);
            let _ = cr.stroke();
        }
    };
    for c in &row.cells {
        let line = if strike { c.strike } else { c.underline };
        let x = c.column as f64 * cw;
        let end = x + if c.wide { 2. * cw } else { cw };
        match (&mut stretch, line) {
            (Some((_, x2, fg)), Some(line)) if *fg == line && *x2 == x => *x2 = end,
            (_, line) => {
                stroke(stretch.take());
                stretch = line.map(|line| (x, end, line));
            }
        }
    }
    stroke(stretch);
}

/// Collects the glyphs of consecutive cells that share a font and a colour, and draws them with
/// one `show_glyph_string` call.
pub(super) struct Runs {
    glyphs: pango::GlyphString,
    cells: Vec<(f64, Rc<GlyphEntry>)>,
    font: Option<pango::Font>,
    color: gdk::RGBA,
    top: f64,
}
impl Default for Runs {
    fn default() -> Self {
        Self {
            glyphs: pango::GlyphString::new(),
            cells: Vec::new(),
            font: None,
            color: gdk::RGBA::BLACK,
            top: 0.,
        }
    }
}
impl Runs {
    /// Adds a cell at `x` on the row whose top is `top`. `entry` must be a `GlyphEntry::Run`.
    pub fn push(
        &mut self,
        cr: &cairo::Context,
        top: f64,
        x: f64,
        entry: Rc<GlyphEntry>,
        fg: gdk::RGBA,
    ) {
        let GlyphEntry::Run { font, .. } = &*entry else {
            return;
        };
        if self.font.as_ref() != Some(font) || self.color != fg || self.top != top {
            self.flush(cr);
            self.font = Some(font.clone());
            self.color = fg;
            self.top = top;
        }
        self.cells.push((x, entry));
    }
    pub fn flush(&mut self, cr: &cairo::Context) {
        let (Some(font), Some((x0, first))) = (self.font.take(), self.cells.first()) else {
            self.cells.clear();
            return;
        };
        let GlyphEntry::Run { baseline, .. } = &**first else {
            self.cells.clear();
            return;
        };
        let (x0, baseline) = (*x0, *baseline);
        let count: usize = self
            .cells
            .iter()
            .map(|(_, entry)| match &**entry {
                GlyphEntry::Run { parts, .. } => parts.len(),
                _ => 0,
            })
            .sum();
        self.glyphs.set_size(count as i32);
        let slots = self.glyphs.glyph_info_mut();
        let (mut pen, mut i) = (0, 0);
        for (x, entry) in &self.cells {
            let GlyphEntry::Run {
                parts,
                baseline: own,
                ..
            } = &**entry
            else {
                continue;
            };
            let origin = ((x - x0) * pango::SCALE as f64).round() as i32;
            for part in parts {
                let mut info = part.info;
                let geometry = info.geometry_mut();
                geometry.set_x_offset(origin + part.x - pen);
                geometry.set_y_offset(geometry.y_offset() + own - baseline);
                pen += geometry.width();
                slots[i] = info;
                i += 1;
            }
        }
        color(cr, &self.color);
        cr.move_to(x0, self.top + baseline as f64 / pango::SCALE as f64);
        pangocairo::functions::show_glyph_string(cr, &font, &mut self.glyphs);
        self.cells.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_keeps_ascii_and_evicts_the_oldest_quarter() {
        let mut cache = GlyphCache::default();
        let mut made = 0;
        for c in ['a', 'b', 'a'] {
            cache.get(0, &CellGlyph::Char(c), || {
                made += 1;
                GlyphEntry::Empty
            });
        }
        assert_eq!(made, 2, "ASCII entries are made once per style");
        cache.get(1, &CellGlyph::Char('a'), || GlyphEntry::Empty);
        assert_eq!(cache.len(), 3);
        let other = |i: u32| CellGlyph::Char(char::from_u32(0x4e00 + i).unwrap());
        for i in 0..CAPACITY as u32 {
            cache.get(0, &other(i), || GlyphEntry::Empty);
        }
        // Touch the first entry so that it is the most recently used one.
        cache.get(0, &other(0), || panic!("cached"));
        cache.get(0, &CellGlyph::Cluster("e\u{301}".into()), || {
            GlyphEntry::Empty
        });
        assert_eq!(cache.other.len(), CAPACITY - CAPACITY / 4 + 1);
        cache.get(0, &other(0), || panic!("recently used entries stay"));
        let mut remade = false;
        cache.get(0, &other(1), || {
            remade = true;
            GlyphEntry::Empty
        });
        assert!(remade, "the least recently used entries go first");
    }
}
