//! Caret handling, widget realization and placement, the empty-line placeholder and
//! the document tail.
use super::{
    model::BOTTOM_MARGIN, structure::INTERACTIVE, Aim, Inner, Kind, Role, Slot, BAND, TABLE_BAND,
};
use crate::{
    blockedit,
    livetable::{self, TableView},
    mdview,
};
use gtk::prelude::*;
use impro_ui::glide;
use std::{cell::Cell, collections::BTreeSet, rc::Rc};

/// Where a widget lies.
#[derive(Default)]
pub(crate) struct Place {
    /// What its place on the line came from. GTK has to lay out the paragraph to find it, which
    /// takes longer than all the rest, so it is kept as long as this stays the same.
    line: Cell<Option<Line>>,
    /// From the left edge of the text, and from the top of the line.
    at: Cell<(i32, i32)>,
    /// Where GTK knows it to be, in the text.
    moved: Cell<(i32, i32)>,
}
#[derive(Clone, Copy, PartialEq)]
struct Line {
    height: i32,
    /// The last line of a code block: its top, as seen from this one, and its height.
    last: (i32, i32),
    lead: i32,
    below: i32,
    /// The height that the widget wants to have.
    own: i32,
    widths: Widths,
    styled: u32,
}
#[derive(Clone, Copy, PartialEq)]
struct Widths {
    margin: i32,
    column: i32,
    view: i32,
}

impl Inner {
    // -- caret --------------------------------------------------------------

    pub(super) fn on_mark_set(&self, mark: &gtk::TextMark) {
        if !self.enabled.get() {
            return;
        }
        if mark == &self.insert_mark {
            self.clamp_cursor();
            self.queue_caret();
        } else if mark == &self.bound_mark {
            self.queue_caret();
        }
    }

    /// Keep the caret out of hidden prefixes, fences and divider text. A selection may still end
    /// at the edge of a line or code block when it covers all or nothing of it: hidden characters
    /// go with their text, else Ctrl+A and Delete would leave the `# ` of the first line behind.
    pub(super) fn clamp_cursor(&self) {
        if !self.enabled.get()
            || !self.view.is_editable()
            || self.editing.get()
            || self.clamping.get()
        {
            return;
        }
        let offset = self.caret();
        let other = self.offset_of(&self.bound_mark);
        // The selection ends at an edge of `[a, b)` and covers all or nothing of it.
        let edge = |a: i32, b: i32| {
            other != offset
                && (offset == a && (other < a || other >= b) || offset == b && other <= a)
        };
        let mut first = self.iter(offset);
        first.set_line_offset(0);
        let mut last = first;
        if !last.ends_line() {
            last.forward_to_line_end();
        }
        let line = self
            .buffer
            .text(&first, &last, true)
            .map(|s| s.to_string())
            .unwrap_or_default();
        let mut target = offset;
        let block = {
            let blocks = self.blocks.borrow();
            (blocks.len() > 0).then(|| {
                let index = blocks.index(offset);
                let (a, b) = blocks.spans[index];
                let deco = &blocks.items[index];
                (deco.kind, deco.closed, deco.text.clone(), a, b)
            })
        };
        let rebuilding = self.idle.borrow().is_some();
        match &block {
            Some((Kind::Codeblock, _, _, a, b)) if edge(*a, *b) => {}
            Some((Kind::Codeblock, closed, text, a, b)) if !rebuilding => {
                let opening = a + text.split('\n').next().unwrap_or("").chars().count() as i32 + 1;
                let last_line = text.split_inclusive('\n').next_back().unwrap_or("");
                let closing = if *closed {
                    b - last_line.chars().count() as i32
                } else {
                    *b
                };
                if *a <= offset && offset < opening {
                    target = if closing > opening {
                        opening.min(closing - 1)
                    } else {
                        opening - 1
                    };
                } else if *closed
                    && closing <= offset
                    && offset <= *b
                    && (offset < *b || !text.ends_with('\n'))
                {
                    target = if closing > opening {
                        closing - 1
                    } else {
                        opening - 1
                    };
                }
            }
            Some((Kind::Codeblock | Kind::Table, ..)) => {}
            _ => {
                let start = first.offset();
                let end = last.offset();
                if let Some(prefix) = blockedit::prefix(&line) {
                    // With its line break, unless the line is the whole note.
                    let next = end + i32::from(start > 0 || end < self.char_count());
                    if offset < start + prefix.end as i32 && !edge(start, next) {
                        target = start + prefix.end as i32;
                    }
                } else if mdview::_RULE.is_match(&line) && start < offset && offset < end {
                    let half = line.chars().count() as f64 / 2.0;
                    target = if f64::from(offset - start) < half {
                        start
                    } else {
                        end
                    };
                }
            }
        }
        if target != offset {
            self.clamping.set(true);
            let iter = self.iter(target);
            if self.offset_of(&self.bound_mark) != offset {
                self.buffer.move_mark(&self.insert_mark, &iter);
            } else {
                self.buffer.place_cursor(&iter);
            }
            self.clamping.set(false);
        }
    }

