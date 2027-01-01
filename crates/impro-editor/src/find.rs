//! Find in the current file: every hit is marked and counted while the find bar is open.
use crate::{tab::EditorTab, EditorPanel};
use gtk::{prelude::*, subclass::prelude::*};
use std::{
    cell::{OnceCell, RefCell},
    ops::Range,
    rc::{Rc, Weak},
    time::{Duration, Instant},
};

/// Hits marked at a time, around the one the person is at. The count has all of them.
const MARKED: usize = 1000;
/// Count again once typing pauses for this long.
const PAUSE: Duration = Duration::from_millis(150);
/// The text of a file with more characters is fetched in steps, and each takes about so long.
const LARGE: i32 = 100_000;
const STEP: Duration = Duration::from_millis(6);

#[derive(Default)]
pub(crate) struct Find {
    label: OnceCell<gtk::Label>,
    hits: RefCell<Option<Hits>>,
    /// What was searched for last. GTK empties the entry when the bar closes.
    last: RefCell<String>,
    timer: RefCell<Option<glib::SourceId>>,
    copy: RefCell<Option<Copy>>,
    fetching: RefCell<Option<glib::SourceId>>,
}
/// The text of a file in lower case, for searching. GTK takes longer than a picture to give away the
/// text of a large file, so while the find bar is open it is fetched once for all letters of a query.
struct Copy {
    tab: Weak<EditorTab>,
    revision: (u64, i32),
    text: String,
    /// So many characters are in it.
    chars: i32,
}
impl Copy {
    /// Fetch more of the text: for some time, or all of it. True if it is complete.
    fn fetch(&mut self, buffer: &gtk::TextBuffer, time: Option<Duration>) -> bool {
        let started = Instant::now();
        while self.chars < self.revision.1 {
            if time.is_some_and(|time| started.elapsed() >= time) {
                return false;
            }
            let start = buffer.iter_at_offset(self.chars);
            let mut end = start;
            end.forward_lines(500);
            // With the places of pictures and check boxes, which count as characters.
            let part = buffer.slice(&start, &end, true).unwrap_or_default();
            self.text.push_str(&folded(&part));
            self.chars = end.offset();
        }
        true
    }
}
struct Hits {
    tab: Weak<EditorTab>,
    /// The text and the query that the list belongs to.
    revision: (u64, i32),
    query: String,
    /// Start and end of every hit, in characters.
    list: Vec<(i32, i32)>,
    marked: Range<usize>,
}

/// Lower case, for one character that stays one character.
fn fold(c: char) -> char {
    if c.is_ascii() {
        return c.to_ascii_lowercase();
    }
    let mut lower = c.to_lowercase();
    match (lower.next(), lower.next()) {
        (Some(one), None) => one,
        _ => c,
    }
}
/// `text` in lower case, with as many characters.
fn folded(text: &str) -> String {
    if text.is_ascii() {
        text.to_ascii_lowercase()
    } else {
        text.chars().map(fold).collect()
    }
}
/// Where `query` is in `text`, both of them folded: start and end in characters.
fn search(text: &str, query: &str) -> Vec<(i32, i32)> {
    if query.is_empty() {
        return Vec::new();
    }
    let length = query.chars().count() as i32;
    let (mut byte, mut char) = (0, 0);
    let hits = text.match_indices(query).map(|(at, _)| {
        char += text[byte..at].chars().count() as i32;
        byte = at;
        (char, char + length)
    });
    hits.collect()
}
/// The hit to go to from `origin`, around the end of the file if there is none before that.
fn pick(hits: &[(i32, i32)], origin: i32, backwards: bool) -> Option<usize> {
    if hits.is_empty() {
        return None;
    }
    Some(if backwards {
        let before = hits.partition_point(|hit| hit.1 <= origin);
        before.checked_sub(1).unwrap_or(hits.len() - 1)
    } else {
        let next = hits.partition_point(|hit| hit.0 < origin);
        next % hits.len()
    })
}
/// The hits to mark out of `count`, when the person is at the one with number `at`.
fn window(count: usize, at: usize) -> Range<usize> {
    let start = at
        .saturating_sub(MARKED / 2)
        .min(count.saturating_sub(MARKED));
    start..(start + MARKED).min(count)
}

