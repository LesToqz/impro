//! Edit records retain changed ranges rather than whole document snapshots. Letters typed or
//! deleted one after the other are one step, up to the end of a word.
use gtk::prelude::*;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};
/// After such a pause the next letter starts a step of its own.
const PAUSE: Duration = Duration::from_secs(2);
#[derive(Clone)]
struct Edit {
    offset: i32,
    text: String,
    inserted: bool,
}
struct Action {
    edits: Vec<Edit>,
    before: i32,
    after: i32,
    id: u64,
    /// When its last letter was typed or deleted, if the next one can join it.
    open: Option<Instant>,
}
/// The one letter of an edit that typing (or deleting with a key) makes. A line break is no letter.
fn letter(edit: &Edit) -> Option<char> {
    let mut chars = edit.text.chars();
    let first = chars.next().filter(|c| *c != '\n')?;
    chars.next().is_none().then_some(first)
}
impl Action {
    /// Take in the edit that follows, if both belong to one run of typing or of deleting.
    fn join(&mut self, next: &[Edit], after: i32, id: u64) -> bool {
        let ([edit], Some(at)) = (next, self.open) else {
            return false;
        };
        let (Some(new), Some(last)) = (letter(edit), self.edits.last_mut()) else {
            return false;
        };
        if at.elapsed() > PAUSE || last.inserted != edit.inserted {
            return false;
        }
        let end = last.offset + last.text.chars().count() as i32;
        if edit.inserted {
            // The space behind a word belongs to it, the next word does not.
            let word_ended = last.text.ends_with(char::is_whitespace) && !new.is_whitespace();
            if edit.offset != end || word_ended {
                return false;
            }
            last.text.push(new);
        } else if edit.offset == last.offset {
            last.text.push(new);
        } else if edit.offset + 1 == last.offset {
            last.text.insert(0, new);
            last.offset = edit.offset;
        } else {
            return false;
        }
        self.after = after;
        self.id = id;
        self.open = Some(Instant::now());
        true
    }
}
#[derive(Default)]
struct State {
    actions: Vec<Action>,
    index: usize,
    pending: Vec<Edit>,
    before: i32,
    next: u64,
    saved: u64,
}
#[derive(Clone)]
pub(crate) struct History(Rc<Inner>);
struct Inner {
    state: RefCell<State>,
    depth: Cell<usize>,
    restoring: Cell<bool>,
    buffer: glib::WeakRef<gtk::TextBuffer>,
}
impl History {
    pub fn new(buffer: &gtk::TextBuffer) -> Self {
        let this = Self(Rc::new(Inner {
            state: RefCell::new(State::default()),
            depth: Cell::new(0),
            restoring: Cell::new(false),
            buffer: buffer.downgrade(),
        }));
        let weak = Rc::downgrade(&this.0);
        buffer.connect_begin_user_action(move |b| {
            if let Some(h) = weak.upgrade() {
                if h.depth.get() == 0 {
                    h.state.borrow_mut().before = b
                        .iter_at_mark(&b.get_insert().expect("buffer insert mark"))
                        .offset();
                }
                h.depth.set(h.depth.get() + 1);
            }
        });
        let weak = Rc::downgrade(&this.0);
        buffer.connect_end_user_action(move |_| {
            if let Some(h) = weak.upgrade() {
                h.depth.set(h.depth.get().saturating_sub(1));
                if h.depth.get() == 0 {
                    Self(h).commit();
                }
            }
        });
        let weak = Rc::downgrade(&this.0);
        buffer.connect_insert_text(move |b, at, text| {
            if let Some(h) = weak.upgrade() {
                if !h.restoring.get() {
                    let mut s = h.state.borrow_mut();
                    if s.pending.is_empty() && h.depth.get() == 0 {
                        s.before = b
                            .iter_at_mark(&b.get_insert().expect("buffer insert mark"))
                            .offset();
                    }
                    s.pending.push(Edit {
                        offset: at.offset(),
                        text: text.to_string(),
                        inserted: true,
                    });
                }
            }
        });
        let weak = Rc::downgrade(&this.0);
        buffer.connect_delete_range(move |b, a, z| {
            if let Some(h) = weak.upgrade() {
                if !h.restoring.get() {
                    let text = b.text(a, z, true).unwrap_or_default().to_string();
                    let mut s = h.state.borrow_mut();
                    if s.pending.is_empty() && h.depth.get() == 0 {
                        s.before = b
                            .iter_at_mark(&b.get_insert().expect("buffer insert mark"))
                            .offset();
                    }
                    s.pending.push(Edit {
                        offset: a.offset(),
                        text,
                        inserted: false,
                    });
                }
            }
        });
        let weak = Rc::downgrade(&this.0);
        buffer.connect_changed(move |_| {
            if let Some(h) = weak.upgrade() {
                if h.depth.get() == 0 {
                    Self(h).commit();
                }
            }
        });
        this
    }
    fn commit(&self) {
        if self.0.restoring.get() {
            return;
        }
        let Some(b) = self.0.buffer.upgrade() else {
            return;
        };
        let cursor = b
            .iter_at_mark(&b.get_insert().expect("buffer insert mark"))
            .offset();
        let mut s = self.0.state.borrow_mut();
        if s.pending.is_empty() {
            return;
        }
        let index = s.index;
        s.actions.truncate(index);
        s.next += 1;
        let (edits, id, saved) = (std::mem::take(&mut s.pending), s.next, s.saved);
        // A step ends at a save, so that undo can go back to exactly that text.
        let last = s.actions.last_mut().filter(|action| action.id != saved);
        if last.is_some_and(|action| action.join(&edits, cursor, id)) {
            return;
        }
        // A letter that replaces a selection starts a run as well.
        let typed = edits.last().filter(|edit| letter(edit).is_some());
        let at_caret = typed.is_some_and(|edit| cursor == edit.offset + i32::from(edit.inserted));
        let action = Action {
            before: s.before,
            after: cursor,
            id,
            open: (at_caret && edits.len() <= 2).then(Instant::now),
            edits,
        };
        s.actions.push(action);
        s.index += 1;
    }
    /// The next letter starts a new step, as after a click elsewhere.
    pub fn end_step(&self) {
        let mut s = self.0.state.borrow_mut();
        // The last one, and the one that typing would go on with after undo.
        for at in [s.actions.len(), s.index] {
            if let Some(action) = at.checked_sub(1).and_then(|at| s.actions.get_mut(at)) {
                action.open = None;
            }
        }
    }
    pub fn mark_saved(&self) {
        self.commit();
        let mut s = self.0.state.borrow_mut();
        s.saved = if s.index == 0 {
            0
        } else {
            s.actions[s.index - 1].id
        };
    }
    pub fn invalidate_saved(&self) {
        self.0.state.borrow_mut().saved = u64::MAX;
    }
    pub fn at_saved(&self) -> bool {
        let s = self.0.state.borrow();
        let id = if s.index == 0 {
            0
        } else {
            s.actions[s.index - 1].id
        };
        s.pending.is_empty() && id == s.saved
    }
    /// Go one step back or forward; false when there is none.
    pub fn undo(&self, redo: bool) -> bool {
        self.commit();
        let Some(b) = self.0.buffer.upgrade() else {
            return false;
        };
        let (mut edits, cursor) = {
            let mut s = self.0.state.borrow_mut();
            let index = if redo {
                if s.index >= s.actions.len() {
                    return false;
                }
                s.index
            } else {
                if s.index == 0 {
                    return false;
                }
                s.index - 1
            };
            let action = &s.actions[index];
            let out = (
                action.edits.clone(),
                if redo { action.after } else { action.before },
            );
            s.index = if redo { index + 1 } else { index };
            out
        };
        self.end_step();
        if !redo {
            edits.reverse();
        }
        self.0.restoring.set(true);
        b.begin_user_action();
        for edit in edits {
            let mut at = b.iter_at_offset(edit.offset);
            if edit.inserted == redo {
                b.insert(&mut at, &edit.text);
            } else {
                let mut end = b.iter_at_offset(edit.offset + edit.text.chars().count() as i32);
                b.delete(&mut at, &mut end);
            }
        }
        b.place_cursor(&b.iter_at_offset(cursor.min(b.char_count())));
        b.end_user_action();
        self.0.restoring.set(false);
        true
    }
    pub fn set_loading(&self, loading: bool) {
        self.0.restoring.set(loading);
    }
    pub fn restoring(&self) -> bool {
        self.0.restoring.get()
    }
    pub fn len(&self) -> usize {
        self.0.state.borrow().actions.len()
    }
}