    pub(super) fn queue_caret(&self) {
        if self.caret_idle.borrow().is_some() || !self.enabled.get() {
            return;
        }
        let weak = self.weak.clone();
        let id = glib::idle_add_local(move || {
            if let Some(s) = weak.upgrade() {
                s.caret_idle.borrow_mut().take();
                s.caret_pass();
            }
            glib::ControlFlow::Break
        });
        *self.caret_idle.borrow_mut() = Some(id);
    }

    fn caret_pass(&self) {
        let started = std::time::Instant::now();
        self.caret_pass_inner();
        self.slow("caret", started);
    }

    fn caret_pass_inner(&self) {
        if self.idle.borrow().is_some() || self.blocks.borrow().len() == 0 || !self.enabled.get() {
            return;
        }
        self.clamp_cursor();
        let offset = self.caret();
        let char_count = self.char_count();
        let (index, id, kind, table_id) = {
            let blocks = self.blocks.borrow();
            let index = blocks.index(offset);
            let (a, b) = blocks.spans[index];
            let deco = &blocks.items[index];
            let hit = a <= offset
                && (offset < b || (offset == b && b == char_count && !deco.text.ends_with('\n')));
            (index, hit.then_some(deco.id), deco.kind, deco.id)
        };
        let mut active: BTreeSet<u64> = id.into_iter().collect();
        if !self.view.is_editable() {
            active.clear();
        }
        let tables = self.tables();
        let reveals_table = tables.caret((kind == Kind::Table).then_some(table_id), offset);
        if reveals_table {
            active.clear();
        }
        let previous = self.active.borrow().clone();
        let moved = self.last_caret.get() != Some(offset);
        if moved && kind == Kind::Line && active.iter().any(|a| previous.contains(a)) {
            self.repaint(index);
        }
        let changed: Vec<u64> = previous.symmetric_difference(&active).copied().collect();
        for current in changed {
            let found = {
                let blocks = self.blocks.borrow();
                blocks.find_id(current).map(|i| (i, blocks.items[i].kind))
            };
            if let Some((i, kind)) = found {
                if kind != Kind::Codeblock {
                    self.repaint(i);
                }
            }
        }
        *self.active.borrow_mut() = active;
        self.last_caret.set(Some(offset));
        self.queue_layout();
    }

    pub(super) fn tables(&self) -> crate::livetable::Tables {
        if let Some(tables) = self.tables.borrow().clone() {
            return tables;
        }
        let host: std::rc::Rc<dyn crate::livetable::TableHost> =
            std::rc::Rc::new(super::host::Host {
                inner: self.weak.clone(),
                view: self.view.clone(),
            });
        let tables = crate::livetable::Tables::new(host);
        *self.tables.borrow_mut() = Some(tables.clone());
        tables
    }

    // -- table cells ------------------------------------------------------------