impl EditorPanel {
    /// The label that says how many hits there are.
    pub(crate) fn build_find_label(&self) -> gtk::Label {
        let label = gtk::Label::new(None);
        label.style_context().add_class("impro-find-count");
        label.set_width_chars(14);
        label.set_xalign(1.0);
        self.imp().find.label.set(label.clone()).ok();
        label
    }
    /// What the find bar says about the hits (test seam).
    #[doc(hidden)]
    pub fn find_status(&self) -> String {
        let label = self.imp().find.label.get();
        label.map(|l| l.text().to_string()).unwrap_or_default()
    }
    pub fn focus_find(&self) {
        if self.current_tab().is_some() {
            self.search_bar().set_search_mode(true);
            self.search_entry().grab_focus();
            // Typing replaces the word from before.
            self.search_entry().select_region(0, -1);
            self.refresh_find();
        }
    }
    /// Go to the next hit, or the one before: from the caret, or behind the hit it is at.
    pub fn find(&self, backwards: bool, from_cursor: bool) {
        let Some(t) = self.current_tab() else {
            self.clear_find();
            return;
        };
        if !self.look(&t) {
            return;
        }
        let b = &t.buffer;
        let origin = b
            .selection_bounds()
            .map(|(a, z)| if backwards || from_cursor { a } else { z })
            .unwrap_or_else(|| b.iter_at_mark(&b.get_insert().expect("buffer insert mark")));
        let hit = {
            let hits = self.imp().find.hits.borrow();
            let list = hits.as_ref().map(|h| h.list.as_slice()).unwrap_or(&[]);
            pick(list, origin.offset(), backwards).map(|at| (at, list[at]))
        };
        if let Some((at, (start, end))) = hit {
            self.mark(at);
            let mut a = b.iter_at_offset(start);
            b.select_range(&a, &b.iter_at_offset(end));
            t.view.scroll_to_iter(&mut a, 0.1, false, 0.0, 0.0);
        }
        self.tell_count(&t);
    }
    /// F3 and Shift+F3: the last query again. Without one, ask for it. Without a hit the bar says so.
    pub(crate) fn find_again(&self, backwards: bool) {
        let query = self.find_query();
        if query.is_empty() {
            self.focus_find();
            return;
        }
        self.find(backwards, false);
        let hits = self.imp().find.hits.borrow();
        let found = hits.as_ref().is_some_and(|hits| !hits.list.is_empty());
        drop(hits);
        if !found && !self.search_bar().is_search_mode() {
            self.focus_find();
            self.search_entry().set_text(&query);
            self.search_entry().select_region(0, -1);
            self.refresh_find();
        }
    }
    /// Keep what is typed for F3. The search itself starts once typing pauses, and the bar can be
    /// closed before that.
    pub(crate) fn remember_query(&self) {
        let text = self.search_entry().text();
        if self.search_bar().is_search_mode() && !text.is_empty() {
            self.imp().find.last.replace(text.into());
        }
    }
    /// Mark and count the hits in the current file without going to one of them.
    pub(crate) fn refresh_find(&self) {
        let find = &self.imp().find;
        if let Some(id) = find.timer.take() {
            id.remove();
        }
        if !self.search_bar().is_search_mode() {
            self.clear_find();
            return;
        }
        let Some(t) = self.current_tab() else {
            self.clear_find();
            return;
        };
        if t.buffer.char_count() > LARGE && !self.fetch(&t, Some(Duration::ZERO)) {
            let here = Rc::downgrade(&t);
            let hits = find.hits.borrow().as_ref().map(|hits| hits.tab.clone());
            if hits.is_some_and(|tab| !tab.ptr_eq(&here)) {
                self.unmark();
                find.hits.take();
                self.say("", false);
            }
            self.fetch_in_steps();
            return;
        }
        if self.look(&t) {
            let caret = t.cursor();
            let at = {
                let hits = find.hits.borrow();
                let list = hits.as_ref().map(|h| h.list.as_slice()).unwrap_or(&[]);
                pick(list, caret, true)
            };
            if let Some(at) = at {
                self.mark(at);
            }
            self.tell_count(&t);
        }
    }
    /// The text of the current file changed.
    pub(crate) fn refresh_find_soon(&self) {
        let find = &self.imp().find;
        if !self.search_bar().is_search_mode() || self.search_entry().text().is_empty() {
            return;
        }
        if let Some(id) = find.timer.take() {
            id.remove();
        }
        let weak = self.downgrade();
        let id = glib::timeout_add_local_once(PAUSE, move || {
            if let Some(panel) = weak.upgrade() {
                panel.imp().find.timer.take();
                panel.refresh_find();
            }
        });
        find.timer.replace(Some(id));
    }
    /// Forget the hits, along with their marks.
    pub(crate) fn clear_find(&self) {
        let find = &self.imp().find;
        if let Some(id) = find.timer.take() {
            id.remove();
        }
        if !self.search_bar().is_search_mode() {
            find.copy.take();
            if let Some(id) = find.fetching.take() {
                id.remove();
            }
        }
        self.unmark();
        find.hits.take();
        self.say("", false);
    }
    /// Bring the copy of the text up to date, see [`Copy::fetch`].
    fn fetch(&self, t: &Rc<EditorTab>, time: Option<Duration>) -> bool {
        let (tab, revision) = (Rc::downgrade(t), t.find_revision());
        let mut copy = self.imp().find.copy.borrow_mut();
        let copy = match &mut *copy {
            Some(copy) if copy.tab.ptr_eq(&tab) && copy.revision == revision => copy,
            other => other.insert(Copy {
                tab,
                revision,
                text: String::new(),
                chars: 0,
            }),
        };
        copy.fetch(&t.buffer, time)
    }
    /// Fetch the text of the current file step by step, and mark its hits then.
    fn fetch_in_steps(&self) {
        let find = &self.imp().find;
        if find.fetching.borrow().is_some() {
            return;
        }
        let weak = self.downgrade();
        // As urgent as the lines that GTK measures: that goes on for seconds in a new large file.
        let id = glib::idle_add_local_full(glib::Priority::from(125), move || {
            let Some(panel) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            let tab = panel.current_tab();
            if tab.is_some_and(|t| !panel.fetch(&t, Some(STEP))) {
                return glib::ControlFlow::Continue;
            }
            panel.imp().find.fetching.take();
            panel.refresh_find();
            glib::ControlFlow::Break
        });
        find.fetching.replace(Some(id));
    }
    /// What to look for: without the bar the last query again.
    fn find_query(&self) -> String {
        let text = self.search_entry().text();
        if text.is_empty() && !self.search_bar().is_search_mode() {
            self.imp().find.last.borrow().clone()
        } else {
            text.to_string()
        }
    }
    /// List the hits in `t`, unless the list is up to date. False without a query.
    fn look(&self, t: &Rc<EditorTab>) -> bool {
        let query = self.find_query();
        if query.is_empty() {
            self.clear_find();
            return false;
        }
        self.imp().find.last.replace(query.clone());
        let revision = t.find_revision();
        let find = &self.imp().find;
        let known = find.hits.borrow().as_ref().is_some_and(|hits| {
            hits.tab.ptr_eq(&Rc::downgrade(t)) && hits.revision == revision && hits.query == query
        });
        if !known {
            self.unmark();
            self.fetch(t, None);
            let list = {
                let copy = find.copy.borrow();
                let text = copy.as_ref().map_or("", |copy| copy.text.as_str());
                search(text, &folded(&query))
            };
            if !self.search_bar().is_search_mode() {
                find.copy.take();
            }
            find.hits.replace(Some(Hits {
                tab: Rc::downgrade(t),
                revision,
                list,
                query,
                marked: 0..0,
            }));
        }
        true
    }
    /// Mark the hits around the one with number `at`.
    fn mark(&self, at: usize) {
        if !self.search_bar().is_search_mode() {
            return;
        }
        let (tab, wanted, hits) = {
            let hits = self.imp().find.hits.borrow();
            let Some(hits) = hits.as_ref() else {
                return;
            };
            let Some(tab) = hits.tab.upgrade() else {
                return;
            };
            let near = window(hits.list.len(), at);
            // Good enough as long as the hits on the next screens have their marks.
            let far = |from: usize, to: usize| from.abs_diff(to) > MARKED / 4;
            if !hits.marked.is_empty()
                && !far(hits.marked.start, near.start)
                && !far(hits.marked.end, near.end)
            {
                return;
            }
            (tab, near.clone(), hits.list[near].to_vec())
        };
        self.unmark();
        let b = &tab.buffer;
        let tag = find_tag(b);
        for (start, end) in hits {
            b.apply_tag(&tag, &b.iter_at_offset(start), &b.iter_at_offset(end));
        }
        if let Some(hits) = self.imp().find.hits.borrow_mut().as_mut() {
            hits.marked = wanted;
        }
    }
    fn unmark(&self) {
        let tab = {
            let mut hits = self.imp().find.hits.borrow_mut();
            let marked = hits.as_mut().filter(|hits| !hits.marked.is_empty());
            marked.and_then(|hits| {
                hits.marked = 0..0;
                hits.tab.upgrade()
            })
        };
        if let Some(tab) = tab.filter(|tab| !tab.is_closed()) {
            let (start, end) = tab.buffer.bounds();
            tab.buffer.remove_tag(&find_tag(&tab.buffer), &start, &end);
        }
    }
    fn tell_count(&self, t: &EditorTab) {
        let text = {
            let hits = self.imp().find.hits.borrow();
            let list = hits.as_ref().map(|h| h.list.as_slice()).unwrap_or(&[]);
            let selected = t.buffer.selection_bounds();
            let selected = selected.map(|(a, z)| (a.offset(), z.offset()));
            let at = selected.and_then(|hit| list.binary_search(&hit).ok());
            match (list.len(), at) {
                (0, _) => None,
                (count, Some(at)) => Some(format!("{} of {count}", at + 1)),
                (count, None) => Some(impro_core::text::count(count, "result")),
            }
        };
        match text {
            Some(text) => self.say(&text, false),
            None => self.say("No results", true),
        }
    }
    fn say(&self, text: &str, error: bool) {
        let Some(label) = self.imp().find.label.get() else {
            return;
        };
        label.set_text(text);
        for context in [label.style_context(), self.search_entry().style_context()] {
            if error {
                context.add_class("error");
            } else {
                context.remove_class("error");
            }
        }
    }
}
/// The mark for hits in `buffer`, in the colour of the theme.
fn find_tag(buffer: &gtk::TextBuffer) -> gtk::TextTag {
    const NAME: &str = "impro-find";
    let table = buffer.tag_table().expect("buffer tag table");
    let tag = table.lookup(NAME).unwrap_or_else(|| {
        let tag = gtk::TextTag::new(Some(NAME));
        table.add(&tag);
        tag
    });
    let theme = impro_ui::current_theme();
    let color = theme.as_ref().and_then(|theme| theme.ui.get("warning"));
    if let Some(mut color) = color.and_then(|color| gdk::RGBA::parse(color).ok()) {
        color.set_alpha(0.3);
        tag.set_background_rgba(Some(&color));
    }
    tag
}

