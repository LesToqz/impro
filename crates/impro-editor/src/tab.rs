use crate::{
    gutter::{self, ViewChrome},
    highlight::{self, Highlighter},
    history::History,
    EditorPanel,
};
use gtk::prelude::*;
use impro_markdown::{LiveMarkdown, SlashMenu, MAX_BYTES};
use impro_ui::glide::Glide;
use std::{
    cell::{Cell, RefCell},
    path::{Path, PathBuf},
    rc::Rc,
    time::{Instant, SystemTime},
};
/// When the caret passes the left or right edge, so many letters more come into view.
const ROOM: i32 = 6;
/// Letters that are written from right to left, and signs that make others go that way: the blocks
/// that Unicode keeps for such scripts, and its marks for the direction.
fn from_right_to_left(c: char) -> bool {
    matches!(c,
        '\u{590}'..='\u{8ff}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{feff}'
        | '\u{10800}'..='\u{10fff}' | '\u{1e800}'..='\u{1efff}'
        | '\u{200f}' | '\u{202b}' | '\u{202e}' | '\u{2067}')
}
/// What a tab still has to take over from the settings of the panel. GTK measures all of its text
/// again for another font, so only the tab that is seen does this at once, and the others when they
/// are shown.
#[derive(Clone, Copy, Default)]
pub(crate) struct Outdated {
    pub syntax: bool,
    pub chrome: bool,
    pub font: bool,
    pub indent: bool,
}
/// Stable file-tab handle. Release handles when checking final buffer destruction.
pub struct EditorTab {
    panel: glib::WeakRef<EditorPanel>,
    outdated: Cell<Outdated>,
    path: RefCell<PathBuf>,
    resolved_path: RefCell<PathBuf>,
    pub(crate) language_name: Cell<&'static str>,
    pub buffer: gtk::TextBuffer,
    pub view: gtk::TextView,
    pub page: gtk::Overlay,
    pub source_scroll: gtk::ScrolledWindow,
    pub header: TabHeader,
    pub highlighter: Highlighter,
    pub chrome: ViewChrome,
    history: History,
    pub(crate) saved_text: RefCell<String>,
    pub(crate) saved_chars: Cell<i32>,
    pub(crate) mtime: Cell<SystemTime>,
    pub(crate) format: RefCell<crate::file::Format>,
    pub(crate) deleted: Cell<bool>,
    /// Another program removed the file (`deleted` is for the explorer's own command).
    pub(crate) missing: Cell<bool>,
    /// Another program changed the file while this tab has edits: the time of that version.
    pub(crate) conflict: Cell<Option<SystemTime>>,
    /// When impro last learned or decided what is on disk: older looks at the file do not count.
    pub(crate) known_at: Cell<Instant>,
    /// The text of another version is being taken over.
    reloading: Cell<bool>,
    pub(crate) closed: Cell<bool>,
    pub(crate) saving: Cell<bool>,
    pub(crate) md_renderer: RefCell<Option<Rc<LiveMarkdown>>>,
    pub(crate) slash_menu: RefCell<Option<Rc<SlashMenu>>>,
    md_mode: Cell<&'static str>,
    md_large: Cell<bool>,
    md_toggle: RefCell<Option<gtk::Box>>,
    md_button: RefCell<Option<gtk::Button>>,
    restore: Rc<RefCell<Option<glib::SourceId>>>,
    pub(crate) revision: Cell<u64>,
    pub(crate) loading: Cell<bool>,
    /// The view goes with the caret, until the person scrolls away from it.
    follow: Cell<bool>,
    /// A correction of the view waits or runs.
    following: Cell<bool>,
    /// Changes nothing, but GTK lays out again the lines that get it.
    nudge: gtk::TextTag,
    /// The line that `show_at_top` keeps at the top of the view.
    aim: RefCell<Option<gtk::TextMark>>,
    max_load_slice: Cell<std::time::Duration>,
    /// The widths of a tab and of a letter in pixels.
    tab_width: Cell<i32>,
    letter: Cell<i32>,
    /// The view is about to look whether the caret is at its left or right edge.
    passing: Cell<bool>,
    paint_source: Rc<RefCell<Option<glib::SourceId>>>,
    preview: Cell<bool>,
    /// The deferred comparison with the saved text (see `sync_dirty`).
    dirty_check: RefCell<Option<glib::SourceId>>,
    /// In front of the closing quotes and brackets that were added for the user.
    pairs: RefCell<Vec<gtk::TextMark>>,
}
impl EditorTab {
    pub(crate) fn new(
        panel: &EditorPanel,
        path: PathBuf,
        doc: crate::file::Document,
        language_name: &'static str,
    ) -> Rc<Self> {
        let trace_start = std::time::Instant::now();
        let trace = |label: &str| {
            if std::env::var_os("IMPRO_EDITOR_TRACE").is_some() {
                eprintln!("tab {label}: {:?}", trace_start.elapsed());
            }
        };
        let format = doc.format();
        let buffer = gtk::TextBuffer::new(None::<&gtk::TextTagTable>);
        // Publish the first screen before applying the remaining document in idle slices.
        let mut first_end = doc.text.len().min(4096);
        while !doc.text.is_char_boundary(first_end) {
            first_end -= 1;
        }
        buffer.set_text(&doc.text[..first_end]);
        buffer.place_cursor(&buffer.start_iter());
        buffer.set_modified(false);
        let initial_apply = trace_start.elapsed();
        trace("text");
        let view = gtk::TextView::with_buffer(&buffer);
        view.set_pixels_above_lines(1);
        view.set_pixels_below_lines(1);
        view.set_wrap_mode(gtk::WrapMode::None);
        view.set_left_margin(0);
        if std::env::var_os("IMPRO_EDITOR_TRACE").is_some() {
            let once = Rc::new(Cell::new(false));
            let seen = once.clone();
            view.connect_draw(move |v, _| {
                if !seen.replace(true) {
                    eprintln!(
                        "view draw before: {:?} visible={:?}",
                        trace_start.elapsed(),
                        v.visible_rect()
                    );
                }
                glib::Propagation::Proceed
            });
            let once = Rc::new(Cell::new(false));
            view.connect_local("draw", true, move |_| {
                if !once.replace(true) {
                    eprintln!("view draw after: {:?}", trace_start.elapsed());
                }
                Some(false.to_value())
            });
        }
        trace("view");
        let highlighter = Highlighter::new(&view, &panel.syntax_style(), language_name);
        highlighter.set_active(false);
        view.set_editable(false);
        trace("syntax");
        let chrome = ViewChrome::new(&view, &panel.chrome());
        chrome.set_line_numbers(panel.line_numbers());
        chrome.set_highlight_line(panel.highlight_line());
        let source_scroll =
            gtk::ScrolledWindow::new(None::<&gtk::Adjustment>, None::<&gtk::Adjustment>);
        // The editor is the one pane with scrollbars: classic lanes beside the text (not
        // overlay indicators), drawn as boxed tracks by editor.css.
        source_scroll
            .style_context()
            .add_class("impro-editor-scroll");
        source_scroll.set_overlay_scrolling(false);
        let text = view.downgrade();
        let glide = Glide::add(&source_scroll, &view, move || {
            text.upgrade().map_or(20.0, |view| line_height(&view))
        });
        let page = gtk::Overlay::new();
        page.add(&source_scroll);
        let header = TabHeader::new("Close file", None);
        let history = History::new(&buffer);
        history.set_loading(true);
        let tab = Rc::new(Self {
            outdated: Cell::default(),
            panel: panel.downgrade(),
            language_name: Cell::new(language_name),
            path: RefCell::new(path),
            resolved_path: RefCell::new(doc.resolved_path),
            saved_chars: Cell::new(buffer.char_count()),
            buffer: buffer.clone(),
            view: view.clone(),
            page: page.clone(),
            source_scroll,
            header,
            highlighter,
            chrome,
            history,
            saved_text: RefCell::new(doc.text),
            mtime: Cell::new(doc.mtime),
            format: RefCell::new(format),
            deleted: Cell::new(false),
            missing: Cell::new(false),
            conflict: Cell::new(None),
            known_at: Cell::new(Instant::now()),
            reloading: Cell::new(false),
            closed: Cell::new(false),
            saving: Cell::new(false),
            md_renderer: RefCell::new(None),
            slash_menu: RefCell::new(None),
            md_mode: Cell::new("source"),
            md_large: Cell::new(false),
            md_toggle: RefCell::new(None),
            md_button: RefCell::new(None),
            restore: Rc::new(RefCell::new(None)),
            revision: Cell::new(0),
            loading: Cell::new(true),
            follow: Cell::new(false),
            following: Cell::new(false),
            nudge: gtk::TextTag::builder().scale(1.0).build(),
            aim: RefCell::new(None),
            max_load_slice: Cell::new(initial_apply),
            tab_width: Cell::new(0),
            letter: Cell::new(1),
            passing: Cell::new(false),
            paint_source: Rc::new(RefCell::new(None)),
            preview: Cell::new(false),
            dirty_check: RefCell::new(None),
            pairs: RefCell::new(Vec::new()),
        });
        let weak = Rc::downgrade(&tab);
        impro_ui::widgets::connect_child_position(&tab.page, move |child, rect| {
            let Some(tab) = weak.upgrade() else {
                return false;
            };
            let toggle = tab.md_toggle.borrow().clone();
            match toggle {
                Some(toggle) if child == toggle.upcast_ref::<gtk::Widget>() => {
                    *rect = tab.toggle_rect(child);
                    true
                }
                _ => false,
            }
        });
        let weak = Rc::downgrade(&tab);
        tab.header.close.connect_clicked(move |_| {
            if let Some(t) = weak.upgrade() {
                if let Some(p) = t.panel.upgrade() {
                    p.close_tab(&t, |_| {});
                }
            }
        });
        let weak = Rc::downgrade(&tab);
        tab.header
            .widget
            .connect_button_press_event(move |_, event| {
                if event.button() == 2 {
                    if let Some(t) = weak.upgrade() {
                        if let Some(p) = t.panel.upgrade() {
                            p.close_tab(&t, |_| {});
                        }
                    }
                    return glib::Propagation::Stop;
                }
                // A double click keeps a preview tab.
                if event.button() == 1 && event.event_type() == gdk::EventType::DoubleButtonPress {
                    if let Some(t) = weak.upgrade() {
                        t.set_preview(false);
                    }
                }
                glib::Propagation::Proceed
            });
        let weak = Rc::downgrade(&tab);
        buffer.connect_changed(move |_| {
            if let Some(t) = weak.upgrade() {
                if t.loading.get() {
                    return;
                }
                t.revision.set(t.revision.get() + 1);
                t.follow_caret();
                t.pass_edge();
                // Editing keeps a preview tab.
                if t.preview.get() {
                    t.set_preview(false);
                }
                t.flush_edit();
                if !t.history.restoring() {
                    t.sync_dirty();
                }
                if let Some(p) = t.panel.upgrade() {
                    p.update_status();
                    p.refresh_find_soon();
                }
            }
        });
        let weak = Rc::downgrade(&tab);
        buffer.connect_modified_changed(move |_| {
            if let Some(t) = weak.upgrade() {
                if t.loading.get() {
                    return;
                }
                t.update_title();
                if let Some(p) = t.panel.upgrade() {
                    p.dirty_changed();
                    p.update_notice();
                    // Learn at the first edit, not at the save, that this is an old version.
                    if t.buffer.is_modified() && !t.deleted.get() && !t.reloading.get() {
                        p.check_tabs(vec![t.clone()]);
                    }
                }
            }
        });
        let weak = Rc::downgrade(&tab);
        buffer.connect_mark_set(move |_, _, mark| {
            if let Some(t) = weak.upgrade() {
                if mark.name().as_deref() == Some("insert") {
                    t.follow_caret();
                }
                if let Some(p) = t.panel.upgrade() {
                    p.update_status();
                }
            }
        });
        let weak = Rc::downgrade(&tab);
        view.connect_key_press_event(move |_, event| {
            if let Some(t) = weak.upgrade() {
                if let Some(p) = t.panel.upgrade() {
                    return if p.handle_key(event) {
                        glib::Propagation::Stop
                    } else {
                        glib::Propagation::Proceed
                    };
                }
            }
            glib::Propagation::Proceed
        });
        if let Some(tags) = buffer.tag_table() {
            tags.add(&tab.nudge);
        }
        // GTK measures a large file for seconds, from the top. The lines above the visible ones grow
        // meanwhile and push the view away from where the caret went, to the end for example.
        let weak = Rc::downgrade(&tab);
        tab.source_scroll.vadjustment().connect_changed(move |_| {
            let Some(t) = weak.upgrade() else {
                return;
            };
            if !t.follow.get() || t.following.replace(true) {
                return;
            }
            // Before the next picture, but not in here: a correction makes GTK measure more lines,
            // which would ask for the next correction, and so on. GTK scrolls between the two steps.
            for (priority, last) in [(115, false), (119, true)] {
                let weak = Rc::downgrade(&t);
                glib::idle_add_local_full(glib::Priority::from(priority), move || {
                    if let Some(t) = weak.upgrade() {
                        t.keep_caret_in_view(last);
                        if last {
                            t.following.set(false);
                        }
                    }
                    glib::ControlFlow::Break
                });
            }
        });
        let weak = Rc::downgrade(&tab);
        if let Some(bar) = tab.source_scroll.vscrollbar() {
            if let Ok(bar) = bar.downcast::<gtk::Range>() {
                bar.connect_change_value(move |_, _, _| {
                    if let Some(t) = weak.upgrade() {
                        t.follow.set(false);
                        t.drop_aim();
                    }
                    glib::Propagation::Proceed
                });
            }
        }
        let weak = Rc::downgrade(&tab);
        glide.connect_by_hand(move || {
            if let Some(t) = weak.upgrade() {
                t.follow.set(false);
                t.drop_aim();
            }
        });
        let weak = Rc::downgrade(&tab);
        view.connect_scroll_event(move |_, _| {
            if let Some(t) = weak.upgrade() {
                t.follow.set(false);
                t.drop_aim();
            }
            glib::Propagation::Proceed
        });
        let weak = panel.downgrade();
        view.connect_scroll_event(move |_, event| {
            if event.state().contains(gdk::ModifierType::CONTROL_MASK) {
                if let Some(p) = weak.upgrade() {
                    let step = match event.direction() {
                        gdk::ScrollDirection::Up => 1,
                        gdk::ScrollDirection::Down => -1,
                        _ => {
                            let (_, y) = event.delta();
                            if y > 0.0 {
                                -1
                            } else if y < 0.0 {
                                1
                            } else {
                                0
                            }
                        }
                    };
                    if step != 0 {
                        p.zoom(step);
                    }
                }
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        });
        let weak = Rc::downgrade(&tab);
        view.connect_move_cursor(move |view, step, count, select| {
            let Some(t) = weak.upgrade() else {
                return;
            };
            t.pass_edge();
            if step == gtk::MovementStep::VisualPositions && t.in_long_line() {
                view.stop_signal_emission_by_name("move-cursor");
                view.emit_move_cursor(gtk::MovementStep::LogicalPositions, count, select);
            }
        });
        let weak = Rc::downgrade(&tab);
        page.connect_destroy(move |_| {
            if let Some(t) = weak.upgrade() {
                t.destroy();
            }
        });
        let weak = Rc::downgrade(&tab);
        view.connect_style_updated(move |_| {
            if let Some(t) = weak.upgrade() {
                t.set_tab_stops();
            }
        });
        tab.chrome.set_font_family(panel.font_family().as_deref());
        trace("signals");
        tab.set_font_size(panel.font_size());
        trace("font");
        tab.update_title();
        trace("done");
        let complete = tab.initial_load_offset() == tab.saved_text.borrow().len();
        if complete {
            tab.load_rest();
        }
        tab
    }
    pub(crate) fn initial_load_offset(&self) -> usize {
        let text = self.saved_text.borrow();
        let mut end = text.len().min(4096);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        end
    }
    /// How long the text took to go into the buffer, without GTK's later layout and drawing.
    pub fn max_load_slice(&self) -> std::time::Duration {
        self.max_load_slice.get()
    }
    /// Put in what follows the first lines, all at once and not recorded as an edit. That takes a
    /// fraction of a second even for the largest files. In small pieces it took up to a minute,
    /// because GTK measures and paints the text again after each of them.
    pub(crate) fn load_rest(self: &Rc<Self>) {
        if self.closed.get() {
            return;
        }
        let started = std::time::Instant::now();
        // Copied, because GTK emits synchronous signals.
        let rest = self.saved_text.borrow()[self.initial_load_offset()..].to_string();
        if !rest.is_empty() {
            self.buffer.insert(&mut self.buffer.end_iter(), &rest);
        }
        self.max_load_slice
            .set(self.max_load_slice.get().max(started.elapsed()));
        // The caret stays where it is: at the start, unless the user moved it before.
        self.saved_chars.set(self.buffer.char_count());
        self.buffer.set_modified(false);
        self.history.set_loading(false);
        self.loading.set(false);
        self.view.set_editable(true);
        if is_markdown(&self.path()) {
            self.sync_markdown();
        } else {
            self.sync_slash_menu();
        }
        let panel = self.panel.upgrade().filter(|panel| {
            let shown = panel.current_tab();
            shown.is_some_and(|tab| Rc::ptr_eq(&tab, self))
        });
        self.highlighter.set_active(panel.is_some());
        if let Some(panel) = panel {
            // So far the find bar knows only the beginning.
            panel.refresh_find();
        }
        self.update_title();
        // A new note has a title and nothing else yet: write below it, not in front of it.
        let only_title = |text: &str| {
            let title = text.strip_prefix("# ").and_then(|t| t.split_once('\n'));
            title.is_some_and(|(_, below)| below == "\n")
        };
        if is_markdown(&self.path()) && only_title(&self.saved_text.borrow()) {
            self.buffer.place_cursor(&self.buffer.end_iter());
        }
    }
    /// The caret was moved or used in this tab.
    fn follow_caret(&self) {
        self.drop_aim();
        let (start, end) = self.buffer.bounds();
        // Selecting everything moves the caret, but not the view.
        let all = self.buffer.selection_bounds() == Some((start, end));
        self.follow
            .set(self.view.is_focus() && !self.reloading.get() && !all);
    }
    /// Whether the caret is in a line in which a step to the left or right takes GTK long: it works
    /// out all places that a caret can have there, one by one, and each takes longer in a longer line.
    /// With 20,000 letters that is 8 s. A step in the text goes to the same place, unless a part of
    /// the line is written from right to left.
    fn in_long_line(&self) -> bool {
        let mut start = self.buffer.iter_at_offset(self.cursor());
        if self.view.wrap_mode() != gtk::WrapMode::None || start.chars_in_line() < 200 {
            return false;
        }
        start.set_line_offset(0);
        let mut end = start;
        end.forward_to_line_end();
        let line = self.buffer.text(&start, &end, true);
        line.is_some_and(|line| !line.chars().any(from_right_to_left))
    }
    /// A key moves the caret. At the left or right edge GTK would glide on by one letter for each
    /// key, which takes eight pictures of the whole view. So go on by some letters, and at once.
    fn pass_edge(self: &Rc<Self>) {
        if self.passing.replace(true) {
            return;
        }
        let weak = Rc::downgrade(self);
        // GTK has measured the line then and wants to glide, and the next picture is still to come.
        glib::idle_add_local_full(glib::Priority::from(115), move || {
            if let Some(t) = weak.upgrade() {
                t.passing.set(false);
                t.go_on_sideways();
            }
            glib::ControlFlow::Break
        });
    }
    fn go_on_sideways(&self) {
        let wraps = self.view.wrap_mode() != gtk::WrapMode::None;
        if wraps || !self.follow.get() || self.closed.get() {
            return;
        }
        let (letter, seen) = (self.letter.get(), self.view.visible_rect());
        let caret = self
            .view
            .iter_location(&self.buffer.iter_at_offset(self.cursor()));
        let (left, right) = (caret.x(), caret.x() + caret.width());
        let target = if right + letter > seen.x() + seen.width() {
            right + ROOM * letter - seen.width()
        } else if left - letter < seen.x() {
            left - ROOM * letter
        } else {
            return;
        };
        // GTK glides a longer way, so that the eye can follow.
        if (target - seen.x()).abs() <= 5 * ROOM * letter {
            let bar = self.source_scroll.hadjustment();
            bar.set_value(f64::from(target));
        }
    }
    /// Show a line at the top of the view.
    pub(crate) fn show_at_top(self: &Rc<Self>, line: i32) {
        self.hold(self.buffer.iter_at_line(line).offset(), 0);
    }
    /// A place in the text and how far below the top of the view it is: the caret if it is in view,
    /// else the first line.
    fn place(&self) -> (i32, i32) {
        let seen = self.view.visible_rect();
        let caret = self.buffer.iter_at_offset(self.cursor());
        let line = self.view.iter_location(&caret);
        let in_view = line.y() >= seen.y() && line.y() + line.height() <= seen.y() + seen.height();
        let at = if in_view {
            caret
        } else {
            self.view.line_at_y(seen.y()).0
        };
        (at.offset(), self.view.iter_location(&at).y() - seen.y())
    }
    /// Show the text at `offset` this far below the top of the view. GTK measures the lines above it
    /// little by little, which pushes it away, so put it back until nothing moves any more or the
    /// person does something.
    fn hold(self: &Rc<Self>, offset: i32, below: i32) {
        self.drop_aim();
        let at = self.buffer.iter_at_offset(offset);
        let mark = self
            .buffer
            .create_mark(None, &at, true)
            .expect("buffer mark");
        self.aim.replace(Some(mark.clone()));
        let weak = Rc::downgrade(self);
        let (seen, still) = (Cell::new((f64::NAN, f64::NAN)), Cell::new(0));
        self.view.add_tick_callback(move |view, _| {
            let Some(t) = weak
                .upgrade()
                .filter(|t| t.aim.borrow().as_ref() == Some(&mark))
            else {
                return glib::ControlFlow::Break;
            };
            let line = view.iter_location(&t.buffer.iter_at_mark(&mark));
            let bar = t.source_scroll.vadjustment();
            bar.set_value(bar.value() + f64::from(line.y() - view.visible_rect().y() - below));
            let now = (bar.value(), bar.upper());
            still.set(if seen.replace(now) == now {
                still.get() + 1
            } else {
                0
            });
            if still.get() < 60 {
                return glib::ControlFlow::Continue;
            }
            t.drop_aim();
            glib::ControlFlow::Break
        });
    }
    fn drop_aim(&self) {
        if let Some(mark) = self.aim.take() {
            self.buffer.delete_mark(&mark);
        }
    }
    fn keep_caret_in_view(&self, last: bool) {
        if !self.follow.get() || self.closed.get() || self.markdown_mode() == Some("preview") {
            return;
        }
        let Some(caret) = self.buffer.get_insert() else {
            return;
        };
        let end = self.buffer.iter_at_mark(&caret);
        let line = self.view.iter_location(&end);
        let seen = self.view.visible_rect();
        let (top, bottom) = (line.y(), line.y() + line.height());
        if top >= seen.y() && bottom <= seen.y() + seen.height() {
            return;
        }
        if last {
            // Straight there. GTK would glide, and draw all the lines on the way that it has not
            // measured yet, which takes seconds.
            let target = if top < seen.y() {
                top
            } else {
                bottom - seen.height()
            };
            self.source_scroll
                .vadjustment()
                .set_value(f64::from(target));
            return;
        }
        // Makes GTK measure the lines around the caret. It would wait until the whole file is
        // measured, but a line that needs a new layout makes it do so before the next picture.
        self.view.scroll_mark_onscreen(&caret);
        let mut start = end;
        if start.backward_char() {
            self.buffer.apply_tag(&self.nudge, &start, &end);
            self.buffer.remove_tag(&self.nudge, &start, &end);
        }
    }
    pub fn path(&self) -> PathBuf {
        self.path.borrow().clone()
    }
    pub fn ending(&self) -> &'static str {
        self.format.borrow().ending
    }
    pub fn encoding(&self) -> impro_core::textfile::Encoding {
        self.format.borrow().encoding
    }
    pub fn deleted(&self) -> bool {
        self.deleted.get()
    }
    pub fn is_closed(&self) -> bool {
        self.closed.get()
    }
    pub fn cursor(&self) -> i32 {
        self.buffer
            .iter_at_mark(&self.buffer.get_insert().expect("buffer insert mark"))
            .offset()
    }
    pub fn text(&self) -> String {
        crate::buffer_text(&self.buffer)
    }
    /// Another one after each change, also while the file loads.
    pub(crate) fn find_revision(&self) -> (u64, i32) {
        (self.revision.get(), self.buffer.char_count())
    }
    pub fn history_len(&self) -> usize {
        self.history.len()
    }
    pub fn markdown_mode(&self) -> Option<&'static str> {
        self.md_renderer
            .borrow()
            .as_ref()
            .map(|_| self.md_mode.get())
    }
    pub fn markdown_location(&self) -> &'static str {
        let Some(panel) = self.panel.upgrade() else {
            return "standalone";
        };
        let Some(root) = panel.root() else {
            return "standalone";
        };
        let path = self.resolved_path.borrow().clone();
        if !path.starts_with(&root) {
            return "outside";
        }
        if path.starts_with(root.join(".impro/Notes"))
            && impro_core::notes::is_note_path(Some(&path))
        {
            "note"
        } else {
            "project"
        }
    }
    pub fn language(&self) -> String {
        if is_markdown(&self.path()) {
            let mode = if self.md_mode.get() == "preview" {
                "Live"
            } else {
                "Source"
            };
            format!(
                "Markdown ({mode}){}",
                if self.md_large.get() {
                    " — live preview disabled above 1 MiB"
                } else {
                    ""
                }
            )
        } else {
            self.language_name.get().into()
        }
    }
    pub(crate) fn set_path(self: &Rc<Self>, path: PathBuf) {
        self.resolved_path.replace(path.clone());
        self.path.replace(path);
        self.missing.set(false);
        self.known_at.set(Instant::now());
        self.detect_language();
        self.sync_markdown();
        self.sync_slash_menu();
        self.update_title();
    }
    pub(crate) fn set_resolved_path(self: &Rc<Self>, path: PathBuf) {
        self.resolved_path.replace(path);
        self.sync_markdown();
    }
    fn detect_language(&self) {
        let path = self.path();
        let known = highlight::language_name(&path.to_string_lossy(), "");
        let language = if known != "Plain Text" {
            known
        } else {
            let mut end = self.buffer.start_iter();
            end.forward_to_line_end();
            let text = self
                .buffer
                .text(&self.buffer.start_iter(), &end, false)
                .unwrap_or_default();
            highlight::language_name(&path.to_string_lossy(), &text)
        };
        self.language_name.set(language);
        self.highlighter
            .set_language(if self.md_mode.get() == "preview" {
                "Plain Text"
            } else {
                language
            });
    }
    pub fn update_title(&self) {
        let path = self.path();
        self.header.set_title(&format!(
            "{}{}",
            path.file_name().unwrap_or_default().to_string_lossy(),
            if self.deleted.get() || self.missing.get() {
                " (deleted)"
            } else {
                ""
            }
        ));
        // Unsaved changes show as a dot before the title, as in Zed.
        self.header.set_dirty(self.buffer.is_modified());
        self.header.set_conflict(
            self.deleted.get() || self.missing.get() || self.conflict.get().is_some(),
        );
        self.header
            .widget
            .set_tooltip_text(Some(&impro_core::text::wrappable(&path.to_string_lossy())));
    }
    /// Opened by a single click in the explorer: the next such open replaces this tab, until
    /// it is edited, its tab is double-clicked or the file is opened for editing.
    pub fn is_preview(&self) -> bool {
        self.preview.get()
    }
    pub(crate) fn set_preview(&self, preview: bool) {
        self.preview.set(preview);
        self.header.set_preview(preview);
    }
    pub(crate) fn sync_dirty(self: &Rc<Self>) {
        if let Some(id) = self.dirty_check.take() {
            id.remove();
        }
        let at_saved = self.history.at_saved();
        if at_saved || self.deleted.get() || self.buffer.char_count() != self.saved_chars.get() {
            self.buffer.set_modified(self.deleted.get() || !at_saved);
            return;
        }
        // As long as the saved text, but elsewhere in the history: it may have been edited
        // back by hand. Compare once typing pauses instead of copying the buffer per keystroke.
        self.buffer.set_modified(true);
        let weak = Rc::downgrade(self);
        let id = glib::timeout_add_local_once(std::time::Duration::from_millis(300), move || {
            let Some(t) = weak.upgrade() else {
                return;
            };
            t.dirty_check.take();
            if !t.closed.get()
                && !t.history.at_saved()
                && t.buffer.char_count() == t.saved_chars.get()
                && t.text() == *t.saved_text.borrow()
            {
                t.buffer.set_modified(t.deleted.get());
            }
        });
        self.dirty_check.replace(Some(id));
    }
    pub(crate) fn mark_saved(self: &Rc<Self>, text: String, revision: u64) {
        self.known_at.set(Instant::now());
        self.saved_chars.set(text.chars().count() as i32);
        self.saved_text.replace(text);
        self.deleted.set(false);
        if self.revision.get() == revision {
            self.history.mark_saved();
        } else {
            self.history.invalidate_saved();
        }
        self.sync_dirty();
        self.update_title();
    }
    /// Whether this tab shows the file at `resolved`, under whatever name it was opened.
    pub(crate) fn shows(&self, resolved: &Path) -> bool {
        !self.deleted.get() && *self.resolved_path.borrow() == resolved
    }
    /// Open, and neither loading nor being saved.
    pub(crate) fn settled(&self) -> bool {
        !self.closed.get() && !self.loading.get() && !self.saving.get()
    }
    /// The time of the version on disk that this tab knows.
    pub(crate) fn disk_time(&self) -> SystemTime {
        self.conflict.get().unwrap_or(self.mtime.get())
    }
    /// Whether the text has changes that are lost with the tab. A deleted file counts as modified,
    /// but the person removed the text they saved.
    pub(crate) fn edited(&self) -> bool {
        self.buffer.is_modified()
            && !(self.deleted.get() && self.text() == *self.saved_text.borrow())
    }
    /// Take over the text another program wrote, as one step for undo. Caret and scroll position
    /// stay where they are as far as the new text allows.
    pub(crate) fn load_again(self: &Rc<Self>, doc: crate::file::Document) {
        let preview = self.preview.get();
        self.reloading.set(true);
        let old = self.text();
        if old != doc.text {
            let b = &self.buffer;
            let (start, end, new) = crate::file::difference(&old, &doc.text);
            let (start, end) = (start as i32, end as i32);
            let replaced = |offset: i32| start < offset && offset < end;
            let caret = b.iter_at_offset(self.cursor());
            let (caret, line, column) = (caret.offset(), caret.line(), caret.line_offset());
            let top = self.view.line_at_y(self.view.visible_rect().y()).0.offset();
            let scroll = self.source_scroll.vadjustment().value();
            b.begin_user_action();
            b.delete(&mut b.iter_at_offset(start), &mut b.iter_at_offset(end));
            b.insert(&mut b.iter_at_offset(start), new);
            if replaced(caret) {
                let mut at = b.iter_at_line(line.min(b.line_count() - 1));
                let mut last = at;
                if !last.ends_line() {
                    last.forward_to_line_end();
                }
                at.set_line_offset(column.min(last.line_offset()));
                b.place_cursor(&at);
            } else if caret == start {
                // In front of the new text, not pushed behind it.
                b.place_cursor(&b.iter_at_offset(start));
            }
            b.end_user_action();
            if replaced(top) {
                self.restore_scroll(scroll);
            }
        }
        self.format.replace(doc.format());
        self.mtime.set(doc.mtime);
        self.conflict.set(None);
        self.missing.set(false);
        self.mark_saved(doc.text, self.revision.get());
        self.set_preview(preview);
        self.reloading.set(false);
    }
    /// The caret is in front of a closing quote or bracket that was added for the user.
    pub(crate) fn remember_pair(&self) {
        let at = self
            .buffer
            .iter_at_mark(&self.buffer.get_insert().expect("buffer insert mark"));
        // Right gravity: text typed between the two pushes the mark along with the closing one.
        let Some(mark) = self.buffer.create_mark(None, &at, false) else {
            return;
        };
        let oldest = {
            let mut pairs = self.pairs.borrow_mut();
            pairs.push(mark);
            (pairs.len() > 64).then(|| pairs.remove(0))
        };
        if let Some(mark) = oldest {
            self.buffer.delete_mark(&mark);
        }
    }
    /// Backspace between a quote or bracket and the partner that was added for it, with nothing
    /// in between, removes both. A pair the user typed stays theirs.
    pub(crate) fn remove_empty_pair(&self) -> bool {
        if self.buffer.has_selection() {
            return false;
        }
        let mut end = self
            .buffer
            .iter_at_mark(&self.buffer.get_insert().expect("buffer insert mark"));
        let (offset, mut start) = (end.offset(), end);
        if !start.backward_char() {
            return false;
        }
        if !matches!(
            (start.char(), end.char()),
            (Some('('), Some(')'))
                | (Some('['), Some(']'))
                | (Some('{'), Some('}'))
                | (Some('\''), Some('\''))
                | (Some('"'), Some('"'))
        ) {
            return false;
        }
        let pairs = self.pairs.borrow().clone();
        let Some(mark) = pairs
            .iter()
            .find(|mark| self.buffer.iter_at_mark(*mark).offset() == offset)
        else {
            return false;
        };
        self.pairs.borrow_mut().retain(|other| other != mark);
        self.buffer.delete_mark(mark);
        end.forward_char();
        self.buffer.begin_user_action();
        self.buffer.delete(&mut start, &mut end);
        self.buffer.end_user_action();
        true
    }
    pub fn undo(self: &Rc<Self>, redo: bool) {
        if !self.view.is_editable() {
            return;
        }
        if self.history.undo(redo) {
            // Show what was undone, wherever the person was reading.
            if let Some(caret) = self.buffer.get_insert() {
                self.view.scroll_mark_onscreen(&caret);
            }
        }
        self.sync_dirty();
        if let Some(p) = self.panel.upgrade() {
            p.update_status();
        }
    }
    pub fn set_font_size(&self, size: i32) {
        self.chrome.set_font_size(size);
        self.set_tab_stops();
        self.style_markdown();
    }
    /// Take over what changed in the panel: now if the tab is seen, else when it is.
    pub(crate) fn update_look(&self, changed: Outdated, seen: bool) {
        let before = self.outdated.get();
        let outdated = Outdated {
            syntax: before.syntax || changed.syntax,
            chrome: before.chrome || changed.chrome,
            font: before.font || changed.font,
            indent: before.indent || changed.indent,
        };
        let Some(panel) = self.panel.upgrade().filter(|_| seen) else {
            self.outdated.set(outdated);
            return;
        };
        self.outdated.take();
        if outdated.syntax {
            self.highlighter.set_style(&panel.syntax_style());
        }
        if outdated.chrome {
            self.chrome.apply(&panel.chrome());
        }
        if outdated.font {
            let family = panel.font_family();
            self.chrome.set_font(panel.font_size(), family.as_deref());
        }
        if outdated.font || outdated.indent {
            self.set_tab_stops();
        }
        if outdated.syntax || outdated.chrome || outdated.font {
            self.style_markdown();
        }
    }
    pub fn set_tab_stops(&self) {
        let letters = self.panel.upgrade().map(|p| p.indent_width()).unwrap_or(4);
        let layout = gutter::layout_for(&self.view, &" ".repeat(letters as usize));
        let width = layout.pixel_size().0;
        self.letter.set((width / letters as i32).max(1));
        self.make_room();
        // The style of the view changes also when the keyboard comes or goes, and GTK measures the
        // whole text again after `set_tabs`.
        if self.tab_width.replace(width) != width {
            let mut tabs = pango::TabArray::new(1, true);
            tabs.set_tab(0, pango::TabAlign::Left, width);
            self.view.set_tabs(&tabs);
        }
    }
    /// Leave room for some letters to the right of the longest line (see `go_on_sideways`).
    fn make_room(&self) {
        if self.view.wrap_mode() == gtk::WrapMode::None {
            self.view.set_right_margin(ROOM * self.letter.get());
        }
    }
    pub(crate) fn style_markdown(&self) {
        let renderer = self.md_renderer.borrow().clone();
        if let (Some(r), Some(p)) = (renderer, self.panel.upgrade()) {
            r.set_style(&p.syntax_style(), &p.chrome(), p.font_size());
        }
    }
    pub(crate) fn sync_markdown(self: &Rc<Self>) {
        if self.closed.get() {
            return;
        }
        if !is_markdown(&self.path()) {
            let renderer = self.md_renderer.take();
            if let Some(r) = renderer {
                r.set_enabled(false);
                r.destroy();
                self.make_room();
            }
            self.md_mode.set("source");
            if let Some(p) = self.panel.upgrade() {
                self.chrome.set_line_numbers(p.line_numbers());
                self.chrome.set_highlight_line(p.highlight_line());
            }
            self.detect_language();
            self.sync_toggle(false);
            self.sync_slash_menu();
            return;
        }
        let Some(panel) = self.panel.upgrade() else {
            return;
        };
        let created = self.md_renderer.borrow().is_none();
        if created {
            let weak = panel.downgrade();
            let tab = Rc::downgrade(self);
            let renderer = LiveMarkdown::new(
                &self.view,
                move |path| {
                    if let Some(p) = weak.upgrade() {
                        p.open_file(path);
                    }
                },
                move || tab.upgrade().map(|t| t.path()),
            );
            let (project, heading, missing) =
                (panel.downgrade(), panel.downgrade(), panel.downgrade());
            renderer.set_link_host(Some(Rc::new(impro_markdown::livemd::LinkHost {
                project: Box::new(move || project.upgrade().and_then(|p| p.root())),
                open_heading: Box::new(move |path, name| {
                    if let Some(p) = heading.upgrade() {
                        p.open_heading(path, name);
                    }
                }),
                missing: Box::new(move |name| {
                    if let Some(p) = missing.upgrade() {
                        p.error(format!(
                            "No file in this project is called \u{201c}{name}\u{201d}."
                        ));
                    }
                }),
            })));
            renderer.set_code_highlighter(Some(std::sync::Arc::new(|language, text| {
                let as_file = format!("code.{language}");
                let target = if highlight::language_name(&as_file, "") == "Plain Text" {
                    language
                } else {
                    as_file.as_str()
                };
                highlight::tokenize(target, text)
                    .into_iter()
                    .map(|(start, end, kind)| impro_markdown::livemd::CodeRun {
                        start,
                        end,
                        kind: kind.to_string(),
                    })
                    .collect()
            })));
            renderer.set_readable_width(panel.md_readable_width());
            self.md_renderer.replace(Some(Rc::new(renderer)));
            self.style_markdown();
        }
        let location = self.markdown_location();
        self.sync_toggle(location == "project");
        let mode = if location == "outside" {
            "source"
        } else if location == "note" || created && panel.md_live_preview() {
            "preview"
        } else {
            self.md_mode.get()
        };
        self.set_markdown_mode(mode);
    }
    fn sync_toggle(self: &Rc<Self>, visible: bool) {
        if !visible {
            let toggle = self.md_toggle.take();
            self.md_button.replace(None);
            if let Some(t) = toggle {
                unsafe {
                    t.destroy();
                }
            }
            return;
        }
        if self.md_toggle.borrow().is_some() {
            return;
        }
        // One square button in the editor's top-right corner, ruled off on its left and bottom
        // and flush with the tab strip above and the scrollbar beside it (`toggle_rect`). It
        // shows the current view, `</>` for the source and an eye for the preview, and a click
        // switches to the other one.
        let toggle = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        toggle.style_context().add_class("md-toggle");
        toggle.set_halign(gtk::Align::End);
        toggle.set_valign(gtk::Align::Start);
        let button = gtk::Button::new();
        button.set_relief(gtk::ReliefStyle::None);
        button.set_focus_on_click(false);
        let weak = Rc::downgrade(self);
        button.connect_clicked(move |_| {
            if let Some(t) = weak.upgrade() {
                let next = if t.md_mode.get() == "preview" {
                    "source"
                } else {
                    "preview"
                };
                t.set_markdown_mode(next);
            }
        });
        toggle.add(&button);
        show_mode(&button, self.md_mode.get());
        self.md_button.replace(Some(button));
        self.md_toggle.replace(Some(toggle.clone()));
        self.page.add_overlay(&toggle);
        toggle.show_all();
    }
    /// Where the Markdown toggle sits on the page: in the top-right corner, against the
    /// vertical scrollbar while that is shown, else against the right edge.
    fn toggle_rect(&self, toggle: &gtk::Widget) -> gdk::Rectangle {
        let (width, height) = (toggle.preferred_width().1, toggle.preferred_height().1);
        let bar = self
            .source_scroll
            .vscrollbar()
            .filter(|bar| bar.is_visible() && bar.is_child_visible())
            .map_or(0, |bar| bar.allocated_width());
        let x = (self.page.allocated_width() - width - bar).max(0);
        gdk::Rectangle::new(x, 0, width, height)
    }
    /// The Markdown toggle's button (test seam).
    #[doc(hidden)]
    pub fn markdown_button(&self) -> Option<gtk::Button> {
        self.md_button.borrow().clone()
    }
    pub fn set_markdown_mode(self: &Rc<Self>, mode: &str) {
        let renderer = self.md_renderer.borrow().clone();
        let Some(renderer) = renderer else {
            return;
        };
        let Some(panel) = self.panel.upgrade() else {
            return;
        };
        let location = self.markdown_location();
        let mode = if location == "outside" || mode == "source" {
            "source"
        } else {
            "preview"
        };
        self.md_large
            .set(self.buffer.char_count() as usize > MAX_BYTES || self.text().len() > MAX_BYTES);
        let mode = if mode == "preview" && self.md_large.get() {
            self.md_mode.get()
        } else {
            mode
        };
        let scroll = self.source_scroll.vadjustment().value();
        // The lines get other heights: the same text stays in view, not the same distance.
        let place = (scroll > 0.0 && self.md_mode.get() != mode).then(|| self.place());
        let cursor = self.cursor();
        self.md_mode.set(mode);
        let live = mode == "preview";
        let button = self.md_button.borrow().clone();
        if let Some(button) = button {
            show_mode(&button, mode);
        }
        self.detect_language();
        self.chrome.set_line_numbers(panel.line_numbers() && !live);
        self.chrome
            .set_highlight_line(panel.highlight_line() && !live);
        renderer.set_enabled(live);
        self.make_room();
        self.sync_slash_menu();
        // The caret goes back to its place. Nobody moved it, so the view does not go there either.
        let follow = self.follow.get();
        self.buffer
            .place_cursor(&self.buffer.iter_at_offset(cursor));
        self.follow.set(follow);
        match place {
            Some((offset, below)) => self.hold(offset, below),
            None => self.restore_scroll(scroll),
        }
        self.view.grab_focus();
        panel.update_status();
    }
    /// Scroll to `value` now, and again once GTK has measured the changed lines.
    fn restore_scroll(&self, value: f64) {
        self.source_scroll.vadjustment().set_value(value);
        if let Some(id) = self.restore.take() {
            id.remove();
        }
        let view = self.view.downgrade();
        let source = self.restore.clone();
        let id = glib::idle_add_local_full(glib::Priority::LOW, move || {
            source.take();
            if let Some(v) = view.upgrade() {
                if let Some(a) = v.vadjustment() {
                    a.set_value(value);
                }
            }
            glib::ControlFlow::Break
        });
        self.restore.replace(Some(id));
    }
    pub(crate) fn sync_slash_menu(&self) {
        let enabled = self.panel.upgrade().is_some_and(|p| p.slash_commands())
            && self.md_mode.get() == "preview"
            && impro_core::notes::is_note_path(Some(&self.path()))
            && !self.closed.get();
        if enabled && self.slash_menu.borrow().is_none() {
            self.slash_menu
                .replace(Some(Rc::new(SlashMenu::new(&self.view))));
        } else if !enabled {
            if let Some(menu) = self.slash_menu.take() {
                menu.destroy();
            }
        }
        impro_markdown::seltoolbar::sync(self);
    }
    #[allow(deprecated)]
    fn flush_edit(&self) {
        if self.closed.get() || self.paint_source.borrow().is_some() || !self.view.is_mapped() {
            return;
        }
        use glib::translate::ToGlibPtr;
        let weak = self.view.downgrade();
        let source = self.paint_source.clone();
        let id = glib::idle_add_local_full(glib::Priority::from(130), move || {
            source.take();
            if let Some(view) = weak.upgrade() {
                if view.is_mapped() {
                    if let Some(window) = gtk::prelude::WidgetExt::window(&view) {
                        unsafe {
                            gdk::ffi::gdk_window_process_updates(window.to_glib_none().0, 1);
                        }
                    }
                }
            }
            glib::ControlFlow::Break
        });
        self.paint_source.replace(Some(id));
    }
    pub(crate) fn destroy(&self) {
        if self.closed.replace(true) {
            return;
        }
        self.drop_aim();
        if let Some(id) = self.restore.take() {
            id.remove();
        }
        if let Some(id) = self.paint_source.take() {
            id.remove();
        }
        if let Some(id) = self.dirty_check.take() {
            id.remove();
        }
        if let Some(r) = self.md_renderer.take() {
            r.destroy();
        }
        if let Some(m) = self.slash_menu.take() {
            m.destroy();
        }
        self.highlighter.destroy();
        self.chrome.destroy();
    }
}
/// The height of a line of source text in pixels.
fn line_height(view: &gtk::TextView) -> f64 {
    let text = gutter::layout_for(view, "0").pixel_size().1;
    f64::from(text + view.pixels_above_lines() + view.pixels_below_lines())
}
/// Show `mode` on the Markdown toggle: `</>` for the source and an eye for the preview, with
/// a tooltip naming what a click switches to.
fn show_mode(button: &gtk::Button, mode: &str) {
    let (glyph, name, tooltip) = if mode == "preview" {
        ("eye", "Preview", "Show code (Ctrl+Shift+M)")
    } else {
        ("code", "Code", "Show preview (Ctrl+Shift+M)")
    };
    match button
        .child()
        .and_then(|child| child.downcast::<gtk::DrawingArea>().ok())
    {
        Some(image) => impro_ui::glyphs::set_name(&image, glyph),
        None => {
            let image = impro_ui::glyphs::image(glyph, 16);
            image.show();
            button.add(&image);
        }
    }
    button.set_tooltip_text(Some(tooltip));
    if let Some(accessible) = button.accessible() {
        gtk::atk::prelude::AtkObjectExt::set_name(&accessible, name);
    }
}
pub(crate) fn is_markdown(path: &Path) -> bool {
    path.extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("md") || s.eq_ignore_ascii_case("markdown"))
}
/// Shared tab-strip widgets for file and arbitrary view tabs, laid out like Zed's editor tabs:
/// a 12 px slot holding a dot while the file has unsaved changes, an optional icon, the
/// title and a 14 px close button shown while the pointer is over the tab. The strip sets the
/// borders ([`TabHeader::set_strip_position`]): tabs left of the active one draw a left edge,
/// tabs right of it a right edge, and the active tab both, with no line under it.
pub struct TabHeader {
    pub widget: gtk::EventBox,
    pub inner: gtk::Box,
    /// Unsaved-changes dot (painted while the tab has the `dirty` or `conflict` class).
    pub indicator: gtk::DrawingArea,
    pub label: gtk::Label,
    pub close: gtk::Button,
}
impl TabHeader {
    pub(crate) fn new(tooltip: &str, icon: Option<&str>) -> Self {
        let label = gtk::Label::new(None);
        label.set_xalign(0.0);
        label.set_ellipsize(pango::EllipsizeMode::End);
        label.set_max_width_chars(32);
        label.style_context().add_class("impro-tab-label");
        let widget = gtk::EventBox::new();
        widget.set_visible_window(false);
        widget.add_events(gdk::EventMask::ENTER_NOTIFY_MASK | gdk::EventMask::LEAVE_NOTIFY_MASK);
        let inner = gtk::Box::new(gtk::Orientation::Horizontal, impro_ui::scale::px(4));
        inner.style_context().add_class("impro-tab-inner");
        widget.add(&inner);
        let indicator = gtk::DrawingArea::new();
        indicator.style_context().add_class("impro-tab-indicator");
        let slot = impro_ui::scale::px(12);
        indicator.set_size_request(slot, slot);
        indicator.set_valign(gtk::Align::Center);
        indicator.connect_draw(|area, cr| {
            let context = area.style_context();
            if context.has_class("dirty") || context.has_class("conflict") {
                let color = context.color(area.state_flags());
                let (w, h) = (
                    f64::from(area.allocated_width()),
                    f64::from(area.allocated_height()),
                );
                cr.set_source_rgba(color.red(), color.green(), color.blue(), color.alpha());
                cr.arc(
                    w / 2.0,
                    h / 2.0,
                    f64::from(impro_ui::scale::px(6)) / 2.0,
                    0.0,
                    std::f64::consts::TAU,
                );
                let _ = cr.fill();
            }
            glib::Propagation::Proceed
        });
        indicator.connect_style_updated(|area| area.queue_draw());
        inner.pack_start(&indicator, false, false, 0);
        if let Some(icon) = icon {
            if gtk::IconTheme::default().is_some_and(|t| t.has_icon(icon)) {
                let image = gtk::Image::from_icon_name(Some(icon), gtk::IconSize::Menu);
                image.set_pixel_size(14);
                inner.pack_start(&image, false, false, 0);
            }
        }
        inner.pack_start(&label, true, true, 0);
        let close = gtk::Button::new();
        close.add(&impro_ui::glyphs::image("close", 14));
        close.style_context().add_class("impro-tab-close");
        close.set_relief(gtk::ReliefStyle::None);
        close.set_focus_on_click(false);
        close.set_tooltip_text(Some(tooltip));
        inner.pack_start(&close, false, false, 0);
        let weak = inner.downgrade();
        widget.connect_enter_notify_event(move |_, _| {
            if let Some(w) = weak.upgrade() {
                w.style_context().add_class("hover");
            }
            glib::Propagation::Proceed
        });
        let weak = inner.downgrade();
        widget.connect_leave_notify_event(move |_, event| {
            // Moving onto the close button is still inside the tab.
            if event.detail() != gdk::NotifyType::Inferior {
                if let Some(w) = weak.upgrade() {
                    w.style_context().remove_class("hover");
                }
            }
            glib::Propagation::Proceed
        });
        widget.connect_unmap(|w| w.set_margin_start(0));
        Self {
            widget,
            inner,
            indicator,
            label,
            close,
        }
    }
    /// Show `title`. The notebook gives tabs their minimum width, which for an ellipsizing
    /// label is just "…": titles up to 32 characters are shown whole, longer ones are cut to
    /// about that width.
    pub fn set_title(&self, title: &str) {
        if self.label.text() != title {
            self.label.set_text(title);
        }
        let long = title.chars().count() > 32;
        let (ellipsize, chars) = if long {
            (pango::EllipsizeMode::End, 32)
        } else {
            (pango::EllipsizeMode::None, -1)
        };
        if self.label.ellipsize() != ellipsize {
            self.label.set_ellipsize(ellipsize);
        }
        if self.label.width_chars() != chars {
            self.label.set_width_chars(chars);
        }
    }
    fn set_class(widget: &impl IsA<gtk::Widget>, class: &str, on: bool) {
        let context = widget.style_context();
        if context.has_class(class) != on {
            if on {
                context.add_class(class);
            } else {
                context.remove_class(class);
            }
        }
    }
    /// Show the unsaved-changes dot.
    pub fn set_dirty(&self, dirty: bool) {
        Self::set_class(&self.indicator, "dirty", dirty);
        self.indicator.queue_draw();
    }
    pub fn is_dirty(&self) -> bool {
        self.indicator.style_context().has_class("dirty")
    }
    /// The file is gone from disk: the dot turns to the warning colour.
    pub fn set_conflict(&self, conflict: bool) {
        Self::set_class(&self.indicator, "conflict", conflict);
        self.indicator.queue_draw();
    }
    /// A preview tab (opened by a single click, replaced by the next one) has an italic title.
    pub fn set_preview(&self, preview: bool) {
        Self::set_class(&self.label, "preview", preview);
    }
    pub fn is_preview(&self) -> bool {
        self.label.style_context().has_class("preview")
    }
    /// Borders and state for the tab at `index` of `count`, with `current` the active page,
    /// as Zed draws them: the active tab has edges on both sides and no line under it, tabs to
    /// its left a left edge and tabs to its right a right edge. The first tab has no left
    /// edge and the last inactive one a right edge; a one-pixel padding stands in for a
    /// missing edge so titles do not shift when the active tab changes.
    pub fn set_strip_position(&self, index: u32, current: Option<u32>, count: u32) {
        use std::cmp::Ordering;
        let active = Some(index) == current;
        let (left, right) = if index == 0 {
            (false, active)
        } else if index + 1 == count {
            (active, true)
        } else {
            match current.map(|c| index.cmp(&c)) {
                Some(Ordering::Equal) => (true, true),
                Some(Ordering::Less) => (true, false),
                _ => (false, true),
            }
        };
        let inner = &self.inner;
        Self::set_class(inner, "active", active);
        Self::set_class(inner, "edge-left", left);
        Self::set_class(inner, "edge-right", right);
    }
}