    pub(super) fn queue_fill(&self) {
        if self.fill_idle.borrow().is_some() || !self.enabled.get() {
            return;
        }
        let weak = self.weak.clone();
        let id = glib::idle_add_local_full(
            glib::Priority::from(super::structure::BACKGROUND_PRIORITY),
            move || {
                let Some(s) = weak.upgrade() else {
                    return glib::ControlFlow::Break;
                };
                if s.fill_tables() {
                    glib::ControlFlow::Continue
                } else {
                    s.fill_idle.borrow_mut().take();
                    s.queue_layout();
                    glib::ControlFlow::Break
                }
            },
        );
        *self.fill_idle.borrow_mut() = Some(id);
    }

    /// Build table cells for one slice; true while cells remain. What is seen comes first, then what
    /// is near, and at last the rest of the small tables.
    fn fill_tables(&self) -> bool {
        let Some(tables) = self.tables.borrow().clone() else {
            return false;
        };
        let started = std::time::Instant::now();
        let more = self.fill_slice(&tables.views(), &|| started.elapsed() >= super::SLICE);
        self.note_slice(started);
        more
    }

    /// Each time at least one cell or row is done, so this comes to an end however slow it is.
    fn fill_slice(&self, views: &[TableView], late: &dyn Fn() -> bool) -> bool {
        let page = self.view.allocated_height();
        for around in [0, page / 2] {
            for view in views {
                let top = self.table_top(view);
                if top
                    .is_some_and(|top| view.fill_between(-top - around, page - top + around, late))
                {
                    return true;
                }
            }
        }
        for view in views {
            if !view.large() {
                while view.fill_slice() {
                    if late() {
                        return true;
                    }
                }
                continue;
            }
            let Some(top) = self.table_top(view) else {
                continue;
            };
            let Some(moved) = view.measure(-top, late) else {
                return true;
            };
            if let Some(adjustment) = self.view.vadjustment().filter(|_| moved != 0 && top < 0) {
                // Rows above the viewport got another height.
                self.size_replacements();
                adjustment.set_value(adjustment.value() + f64::from(moved));
            }
            if view.drop_outside(-top - page, 2 * page - top, late) {
                return true;
            }
        }
        false
    }

    /// Where the grid of a table begins in the view, once the table has its place.
    fn table_top(&self, view: &TableView) -> Option<i32> {
        let blocks = self.blocks.borrow();
        let index = blocks.find_id(view.block().id)?;
        let slots = &blocks.items[index].widgets;
        let place = &slots.iter().find(|s| s.role == Role::Table)?.place;
        place.line.get()?;
        Some(place.moved.get().1 + livetable::GUTTER - self.view.visible_rect().y())
    }

    /// The rows of large tables that came into view have to be there at once, those near it soon.
    fn show_rows(&self, allocating: bool) {
        let Some(tables) = self.tables.borrow().clone() else {
            return;
        };
        let page = self.view.allocated_height();
        for view in tables.views().iter().filter(|view| view.large()) {
            let Some(top) = self.table_top(view) else {
                continue;
            };
            if !allocating {
                view.fill_between(-top, page - top, &|| false);
            }
            if !view.filled(-top - page / 4, page - top + page / 4) {
                self.queue_fill();
            }
        }
    }

    // -- layout ---------------------------------------------------------------

    pub(super) fn column_width(&self) -> i32 {
        32.max(self.view.allocated_width() - self.view.left_margin() - self.view.right_margin() - 2)
    }

    pub(super) fn queue_layout(&self) {
        if self.layout_idle.borrow().is_some() {
            return;
        }
        let weak = self.weak.clone();
        let id = glib::idle_add_local_full(glib::Priority::LOW, move || {
            if let Some(s) = weak.upgrade() {
                s.layout_idle.borrow_mut().take();
                s.layout();
            }
            glib::ControlFlow::Break
        });
        *self.layout_idle.borrow_mut() = Some(id);
    }

    fn layout(&self) {
        let started = std::time::Instant::now();
        self.layout_inner();
        self.slow("layout", started);
    }

    fn layout_inner(&self) {
        if !self.enabled.get() {
            return;
        }
        self.size_replacements();
        self.rescale_images();
        self.sync_tail();
        self.position();
    }