#[cfg(test)]
mod tests {
    use super::*;
    fn search(text: &str, query: &str) -> Vec<(i32, i32)> {
        super::search(&folded(text), &folded(query))
    }
    #[test]
    fn hits_are_found_in_any_case_and_counted_in_characters() {
        assert_eq!(search("One one ONE", "one"), [(0, 3), (4, 7), (8, 11)]);
        assert_eq!(search("é😀ÉÉ", "é"), [(0, 1), (2, 3), (3, 4)]);
        assert_eq!(search("aaaa", "aa"), [(0, 2), (2, 4)]);
        assert_eq!(search("a\nb", "\n"), [(1, 2)]);
        assert!(search("text", "").is_empty());
        assert!(search("te", "text").is_empty());
        // A letter whose lower case has two characters or more bytes.
        assert_eq!(search("\u{130}x\u{23a}X", "X"), [(1, 2), (3, 4)]);
    }
    #[test]
    fn the_next_hit_goes_around_the_ends() {
        let hits = [(2, 4), (6, 8), (10, 12)];
        assert_eq!(pick(&hits, 0, false), Some(0));
        assert_eq!(pick(&hits, 4, false), Some(1));
        assert_eq!(pick(&hits, 11, false), Some(0));
        assert_eq!(pick(&hits, 6, true), Some(0));
        assert_eq!(pick(&hits, 2, true), Some(2));
        assert_eq!(pick(&[], 0, false), None);
    }
    #[test]
    fn a_limited_number_of_hits_is_marked_around_the_current_one() {
        assert_eq!(window(3, 1), 0..3);
        assert_eq!(window(10_000, 0), 0..MARKED);
        assert_eq!(window(10_000, 5_000), 4_500..5_500);
        assert_eq!(window(10_000, 9_999), 9_000..10_000);
    }
}