    /// Size table hosts to the column and reserve their real height.
    fn size_replacements(&self) {
        let width = self.column_width();
        let tables: Vec<(usize, gtk::Widget)> = {
            let blocks = self.blocks.borrow();
            blocks
                .items
                .iter()
                .enumerate()
                .flat_map(|(i, b)| {
                    b.widgets
                        .iter()
                        .filter(|s| s.role == Role::Table)
                        .map(move |s| (i, s.widget.clone()))
                })
                .collect()
        };
        for (index, widget) in tables {
            if let Some(grid) = widget.downcast_ref::<gtk::Grid>() {
                grid.set_size_request(width, -1);
                for child in grid.children() {
                    if let Some(bin) = child.downcast_ref::<gtk::Bin>() {
                        if let Some(frame) = bin.child() {
                            frame.set_size_request(1.max(width - 2 - 25), -1);
                        }
                    }
                }
            }
            let height = widget.preferred_height_for_width(width).1;
            let (tag, lead) = {
                let blocks = self.blocks.borrow();
                match blocks.items.get(index) {
                    Some(b) => (b.lead_tag.clone(), b.lead),
                    None => (None, 0),
                }
            };
            if let Some(tag) = tag {
                let current: i32 = tag.property("pixels-above-lines");
                if current != height + lead {
                    tag.set_property("pixels-above-lines", height + lead);
                }
            }
        }
    }

    /// Space after the last block: the empty line a final newline leaves, else the bottom margin.
    fn sync_tail(&self) {
        let (above, below) = self.view_gaps.get();
        let trailing = self.buffer.end_iter().starts_line() && self.char_count() > 0;
        let last = self.blocks.borrow().items.last().map_or(0, |b| b.below);
        let want_above = above + if trailing { last } else { 0 };
        let want_bottom = BOTTOM_MARGIN + if trailing { below } else { last };
        if self.view.pixels_above_lines() != want_above {
            self.view.set_pixels_above_lines(want_above);
        }
        if self.view.bottom_margin() != want_bottom {
            self.view.set_bottom_margin(want_bottom);
        }
    }

    // -- widgets: made and shown near the viewport, and put in their places ----------------

    /// Bring everything around the viewport up to date.
    pub(super) fn position(&self) {
        let started = std::time::Instant::now();
        self.follow();
        while self.prepare(None) {}
        self.slow("position", started);
    }

    /// The text moved, or lines above it got another height: what is seen has to be right in the
    /// same picture. What may come next is made when there is time.
    pub(super) fn follow(&self) {
        if !self.enabled.get() || !self.view.is_realized() {
            return;
        }
        let allocating = self.allocating.get();
        if let Some((first, last)) = self.visible_blocks() {
            if self.unpainted.get() > 0 && !self.unpainted_in(first, last).is_empty() {
                *self.aim.borrow_mut() = Aim::default();
                self.hint.set(None);
                self.schedule(INTERACTIVE);
            }
            if !allocating {
                for index in self.bare_blocks(first, last, first, last) {
                    self.realize(index);
                }
            }
            let widths = self.widths();
            for index in first..=last {
                self.place_block(index, widths);
            }
            let visible = self.view.visible_rect();
            let (top, bottom) = (visible.y(), visible.y() + visible.height());
            let (from, to) = self.shown.get();
            let near = visible.height() / 2;
            if allocating || from > top - near || to < bottom + near {
                self.queue_position();
            }
        }
        self.show_rows(allocating);
        if !allocating {
            self.position_details();
        }
    }

    fn queue_position(&self) {
        if self.position_idle.borrow().is_some() {
            return;
        }
        let weak = self.weak.clone();
        let id = glib::idle_add_local_full(glib::Priority::LOW, move || {
            let Some(s) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            if s.prepare(Some(super::SLICE)) {
                return glib::ControlFlow::Continue;
            }
            s.position_idle.borrow_mut().take();
            glib::ControlFlow::Break
        });
        *self.position_idle.borrow_mut() = Some(id);
    }

    /// Make the widgets of the blocks up to a page away from the viewport and put them in their
    /// places, and drop those far away. Returns whether there is more to do after `limit`.
    fn prepare(&self, limit: Option<std::time::Duration>) -> bool {
        if !self.enabled.get() || !self.view.is_realized() {
            return false;
        }
        let Some((first, last)) = self.visible_blocks() else {
            return false;
        };
        let visible = self.view.visible_rect();
        let page = visible.height();
        let (top, bottom) = (visible.y(), visible.y() + page);
        let (mut from, mut to) = self.shown.get();
        if from > top - page / 2 || to < bottom + page / 2 {
            (from, to) = (top - page, bottom + page);
        }
        let (lo, hi) = {
            let (start, _) = self.view.line_at_y(from);
            let (end, _) = self.view.line_at_y(to);
            let blocks = self.blocks.borrow();
            (blocks.index(start.offset()), blocks.index(end.offset()))
        };
        let started = std::time::Instant::now();
        let late = || limit.is_some_and(|limit| started.elapsed() >= limit);
        let near = (lo.min(first.saturating_sub(BAND)), hi.max(last + BAND));
        // At least one gets its widgets or its place each time, so this comes to an end.
        for index in self.bare_blocks(near.0, near.1, first, last) {
            self.realize(index);
            // There is nothing yet for a picture that is still being read, or that is missing.
            let blocks = self.blocks.borrow();
            let made = blocks
                .items
                .get(index)
                .is_some_and(|b| !b.widgets.is_empty());
            drop(blocks);
            if made && late() {
                return true;
            }
        }
        let widths = self.widths();
        for index in lo..=hi {
            if self.place_block(index, widths) && late() {
                return true;
            }
        }
        self.shown.set((from, to));
        self.release_far(near, first, last);
        for index in (near.0.saturating_sub(2 * BAND)..lo).chain(hi + 1..=near.1 + 2 * BAND) {
            self.hide_block(index);
        }
        self.slow("prepare", started);
        false
    }

    /// The painted blocks in `lo..=hi` that still have no widgets, where `first..=last` is seen.
    fn bare_blocks(&self, lo: usize, hi: usize, first: usize, last: usize) -> Vec<usize> {
        let blocks = self.blocks.borrow();
        let end = blocks.len().min(hi + 1);
        // Tables are the heaviest widgets: they join later than the rest.
        let tables = first.saturating_sub(TABLE_BAND)..=last + TABLE_BAND;
        (lo.min(end)..end)
            .filter(|index| {
                let deco = &blocks.items[*index];
                let far = deco.table.is_some() && !tables.contains(index);
                deco.painted && !deco.wants.is_empty() && deco.widgets.is_empty() && !far
            })
            .collect()
    }

    /// Drop the widgets of blocks far away from those in `near`, and tables far from the viewport.
    fn release_far(&self, near: (usize, usize), first: usize, last: usize) {
        let mut far = Vec::new();
        {
            let blocks = self.blocks.borrow();
            let close = first.saturating_sub(3 * TABLE_BAND)..=last + 3 * TABLE_BAND;
            if let Some(tables) = self.tables.borrow().as_ref() {
                let views = tables.views();
                let views = views.iter().filter_map(|v| blocks.find_id(v.block().id));
                far.extend(views.filter(|index| !close.contains(index)));
            }
            // This looks at the whole note, so only when the viewport moved far since last time.
            if first.abs_diff(self.last_scan.get()) > BAND / 2 {
                self.last_scan.set(first);
                let close = near.0.saturating_sub(2 * BAND)..=near.1 + 2 * BAND;
                let widgets = blocks.items.iter().enumerate();
                let widgets = widgets.filter(|(i, b)| !close.contains(i) && !b.widgets.is_empty());
                far.extend(widgets.map(|(i, _)| i));
            }
        }
        for index in far {
            self.release(index);
        }
    }

    fn unpainted_in(&self, first: usize, last: usize) -> Vec<usize> {
        let blocks = self.blocks.borrow();
        (first..=last.min(blocks.len().saturating_sub(1)))
            .filter(|&i| !blocks.items[i].painted)
            .take(1)
            .collect()
    }

    fn widths(&self) -> Widths {
        Widths {
            margin: self.view.left_margin(),
            column: self.column_width(),
            view: self.view.allocated_width(),
        }
    }

    /// Put the widgets of a block where they belong, and let them be seen. False if they were there.
    fn place_block(&self, index: usize, widths: Widths) -> bool {
        let (start, end, lead, below, slots, lead_tag) = {
            let blocks = self.blocks.borrow();
            let Some(deco) = blocks.items.get(index).filter(|b| !b.widgets.is_empty()) else {
                return false;
            };
            (
                blocks.spans[index].0,
                blocks.spans[index].1,
                deco.lead,
                deco.below,
                deco.widgets.clone(),
                deco.lead_tag.clone(),
            )
        };
        let mut worked = false;
        // The parts of a code card lie on the same line.
        let mut known = None;
        let last = std::cell::OnceCell::new();
        for slot in slots {
            let offset = start + slot.rel;
            let (iter, (top, height)) = match known {
                Some((at, line)) if at == offset => line,
                _ => {
                    let iter = self.iter(offset);
                    (iter, self.view.line_yrange(&iter))
                }
            };
            known = Some((offset, (iter, (top, height))));
            let line = Line {
                height,
                last: if slot.role.is_code() {
                    let (y, height) = *last.get_or_init(|| {
                        let iter = self.iter(start.max(end - 1));
                        self.view.line_yrange(&iter)
                    });
                    (y - top, height)
                } else {
                    (0, 0)
                },
                lead,
                below,
                own: slot.widget.preferred_height().1,
                widths,
                styled: self.styled.get(),
            };
            let place = &slot.place;
            let changed = place.line.replace(Some(line)) != Some(line);
            if changed {
                self.fit(&slot, &iter, top, &line, lead_tag.as_ref());
            }
            let (x, y) = place.at.get();
            let moved = place.moved.replace((x, top + y)) != (x, top + y);
            if moved {
                self.view.move_child(&slot.holder, x, top + y);
            }
            let seen = slot.holder.is_child_visible();
            if moved || changed || !seen {
                allocate_child(&self.view, &slot.holder, x, top + y);
                worked = true;
            }
            if !seen {
                slot.holder.set_child_visible(true);
            }
        }
        worked
    }

    fn hide_block(&self, index: usize) {
        let slots = match self.blocks.borrow().items.get(index) {
            Some(deco) if !deco.widgets.is_empty() => deco.widgets.clone(),
            _ => return,
        };
        for slot in slots {
            slot.holder.set_child_visible(false);
        }
    }

    /// Give a widget its size, and find its place on its line.
    fn fit(
        &self,
        slot: &Slot,
        iter: &gtk::TextIter,
        line_y: i32,
        line: &Line,
        lead_tag: Option<&gtk::TextTag>,
    ) {
        let widget = &slot.widget;
        let Line { lead, below, .. } = *line;
        let line_height = line.height;
        let width = line.widths.column;
        let mut x = line.widths.margin;
        let mut y;
        match slot.role {
            Role::Tools => {
                x += 1;
                widget.set_size_request(
                    width - 2,
                    impro_ui::scale::px(28).max(line_height - lead - 1),
                );
                y = line_y + lead + 1;
            }
            Role::CodeCard | Role::CodeFooter | Role::CodeSideLeft | Role::CodeSideRight => {
                let top_y = line_y + lead;
                let (mut bottom_y, mut bottom_height) = (line_y + line.last.0, line.last.1);
                if bottom_y == line_y {
                    bottom_y += lead;
                    bottom_height -= lead;
                }
                let tail_end = bottom_y + bottom_height + below;
                y = top_y;
                let mut height = impro_ui::scale::px(36).max(tail_end - 8 - y);
                if slot.role == Role::CodeFooter {
                    y = bottom_y;
                    x += 1;
                    height = 1.max(tail_end - y - 9);
                }
                let side = matches!(slot.role, Role::CodeSideLeft | Role::CodeSideRight);
                if side {
                    x += if slot.role == Role::CodeSideLeft {
                        1
                    } else {
                        width - 16
                    };
                    y = line_y + line_height;
                    height = 1.max(bottom_y - y);
                }
                // The right piece reaches the view's edge (see `code_widgets`).
                let right_edge = line.widths.view - x;
                widget.set_size_request(
                    match slot.role {
                        Role::CodeSideLeft => 15,
                        Role::CodeSideRight => 15.max(right_edge),
                        Role::CodeFooter => width - 2,
                        _ => width,
                    },
                    height,
                );
            }
            Role::Marker => {
                x += impro_ui::scale::px(slot.data);
                // Centre on the text line: a task box is shorter than the line and sat on
                // its top edge, above the words it belongs to.
                let rect = crate::char_location(&self.view, iter);
                y = rect.y() + ((rect.height() - line.own) / 2).max(0);
            }
            Role::Table | Role::Image | Role::Rule => {
                let height = match slot.role {
                    Role::Table => {
                        lead_tag.map_or(0, |t| t.property::<i32>("pixels-above-lines") - lead)
                    }
                    Role::Image => widget
                        .downcast_ref::<gtk::Image>()
                        .and_then(|i| i.pixbuf())
                        .map_or(0, |p| p.height()),
                    _ => slot.data,
                };
                y = crate::char_location(&self.view, iter).y() - height;
                if slot.role == Role::Rule {
                    y += height / 2;
                }
                // A table keeps the `(width, -1)` request `size_replacements` measures
                // with; a different one here would resize it on every layout pass.
                widget.set_size_request(
                    if slot.role != Role::Image { width } else { -1 },
                    match slot.role {
                        Role::Rule => 1,
                        Role::Table => -1,
                        _ => height,
                    },
                );
            }
            Role::Quote => {
                y = line_y + lead + 3;
                widget.set_size_request(2, 18.max(line_height - lead + below - 6));
                x += 4;
            }
        }
        if slot.role == Role::Table {
            // The room for the grips.
            (x, y) = (x - livetable::GUTTER, y - livetable::GUTTER);
        }
        slot.place.at.set((x, y - line_y));
    }

    fn detail_label(&self, class: &str) -> gtk::Label {
        let label = gtk::Label::new(None);
        label.set_xalign(0.0);
        label.set_no_show_all(true);
        label.style_context().add_class(class);
        label
            .style_context()
            .add_provider(&self.provider, gtk::STYLE_PROVIDER_PRIORITY_USER + 1);
        self.hold(label.upcast_ref(), 0);
        label
    }

    fn place_detail(&self, label: &gtk::Label, x: i32, y: i32) {
        if let Some(holder) = label.parent() {
            label.show();
            self.view.move_child(&holder, x, y);
            allocate_child(&self.view, &holder, x, y);
            holder.set_child_visible(true);
        }
    }

    /// The "Type '/' for commands" hint on an empty line.
    ///
    /// Inline code is drawn by the text itself (the `code` tag: code font on the surface colour,
    /// like a highlighted run in the editor). Labels re-drawing each span on top of the text are
    /// gone: they could never share the text's baseline, and with invisible text before a span
    /// on its line (a list marker, backticks) GTK placed them characters to the right, so
    /// `` `cd` `` in a list item showed twice.
    fn position_details(&self) {
        let cursor = self.iter(self.caret());
        let mut line_start = cursor;
        line_start.set_line_offset(0);
        let after_block = {
            let blocks = self.blocks.borrow();
            blocks.len() > 0 && {
                let index = blocks.index(cursor.offset());
                let (_, b) = blocks.spans[index];
                let deco = &blocks.items[index];
                cursor.offset() == b
                    && deco.text.ends_with('\n')
                    && (deco.kind != Kind::Codeblock || deco.closed)
            }
        };
        let plain = {
            let blocks = self.blocks.borrow();
            blocks.len() == 0 || blocks.items[blocks.index(cursor.offset())].kind == Kind::Line
        };
        if self.view.is_editable()
            && !self.buffer.has_selection()
            && line_start.ends_line()
            && (plain || after_block)
        {
            let existing = self.placeholder.borrow().clone();
            let label = match existing {
                Some(label) => label,
                None => {
                    let label = self.detail_label("live-md-placeholder");
                    label.set_text("Type '/' for commands");
                    *self.placeholder.borrow_mut() = Some(label.clone());
                    label
                }
            };
            let rect = crate::char_location(&self.view, &cursor);
            self.place_detail(&label, rect.x() + 4, rect.y());
        } else if let Some(label) = self.placeholder.borrow().clone() {
            label.hide();
            if let Some(holder) = label.parent() {
                holder.set_child_visible(false);
            }
        }
    }
}

impl Inner {
    /// A realized-widget slot for `widget` (hooked into the view, not yet shown).
    pub(super) fn attach(&self, widget: &gtk::Widget, rel: i32, role: Role, data: i32) -> Slot {
        widget.set_no_show_all(true);
        self.provide(widget);
        // The grips of a table lie to the left of it and above it.
        let room = if role == Role::Table {
            livetable::GUTTER
        } else {
            0
        };
        Slot {
            widget: widget.clone(),
            holder: self.hold(widget, room),
            rel,
            role,
            data,
            place: Rc::default(),
        }
    }

    /// Put `child` on the text, with `room` to the left of it and above it. It is seen once
    /// `set_child_visible` says so.
    fn hold(&self, child: &gtk::Widget, room: i32) -> gtk::EventBox {
        let free = self.holders.borrow_mut().pop();
        let holder = free.unwrap_or_else(|| self.new_holder());
        child.show();
        if room > 0 {
            let inside = gtk::Box::new(gtk::Orientation::Vertical, 0);
            inside.set_margin_start(room);
            inside.set_margin_top(room);
            inside.add(child);
            inside.show();
            holder.add(&inside);
        } else {
            holder.add(child);
        }
        holder
    }

    /// Destroy what is in `holder`, and keep that for the next one.
    pub(super) fn let_go(&self, holder: &gtk::EventBox) {
        holder.set_child_visible(false);
        if let Some(child) = holder.child() {
            unsafe { child.destroy() };
        }
        self.holders.borrow_mut().push(holder.clone());
    }

    /// A widget on the text lies in a holder, which has a window of its own in that of the text. So
    /// GTK moves it along when the text scrolls, and neither places nor paints it again for that.
    fn new_holder(&self) -> gtk::EventBox {
        let holder = gtk::EventBox::new();
        holder.set_no_show_all(true);
        // Not `hide` and `show`: GTK paints the whole view again for them.
        holder.set_child_visible(false);
        holder.show();
        holder.connect_realize(|holder| {
            if let Some(window) = holder.window() {
                // The text gets the clicks, except those on buttons and the like.
                window.set_pass_through(true);
                // They have the usual pointer, not that of the text.
                let pointer = gdk::Cursor::from_name(&window.display(), "default");
                window.set_cursor(pointer.as_ref());
            }
        });
        // GTK adds the place of what is in it, but as seen from another window. The result changes with
        // each step of a scroll, and then it paints all of the holder again.
        holder.connect_size_allocate(|holder, place| holder.set_clip(place));
        let view = &self.view;
        glide::quietly(|| view.add_child_in_window(&holder, gtk::TextWindowType::Text, 0, 0));
        holder
    }
}

/// Let a child of the view have its new place and size at once. GTK does that when it places the
/// whole window, but not if it is doing so already.
fn allocate_child(view: &gtk::TextView, holder: &impl IsA<gtk::Widget>, x: i32, y: i32) {
    let (size, _) = holder.preferred_size();
    let (x, y) = view.buffer_to_window_coords(gtk::TextWindowType::Text, x, y);
    holder.size_allocate(&gtk::Allocation::new(x, y, size.width, size.height));
}
