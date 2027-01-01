//! In-process performance harness for Windows and Linux. It never injects
//! OS-level input: it builds a real `MainWindow` in this process, drives it
//! with synthesised GDK events and prints one JSON line on stdout.
//!
//! ```text
//! perf_qa switch   [rounds=3]                     Ctrl+PageDown over ten open tabs
//! perf_qa typing   [lines=11000] [chars=300] [ms=6] [long=0] [graph=0]
//!                                                 type into a generated Rust file. 1 types past the
//!                                                 right edge, or with the project graph open
//! perf_qa wide     [chars=1990] [plain=0]         press keys in one long line
//! perf_qa big      [bytes=1450000]                open, highlight and edit a large file
//!                                                 (one edit, then open and close a block comment)
//! perf_qa find     [bytes=1450000]                type two words into the find bar of a large file
//! perf_qa paste    [bytes=1000000]                paste a long text
//! perf_qa focus    [lines=11000]                  the keyboard leaves a file and comes back
//! perf_qa look     [tabs=40] [visited=0]          zoom steps and other themes with many tabs
//! perf_qa terminal [chars=80] [ms=6]              type into the bottom terminal dock
//! perf_qa flood    [lines=6000] [columns=110]     print a file through the terminal
//! perf_qa idle     [seconds=10]                   CPU while the window sits idle
//! perf_qa scroll   [lines=3000] [markdown=0]      turn the wheel over a source file, slide on a
//!                                                 touchpad and hold the Down key, maximised.
//!                                                 1 takes the source of a Markdown file, 2 its preview
//! perf_qa table    [rows=200] [columns=6]         open a note with a large table in the preview,
//!                                                 then scroll as above
//! perf_qa lists    [files=1000]                   turn the wheel over the explorer (`wheel_fast`)
//!                                                 and over search results (`wheel_slow`)
//! perf_qa resize   [lines=2000] [maximised=0]     pull the edge of the window, the divider of the
//!                                                 explorer and the one above the terminal
//! perf_qa commit   [files=250] [lines=238]        open the page of a commit that adds many files
//! ```
//!
//! `IMPRO_PERF_SET=key=json,…` overrides settings. `IMPRO_PERF_ONLY=fast,held` (or `edge`, …) runs
//! only these parts of `scroll`, `table` and `resize`. `IMPRO_PERF_FRAMES` lists every picture of a
//! scroll and every change of tabs. Further down: `IMPRO_PERF_SAMPLE`, `IMPRO_PERF_WIDGETS` and
//! `IMPRO_PERF_INVALIDATE`.
//!
//! Main-loop stalls come from a probe thread that posts a default-priority idle
//! to the GTK main context, waits until it runs and records the delay. Input
//! events are dispatched at that priority, so the delay is what a keystroke
//! would wait for. (A `g_timeout` probe would mostly measure Windows' 15.6 ms
//! timer granularity.) CPU comes from `impro_core::perf`, with the probe
//! thread's own time taken out. Settings, and on Windows the shell's profile
//! data under `%APPDATA%`, live in a temporary folder.
//!
//! Limits: events enter at `gtk_main_do_event`, so the Win32 message pump and
//! the Windows text services (`win32u`, `MSCTF`) that a real keystroke passes
//! through are not part of the numbers, and on Windows text is committed by
//! GTK's simple input method instead of the IME module.
use gtk::prelude::*;
use impro::MainWindow;
use impro_core::{perf, settings};
use serde_json::{json, Value};
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc, Arc, Mutex,
    },
    time::{Duration, Instant},
};

const PROBE_GAP: Duration = Duration::from_millis(4);
const SWITCH_GAP: Duration = Duration::from_millis(25);
const SETTLE_LIMIT: Duration = Duration::from_secs(180);

thread_local! {
    /// How long `Qa::launch` waited for other threads to go quiet.
    static QUIET_MS: Cell<f64> = const { Cell::new(0.0) };
}

fn ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}
fn round(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

/// Main-loop latency probe: one default-priority idle in flight at a time.
struct Probe {
    stop: Arc<AtomicBool>,
    samples: Arc<Mutex<Vec<f64>>>,
    cpu_ns: Arc<AtomicU64>,
    thread: Option<std::thread::JoinHandle<()>>,
}
impl Probe {
    fn start() -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let samples = Arc::new(Mutex::new(Vec::new()));
        let cpu_ns = Arc::new(AtomicU64::new(0));
        let thread = {
            let (stop, samples, cpu_ns) = (stop.clone(), samples.clone(), cpu_ns.clone());
            std::thread::Builder::new()
                .name("perf-probe".into())
                .spawn(move || {
                    while !stop.load(Ordering::Relaxed) {
                        let (tx, rx) = mpsc::sync_channel(1);
                        let posted = Instant::now();
                        glib::idle_add_full(glib::Priority::DEFAULT, move || {
                            let _ = tx.send(Instant::now());
                            glib::ControlFlow::Break
                        });
                        let Ok(ran) = rx.recv() else { break };
                        samples
                            .lock()
                            .unwrap()
                            .push(ms(ran.saturating_duration_since(posted)));
                        cpu_ns.store(perf::thread_cpu().as_nanos() as u64, Ordering::Relaxed);
                        std::thread::sleep(PROBE_GAP);
                    }
                })
                .unwrap()
        };
        Self {
            stop,
            samples,
            cpu_ns,
            thread: Some(thread),
        }
    }
    /// The samples recorded since the previous call.
    fn take(&self) -> Vec<f64> {
        std::mem::take(&mut *self.samples.lock().unwrap())
    }
    fn cpu(&self) -> Duration {
        Duration::from_nanos(self.cpu_ns.load(Ordering::Relaxed))
    }
}
impl Drop for Probe {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            // The probe waits for its idle: keep the loop turning until it has gone.
            let context = glib::MainContext::default();
            while !thread.is_finished() {
                context.iteration(false);
                std::thread::sleep(Duration::from_millis(1));
            }
            let _ = thread.join();
        }
    }
}

fn stats(values: &[f64]) -> Value {
    if values.is_empty() {
        return json!({"n": 0});
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let pick = |q: f64| round(sorted[((sorted.len() - 1) as f64 * q).round() as usize]);
    json!({
        "n": sorted.len(),
        "p50": pick(0.5),
        "p95": pick(0.95),
        "p99": pick(0.99),
        "max": round(sorted[sorted.len() - 1]),
        "over_16ms": sorted.iter().filter(|v| **v > 16.0).count(),
        "over_32ms": sorted.iter().filter(|v| **v > 32.0).count(),
    })
}

/// Process CPU sampled every 100 ms on a helper thread, to find stretches
/// where Impro kept a whole core busy (for example while re-highlighting).
struct CpuTrace {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<Vec<(f64, f64)>>>,
}
impl CpuTrace {
    const PERIOD: Duration = Duration::from_millis(100);
    fn start() -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let thread = std::thread::Builder::new()
            .name("perf-cpu-trace".into())
            .spawn(move || {
                let start = Instant::now();
                let mut samples = vec![(0.0, ms(perf::process_cpu()))];
                while !flag.load(Ordering::Acquire) {
                    std::thread::sleep(Self::PERIOD);
                    samples.push((ms(start.elapsed()), ms(perf::process_cpu())));
                }
                samples
            })
            .expect("CPU trace thread");
        Self {
            stop,
            thread: Some(thread),
        }
    }
    /// The longest run of samples at or above 90 % of one core, and the busiest sample.
    fn finish(mut self) -> Value {
        self.stop.store(true, Ordering::Release);
        let samples = self.thread.take().unwrap().join().unwrap();
        let (mut streak, mut longest, mut peak) = (0.0f64, 0.0f64, 0.0f64);
        for pair in samples.windows(2) {
            let (wall, cpu) = (pair[1].0 - pair[0].0, pair[1].1 - pair[0].1);
            let share = if wall > 0.0 { cpu / wall } else { 0.0 };
            peak = peak.max(share);
            if share >= 0.9 {
                streak += wall;
                longest = longest.max(streak);
            } else {
                streak = 0.0;
            }
        }
        json!({
            "full_core_streak_ms": round(longest),
            "peak_core_share": round(peak),
        })
    }
}

#[derive(Clone, Copy)]
struct Mark {
    at: Instant,
    process: Duration,
    main: Duration,
    probe: Duration,
}
#[derive(Clone, Copy)]
struct Span {
    wall: f64,
    cpu: f64,
    main: f64,
}
impl Span {
    fn new(a: Mark, b: Mark) -> Self {
        let probe = b.probe.saturating_sub(a.probe);
        Self {
            wall: ms(b.at - a.at),
            cpu: ms((b.process.saturating_sub(a.process)).saturating_sub(probe)),
            main: ms(b.main.saturating_sub(a.main)),
        }
    }
    fn json(self) -> Value {
        json!({"wall_ms": round(self.wall), "cpu_ms": round(self.cpu), "main_cpu_ms": round(self.main)})
    }
    fn per(self, count: usize) -> Value {
        let n = count.max(1) as f64;
        json!({"cpu_ms": round(self.cpu / n), "main_cpu_ms": round(self.main / n)})
    }
}

/// Counts toplevel draws and turns queued key instants into key-to-draw times.
#[derive(Default)]
struct Draws {
    count: Cell<u64>,
    /// Pixels inside the clip of every toplevel draw, summed.
    pixels: Cell<f64>,
    waiting: RefCell<Vec<Instant>>,
    latency: RefCell<Vec<f64>>,
}
impl Draws {
    fn watch(window: &gtk::ApplicationWindow) -> Rc<Self> {
        let draws = Rc::new(Self::default());
        let log = draws.clone();
        // After the class handler: the whole tree has been drawn by then.
        window.connect_local("draw", true, move |values| {
            log.count.set(log.count.get() + 1);
            if let Ok(cr) = values[1].get::<gtk::cairo::Context>() {
                let area: f64 = match cr.copy_clip_rectangle_list() {
                    Ok(list) => list.iter().map(|r| r.width() * r.height()).sum(),
                    Err(_) => cr
                        .clip_extents()
                        .map_or(0.0, |(x1, y1, x2, y2)| (x2 - x1) * (y2 - y1)),
                };
                log.pixels.set(log.pixels.get() + area);
            }
            log.seen();
            Some(false.to_value())
        });
        draws
    }
    /// After a scroll the text may be painted without the window around it.
    fn watch_text(self: &Rc<Self>, view: &gtk::TextView) {
        let log = self.clone();
        view.connect_draw(move |_, _| {
            let log = log.clone();
            glib::idle_add_local_full(glib::Priority::HIGH, move || {
                log.seen();
                glib::ControlFlow::Break
            });
            glib::Propagation::Proceed
        });
    }
    /// All keys so far are in the picture.
    fn seen(&self) {
        let now = Instant::now();
        let mut latency = self.latency.borrow_mut();
        for sent in self.waiting.borrow_mut().drain(..) {
            latency.push(ms(now - sent));
        }
    }
    fn take(&self) -> Vec<f64> {
        self.waiting.borrow_mut().clear();
        std::mem::take(&mut *self.latency.borrow_mut())
    }
}

/// Turns the main loop until `done`, waking at least every 50 ms.
fn wait(limit: Duration, what: &str, mut done: impl FnMut() -> bool) -> Duration {
    let started = Instant::now();
    let context = glib::MainContext::default();
    let tick = glib::timeout_add_local(Duration::from_millis(50), || glib::ControlFlow::Continue);
    while !done() {
        assert!(
            started.elapsed() < limit,
            "timed out after {limit:?} waiting for {what}"
        );
        context.iteration(true);
    }
    tick.remove();
    started.elapsed()
}
fn pause(duration: Duration) {
    let end = Instant::now() + duration;
    let woken = Rc::new(Cell::new(false));
    let flag = woken.clone();
    glib::timeout_add_local_once(duration, move || flag.set(true));
    wait(duration + Duration::from_secs(5), "pause", || {
        woken.get() || Instant::now() >= end
    });
}
fn painted(window: &gtk::ApplicationWindow, draws: &Draws) {
    let before = draws.count.get();
    window.queue_draw();
    wait(Duration::from_secs(20), "a frame", || {
        draws.count.get() > before
    });
}

fn key_event(
    window: &gtk::ApplicationWindow,
    kind: gdk::EventType,
    keyval: u32,
    state: gdk::ModifierType,
) -> gdk::Event {
    use glib::translate::*;
    let mapping = gdk::Keymap::for_display(&window.display())
        .and_then(|map| map.entries_for_keyval(keyval).into_iter().next());
    let mut event = gdk::Event::new(kind);
    unsafe {
        let raw: *mut gdk::ffi::GdkEvent = event.to_glib_none_mut().0;
        (*raw).key.keyval = keyval;
        (*raw).key.state = state.into_glib();
        (*raw).key.window = window.window().unwrap().to_glib_full();
        (*raw).key.send_event = 1;
        if let Some(mapping) = mapping {
            (*raw).key.hardware_keycode = mapping.keycode() as u16;
            (*raw).key.group = mapping.group() as u8;
        }
    }
    let keyboard = window.display().default_seat().and_then(|s| s.keyboard());
    event.set_device(keyboard.as_ref());
    event
}
/// Press and release through `gtk_main_do_event`, as GDK would deliver them.
fn send_key(window: &gtk::ApplicationWindow, keyval: u32, state: gdk::ModifierType) {
    let cpu = perf::thread_cpu();
    for kind in [gdk::EventType::KeyPress, gdk::EventType::KeyRelease] {
        let mut event = key_event(window, kind, keyval, state);
        gtk::main_do_event(&mut event);
    }
    KEY_CPU.with(|k| k.set(k.get() + (perf::thread_cpu() - cpu)));
}
thread_local! {
    /// Main-thread CPU spent inside synthesised key events (GTK dispatch and every handler).
    static KEY_CPU: Cell<Duration> = const { Cell::new(Duration::ZERO) };
}
/// The window may not be the foreground window (nothing here may make it so):
/// tell GTK it has focus so the input method commits typed text.
fn focus_in(window: &gtk::ApplicationWindow) {
    use glib::translate::*;
    let mut event = gdk::Event::new(gdk::EventType::FocusChange);
    unsafe {
        let raw: *mut gdk::ffi::GdkEvent = event.to_glib_none_mut().0;
        (*raw).focus_change.window = window.window().unwrap().to_glib_full();
        (*raw).focus_change.send_event = 1;
        (*raw).focus_change.in_ = 1;
    }
    let keyboard = window.display().default_seat().and_then(|s| s.keyboard());
    event.set_device(keyboard.as_ref());
    gtk::main_do_event(&mut event);
}

/// Sends one key per `interval` from a main-loop timer.
fn type_keys(qa: &Qa, keys: Vec<(u32, gdk::ModifierType)>, interval: Duration) -> usize {
    let count = keys.len();
    let queue = Rc::new(RefCell::new(VecDeque::from(keys)));
    let finished = Rc::new(Cell::new(false));
    let (window, draws, done) = (qa.w.window.clone(), qa.draws.clone(), finished.clone());
    glib::timeout_add_local(interval, move || {
        let Some((keyval, state)) = queue.borrow_mut().pop_front() else {
            done.set(true);
            return glib::ControlFlow::Break;
        };
        draws.waiting.borrow_mut().push(Instant::now());
        send_key(&window, keyval, state);
        glib::ControlFlow::Continue
    });
    let limit = interval * count as u32 + Duration::from_secs(120);
    wait(limit, "typing", || finished.get());
    count
}
fn text_keys(text: &str) -> Vec<(u32, gdk::ModifierType)> {
    text.chars()
        .map(|c| (*gdk::keys::Key::from_unicode(c), gdk::ModifierType::empty()))
        .collect()
}
/// Typing text without brackets or quotes, so auto-pairing cannot change it.
fn typing_text(count: usize) -> String {
    "let total = alpha + beta * 2; value.update; "
        .chars()
        .cycle()
        .take(count)
        .collect()
}
/// Editor typing: the same text broken into lines of 60 characters, as code is typed. One long
/// line would make the view scroll sideways after every key, and GTK animates each such
/// scroll with several full repaints of the view, which is not what typing code costs.
fn typing_keys(count: usize) -> Vec<(u32, gdk::ModifierType)> {
    typing_text(count)
        .chars()
        .enumerate()
        .map(|(i, c)| {
            let key = if i % 60 == 59 {
                gdk::keys::constants::Return
            } else {
                gdk::keys::Key::from_unicode(c)
            };
            (*key, gdk::ModifierType::empty())
        })
        .collect()
}

// ------------------------------------------------------------------ fixtures
const RUST: &str = r##"/// Configuration for worker {n} in the pool.
#[derive(Debug, Clone, PartialEq)]
pub struct Worker{n} {
    pub name: String,
    pub retries: u32,
    pub ratio: f64,
    tags: Vec<&'static str>,
}

impl Worker{n} {
    /// Builds a worker with sensible defaults.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            retries: {n} % 7 + 1,
            ratio: 0.5 * {n} as f64,
            tags: vec!["alpha", "beta", "gamma"],
        }
    }

    pub fn label(&self) -> String {
        // Keep the label short; it ends up in a status bar.
        format!("worker-{}: {} ({:.2})", {n}, self.name, self.ratio)
    }

    fn score<'a>(&'a self, items: &'a [u64]) -> impl Iterator<Item = u64> + 'a {
        items
            .iter()
            .filter(|value| **value % 2 == 0)
            .map(move |value| value * self.retries as u64 + 0x1f)
    }

    pub fn run(&mut self, input: &str) -> Result<usize, std::io::Error> {
        let mut count = 0usize;
        for (index, line) in input.lines().enumerate() {
            match line.trim() {
                "" => continue,
                text if text.starts_with('#') => count += index,
                text => {
                    let parts: Vec<&str> = text.split(',').collect();
                    if parts.len() > 3 && parts[0] != "skip" {
                        count += parts.len();
                    } else {
                        self.tags.push("odd");
                    }
                }
            }
        }
        /* Block comments still show up in real code. */
        let path = r"C:\data\worker{n}.txt";
        if count > 1_000 || path.is_empty() {
            return Err(std::io::Error::new(std::io::ErrorKind::Other, "too many"));
        }
        Ok(count)
    }
}

#[cfg(test)]
mod tests{n} {
    use super::*;

    #[test]
    fn label_mentions_the_name() {
        let worker = Worker{n}::new("demo");
        assert!(worker.label().contains("demo"), "label: {}", worker.label());
    }
}

"##;
const PYTHON: &str = r#"class Job{n}:
    """A queued job with retry bookkeeping."""

    limit = {n} % 5 + 1

    def __init__(self, name, *, retries=3):
        self.name = name
        self.retries = retries
        self.seen = {"alpha": 1, "beta": 2}

    def run(self, items):
        total = 0
        for index, item in enumerate(items):
            if item is None or index > self.limit:
                continue  # skip holes
            total += len(str(item)) * 0x10
        return f"{self.name}: {total}"


"#;
const MARKDOWN: &str = r#"## Section {n}

Some *emphasis*, some **strong text** and a [link](https://example.com/{n}).
A list of things to check:

- first item with `inline code`
- second item
  - nested item {n}

```rust
fn section_{n}() -> u32 {
    {n} * 2
}
```

| key | value |
| --- | ----- |
| a   | {n}   |

"#;
const TOML: &str = r#"[package{n}]
name = "crate-{n}"
version = "0.{n}.0"
edition = "2021"
features = ["alpha", "beta"]
enabled = true

"#;

fn repeat_lines(template: &str, lines: usize) -> String {
    let per = template.lines().count().max(1);
    (0..lines.div_ceil(per))
        .map(|n| template.replace("{n}", &n.to_string()))
        .collect()
}
fn repeat_bytes(template: &str, bytes: usize) -> String {
    let mut text = String::new();
    let mut n = 0;
    while text.len() < bytes {
        text.push_str(&template.replace("{n}", &n.to_string()));
        n += 1;
    }
    text
}

// --------------------------------------------------------------------- setup
struct Qa {
    _scratch: tempfile::TempDir,
    root: PathBuf,
    _app: gtk::Application,
    w: MainWindow,
    draws: Rc<Draws>,
    probe: Probe,
}
impl Qa {
    fn launch(terminal: bool) -> Self {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path().join("project");
        std::fs::create_dir_all(&root).unwrap();
        let mut values = settings::defaults().clone();
        values.insert("terminal_autostart".into(), terminal.into());
        // IMPRO_PERF_SET=key=json,key=json overrides settings, to compare configurations.
        if let Ok(overrides) = std::env::var("IMPRO_PERF_SET") {
            for pair in overrides.split(',').filter(|p| !p.is_empty()) {
                let (key, value) = pair.split_once('=').expect("IMPRO_PERF_SET entry key=json");
                let value = serde_json::from_str(value).expect("IMPRO_PERF_SET JSON value");
                values.insert(key.trim().into(), value);
            }
        }
        let app =
            gtk::Application::new(Some("dev.impro.PerfQa"), gio::ApplicationFlags::NON_UNIQUE);
        app.register(None::<&gio::Cancellable>).unwrap();
        let w = MainWindow::with_values(&app, &root, values);
        w.editor
            .set_dialog_hook(Some(Rc::new(|_, _| impro_editor::Response::Cancel)));
        let draws = Draws::watch(&w.window);
        w.show();
        wait(Duration::from_secs(60), "the window layout", || {
            w.layout_ready()
        });
        painted(&w.window, &draws);
        let qa = Self {
            _scratch: scratch,
            root,
            _app: app,
            w,
            draws,
            probe: Probe::start(),
        };
        pause(Duration::from_millis(500));
        qa.quiet();
        qa
    }
    /// Waits until the process uses under 15 % of one core over 400 ms, so start-up
    /// work on other threads (such as GIO's registry scan on Windows) is not counted.
    fn quiet(&self) {
        let window = Duration::from_millis(400);
        let mut last = self.mark();
        let started = Instant::now();
        wait(Duration::from_secs(60), "a quiet process", || {
            if last.at.elapsed() < window {
                return false;
            }
            let now = self.mark();
            let span = Span::new(last, now);
            last = now;
            span.cpu < 0.15 * span.wall
        });
        QUIET_MS.with(|q| q.set(ms(started.elapsed())));
    }
    fn mark(&self) -> Mark {
        Mark {
            at: Instant::now(),
            process: perf::process_cpu(),
            main: perf::thread_cpu(),
            probe: self.probe.cpu(),
        }
    }
    /// Discards probe samples and key timings gathered so far. With IMPRO_PERF_SAMPLE set, it
    /// also starts sampling the GTK thread (Windows), reported when the mode ends.
    fn reset(&self) {
        self.probe.take();
        self.draws.take();
        #[cfg(windows)]
        if std::env::var_os("IMPRO_PERF_SAMPLE").is_some() {
            sampler::start();
        }
        if std::env::var_os("IMPRO_PERF_WIDGETS").is_some() {
            widget_draws::watch(self.w.window.upcast_ref());
        }
        #[cfg(windows)]
        if let Some(what) = std::env::var_os("IMPRO_PERF_INVALIDATE") {
            // The window that the text lies in is inside that of its part of the view.
            let text = || {
                let view = self.w.editor.current_tab()?.view.clone();
                TextViewExt::window(&view, gtk::TextWindowType::Text)?.parent()
            };
            let window = if what == "text" {
                text()
            } else {
                self.w.window.window()
            };
            if let Some(window) = window {
                invalidations::watch(&window);
            }
        }
    }
    fn write(&self, name: &str, text: &str) -> PathBuf {
        let path = self.root.join(name);
        std::fs::write(&path, text).unwrap();
        path
    }
    fn open(&self, path: &Path) -> Rc<impro_editor::EditorTab> {
        self.w.editor.open_file(path);
        wait(Duration::from_secs(120), "the file load", || {
            !self.w.editor.is_busy() && self.w.editor.tab_for_path(path).is_some()
        });
        self.w.editor.tab_for_path(path).unwrap()
    }
    fn settle(&self) -> Duration {
        wait(SETTLE_LIMIT, "highlighting", || {
            self.w
                .editor
                .tabs()
                .iter()
                .all(|t| !t.highlighter.pending())
        })
    }
    fn terminal(&self) -> Rc<impro_terminal::Pane> {
        let panel = &self.w.terminal_bottom;
        if !panel.is_visible() {
            self.w.show_dock(panel);
        }
        wait(Duration::from_secs(60), "the shell", || {
            panel.panes().first().is_some_and(|p| p.pid().is_some())
        });
        panel.panes()[0].clone()
    }
}

/// Whether line `line` carries any syntax tag in its first 120 characters.
fn line_highlighted(buffer: &gtk::TextBuffer, line: i32) -> bool {
    let mut iter = buffer.iter_at_line(line);
    for _ in 0..120 {
        if iter
            .tags()
            .iter()
            .any(|t| t.name().is_some_and(|n| n.starts_with("hl-")))
        {
            return true;
        }
        if iter.ends_line() || !iter.forward_char() {
            break;
        }
    }
    false
}

// ----------------------------------------------------------------- scrolling
/// One picture of the window.
#[derive(Clone, Copy)]
struct Picture {
    /// When it was in the window.
    at: Instant,
    /// Its scroll position.
    value: f64,
    /// How long drawing it and copying it to the window took, and the GTK thread's own work in that.
    wall: f64,
    cpu: f64,
}
/// Writes down every picture of the window together with the scroll position it shows.
struct Film {
    pictures: Rc<RefCell<Vec<Picture>>>,
}
impl Film {
    fn watch(qa: &Qa, view: &impl IsA<gtk::Widget>, scrolled: &gtk::Adjustment) -> Self {
        let pictures = Rc::new(RefCell::new(Vec::new()));
        let started = Rc::new(Cell::new(None));
        let (log, scrolled) = (pictures.clone(), scrolled.clone());
        let begin = Rc::new(move || {
            if started.get().is_some() {
                return glib::Propagation::Proceed;
            }
            started.set(Some((Instant::now(), perf::thread_cpu())));
            let (log, scrolled, started) = (log.clone(), scrolled.clone(), started.clone());
            // Whoever paints, GTK's frame clock or Impro: this is the next thing after it.
            glib::idle_add_local_full(glib::Priority::HIGH, move || {
                if let Some((from, cpu)) = started.take() {
                    log.borrow_mut().push(Picture {
                        at: Instant::now(),
                        value: scrolled.value().trunc(),
                        wall: ms(from.elapsed()),
                        cpu: ms(perf::thread_cpu().saturating_sub(cpu)),
                    });
                }
                glib::ControlFlow::Break
            });
            glib::Propagation::Proceed
        });
        // While it scrolls, the text may be painted without the window around it.
        let text = begin.clone();
        view.connect_draw(move |_, _| text());
        qa.w.window.connect_draw(move |_, _| begin());
        Self { pictures }
    }
    fn take(&self) -> Vec<Picture> {
        std::mem::take(&mut *self.pictures.borrow_mut())
    }
}
/// Writes down when the compositor made its pictures, as long as it exists.
struct Compositions {
    stop: Arc<AtomicBool>,
    thread: std::thread::JoinHandle<Vec<Instant>>,
}
impl Compositions {
    fn watch() -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let thread = std::thread::Builder::new()
            .name("perf-screen".into())
            .spawn(move || Self::record(&flag))
            .unwrap();
        Self { stop, thread }
    }
    fn finish(self) -> Vec<Instant> {
        self.stop.store(true, Ordering::Relaxed);
        self.thread.join().unwrap()
    }
    /// This thread hears of a composition late, and by a varying time. The compositor's own times
    /// are regular, but are those of the refresh that shows the picture. The two are as far apart
    /// as when this thread hears of it soonest.
    #[cfg(windows)]
    fn record(stop: &AtomicBool) -> Vec<Instant> {
        use windows_sys::Win32::{
            Graphics::Dwm::{DwmFlush, DwmGetCompositionTimingInfo, DWM_TIMING_INFO},
            System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency},
        };
        let (mut ticks, mut from) = (0, 0);
        unsafe {
            QueryPerformanceFrequency(&mut ticks);
            QueryPerformanceCounter(&mut from);
        }
        let start = Instant::now();
        let (mut shown, mut ahead) = (Vec::new(), Vec::new());
        while !stop.load(Ordering::Relaxed) {
            let mut info = DWM_TIMING_INFO {
                cbSize: std::mem::size_of::<DWM_TIMING_INFO>() as u32,
                ..Default::default()
            };
            unsafe {
                DwmFlush();
                let known = DwmGetCompositionTimingInfo(std::ptr::null_mut(), &mut info);
                assert!(known >= 0, "no times from the compositor");
            }
            let refresh = (info.qpcVBlank as i64 - from) as f64 / ticks as f64;
            shown.push(refresh);
            ahead.push(refresh - start.elapsed().as_secs_f64());
        }
        ahead.sort_by(f64::total_cmp);
        let ahead = ahead[(ahead.len() - 1) * 9 / 10];
        let mut times: Vec<f64> = shown.iter().map(|t| (t - ahead).max(0.0)).collect();
        times.sort_by(f64::total_cmp);
        times.dedup_by(|b, a| *b - *a < 0.002);
        times
            .iter()
            .map(|t| start + Duration::from_secs_f64(*t))
            .collect()
    }
    #[cfg(not(windows))]
    fn record(stop: &AtomicBool) -> Vec<Instant> {
        let mut times = vec![Instant::now()];
        while !stop.load(Ordering::Relaxed) {
            times.push(times[times.len() - 1] + Duration::from_micros(16_667));
            std::thread::sleep(times[times.len() - 1].saturating_duration_since(Instant::now()));
        }
        times
    }
}
/// What the eye gets from `pictures`: how far the text moves from one refresh of the screen to the
/// next. `uneven` is the mean change of that distance, as a share of the mean distance: 0 is steady
/// motion, 1 and more are jumps and pauses. `uneven_anyhow` is the mean for eight moments spread
/// over the refresh, in case the compositor takes the pictures at another one than it seems.
fn motion(pictures: &[Picture], first: f64, refreshes: &[Instant]) -> Value {
    let moved: Vec<&Picture> = pictures
        .iter()
        .scan(first, |last, p| {
            Some((std::mem::replace(last, p.value) != p.value, p))
        })
        .filter_map(|(moved, p)| moved.then_some(p))
        .collect();
    let (Some(start), Some(end)) = (moved.first(), moved.last()) else {
        return json!({"moved": 0});
    };
    let period = (refreshes[refreshes.len() - 1] - refreshes[0]) / (refreshes.len() - 1) as u32;
    let seen = |delay: Duration| {
        let (mut steps, mut last, mut next) = (Vec::new(), first, 0);
        for refresh in refreshes {
            let now = *refresh + delay;
            while next < pictures.len() && pictures[next].at <= now {
                next += 1;
            }
            let value = next.checked_sub(1).map_or(first, |i| pictures[i].value);
            if now >= start.at && now < end.at + 2 * period {
                steps.push((value - last).abs());
            }
            last = value;
        }
        let mean = steps.iter().sum::<f64>() / steps.len().max(1) as f64;
        let change = steps.windows(2).map(|s| (s[1] - s[0]).abs()).sum::<f64>()
            / steps.len().saturating_sub(1).max(1) as f64;
        (change / mean.max(1e-9), steps)
    };
    let (uneven, steps) = seen(Duration::ZERO);
    let anyhow = (0..8).map(|i| seen(period * i / 8).0).sum::<f64>() / 8.0;
    if std::env::var_os("IMPRO_PERF_FRAMES").is_some() {
        eprintln!("steps from refresh to refresh: {steps:?}");
    }
    let gaps: Vec<f64> = moved.windows(2).map(|p| ms(p[1].at - p[0].at)).collect();
    let seconds = (end.at - start.at).as_secs_f64();
    let still = steps.iter().filter(|s| **s == 0.0).count() as f64 / steps.len().max(1) as f64;
    json!({
        "refresh_ms": round(ms(period)),
        "moved": moved.len(),
        "per_s": round((moved.len() - 1) as f64 / seconds.max(1e-9)),
        "gap_ms": stats(&gaps),
        "travel_px": round(end.value - first),
        "largest_step_px": round(steps.iter().fold(0.0, |a: f64, b| a.max(*b))),
        "still_refreshes": round(still),
        "uneven": round(uneven),
        "uneven_anyhow": round(anyhow),
    })
}
/// A wheel step over the text, as GDK delivers it there: the view asks for smooth events, so it
/// gets the distance (1 is one notch) and not the emulated step up or down.
fn wheel(view: &impl IsA<gtk::Widget>, notches: f64) {
    use glib::translate::*;
    let view = view.upcast_ref::<gtk::Widget>();
    let window = match view.downcast_ref::<gtk::TextView>() {
        Some(text) => gtk::prelude::TextViewExt::window(text, gtk::TextWindowType::Text),
        None => view
            .downcast_ref::<gtk::TreeView>()
            .and_then(|list| list.bin_window()),
    };
    let window = window.expect("a list or a text");
    let smooth = window.events().contains(gdk::EventMask::SMOOTH_SCROLL_MASK);
    assert!(smooth, "no smooth scroll events there");
    let mut event = gdk::Event::new(gdk::EventType::Scroll);
    unsafe {
        let raw: *mut gdk::ffi::GdkEvent = event.to_glib_none_mut().0;
        (*raw).scroll.window = window.to_glib_full();
        (*raw).scroll.time = (glib::monotonic_time() / 1000) as u32;
        (*raw).scroll.x = 200.0;
        (*raw).scroll.y = 200.0;
        (*raw).scroll.direction = gdk::ffi::GDK_SCROLL_SMOOTH;
        (*raw).scroll.delta_y = notches;
    }
    let pointer = view.display().default_seat().and_then(|s| s.pointer());
    event.set_device(pointer.as_ref());
    gtk::main_do_event(&mut event);
}
/// The pointer moves over the text.
fn point(view: &gtk::TextView) {
    use glib::translate::*;
    let window = gtk::prelude::TextViewExt::window(view, gtk::TextWindowType::Text).unwrap();
    let mut event = gdk::Event::new(gdk::EventType::MotionNotify);
    unsafe {
        let raw: *mut gdk::ffi::GdkEvent = event.to_glib_none_mut().0;
        (*raw).motion.window = window.to_glib_full();
        (*raw).motion.time = (glib::monotonic_time() / 1000) as u32;
        (*raw).motion.x = 200.0;
        (*raw).motion.y = 200.0;
    }
    let pointer = view.display().default_seat().and_then(|s| s.pointer());
    event.set_device(pointer.as_ref());
    gtk::main_do_event(&mut event);
}
thread_local! {
    static HAND: RefCell<Option<Box<dyn Fn()>>> = const { RefCell::new(None) };
}
/// Calls `step` `count` times, one every `gap`. A thread keeps the time: GLib's timers are only as
/// good as the timer of Windows, 15.6 ms.
fn steadily(count: usize, gap: Duration, step: impl Fn() + 'static) {
    HAND.with(|h| h.replace(Some(Box::new(step))));
    let thread = std::thread::spawn(move || {
        let start = Instant::now();
        for i in 0..count {
            let due = start + gap * i as u32;
            std::thread::sleep(due.saturating_duration_since(Instant::now()));
            glib::idle_add_full(glib::Priority::DEFAULT, || {
                HAND.with(|h| {
                    if let Some(step) = &*h.borrow() {
                        step();
                    }
                });
                glib::ControlFlow::Break
            });
        }
    });
    let limit = gap * count as u32 + Duration::from_secs(60);
    wait(limit, "the scrolling hand", || thread.is_finished());
    thread.join().unwrap();
}
fn scroll(lines: usize, markdown: usize) -> Value {
    let qa = Qa::launch(false);
    let path = match markdown {
        0 => qa.write("scroll.rs", &repeat_lines(RUST, lines)),
        _ => qa.write("scroll.md", &repeat_lines(MARKDOWN, lines)),
    };
    let tab = qa.open(&path);
    if markdown > 0 {
        tab.set_markdown_mode(if markdown == 1 { "source" } else { "preview" });
    }
    qa.w.window.maximize();
    qa.settle();
    let mut result = glide(&qa, &tab);
    result["mode"] = "scroll".into();
    result["lines"] = tab.buffer.line_count().into();
    result
}
/// The wheel, a touchpad and the Down key over the text of a tab.
fn glide(qa: &Qa, tab: &Rc<impro_editor::EditorTab>) -> Value {
    tab.view.grab_focus();
    focus_in(&qa.w.window);
    pause(Duration::from_millis(500));
    qa.quiet();
    // The pointer comes over the text first.
    for _ in 0..3 {
        point(&tab.view);
        pause(Duration::from_millis(300));
    }
    let bar = tab.source_scroll.vadjustment();
    let film = Film::watch(qa, &tab.view, &bar);
    // IMPRO_PERF_ONLY=fast,held leaves out the other parts.
    let only = std::env::var("IMPRO_PERF_ONLY").unwrap_or_default();
    let run = |name: &str, count: usize, gap: Duration, step: Box<dyn Fn()>| -> Value {
        if !only.is_empty() && !only.split(',').any(|part| part == name) {
            return Value::Null;
        }
        let first = bar.value().trunc();
        qa.reset();
        film.take();
        let screen = Compositions::watch();
        let start = qa.mark();
        steadily(count, gap, step);
        // Until the last movement has come to rest.
        pause(Duration::from_millis(500));
        let end = qa.mark();
        #[cfg(windows)]
        sampler::report();
        let refreshes = screen.finish();
        let pictures = film.take();
        if std::env::var_os("IMPRO_PERF_FRAMES").is_some() {
            let mut last = start.at;
            for p in &pictures {
                eprintln!(
                    "{name}: +{:6.1} ms at {:8.1}, {:5.1} ms, {:5.1} ms of work",
                    ms(p.at - last),
                    p.value,
                    p.wall,
                    p.cpu
                );
                last = p.at;
            }
        }
        json!({
            "steps": count,
            "interval_ms": ms(gap),
            "motion": motion(&pictures, first, &refreshes),
            "pictures": pictures.len(),
            "picture_ms": stats(&pictures.iter().map(|p| p.wall).collect::<Vec<_>>()),
            "picture_cpu_ms": stats(&pictures.iter().map(|p| p.cpu).collect::<Vec<_>>()),
            "per_step": Span::new(start, end).per(count),
            "stall_ms": stats(&qa.probe.take()),
        })
    };
    let turn = |notches: f64| -> Box<dyn Fn()> {
        let view = tab.view.clone();
        Box::new(move || wheel(&view, notches))
    };
    let fast = run("fast", 50, Duration::from_millis(40), turn(1.0));
    let slow = run("slow", 10, Duration::from_millis(200), turn(1.0));
    let touchpad = run("touchpad", 180, Duration::from_millis(8), turn(-0.12));
    let window = qa.w.window.clone();
    let down = *gdk::keys::constants::Down;
    // The caret starts at the bottom of the view, so that each step scrolls.
    let seen = tab.view.visible_rect();
    let (last, _) = tab
        .view
        .line_at_y(seen.y() + seen.height() - 2 * seen.height() / 40);
    tab.buffer.place_cursor(&last);
    pause(Duration::from_millis(400));
    let key = Box::new(move || send_key(&window, down, gdk::ModifierType::empty()));
    let held = run("held", 60, Duration::from_millis(33), key);
    let (width, height) = qa.w.window.size();
    json!({
        "window": [width, height],
        "text": [seen.width(), seen.height()],
        "wheel_fast": fast,
        "wheel_slow": slow,
        "touchpad": touchpad,
        "down_held": held,
    })
}

/// A note with one large table, in the preview: how long until all is there, and scrolling it.
fn table(rows: usize, columns: usize) -> Value {
    let qa = Qa::launch(false);
    qa.w.window.maximize();
    pause(Duration::from_millis(500));
    let line = |cells: Vec<String>| format!("| {} |\n", cells.join(" | "));
    let mut text = String::from("# A table\n\n");
    text += &line((0..columns).map(|c| format!("Column {c}")).collect());
    text += &line(vec!["---".into(); columns]);
    for row in 0..rows {
        let cell = |column: usize| match (row + 3 * column) % 11 {
            0 => format!("**bold** {row}"),
            4 => format!("`code_{row}` and more words, so that this cell needs a second line"),
            _ => format!("cell {row} {column}"),
        };
        text += &line((0..columns).map(cell).collect());
    }
    text += "\nThe end.\n";
    let path = qa.write("table.md", &text);
    qa.quiet();
    qa.reset();
    let start = qa.mark();
    let tab = qa.open(&path);
    tab.set_markdown_mode("preview");
    let live = impro_markdown::livemd::for_view(&tab.view).expect("a live view");
    let built = || -> usize {
        let views = live.tables().map(|t| t.views()).unwrap_or_default();
        views.iter().map(|view| view.built_rows()).sum()
    };
    // Ready since then, if nothing comes any more.
    let ready = Cell::new(None);
    let limit = Instant::now() + Duration::from_secs(40);
    wait(Duration::from_secs(60), "the table", || {
        if live.pending() || built() == 0 {
            ready.set(None);
        } else if ready.get().is_none() {
            ready.set(Some(Instant::now()));
        }
        let quiet = |since: Instant| since.elapsed() > Duration::from_millis(400);
        ready.get().is_some_and(quiet) || Instant::now() > limit
    });
    let end = qa.mark();
    let opening = json!({
        "ready_ms": ready.get().map(|at| round(ms(at - start.at))),
        "span": Span::new(start, end).json(),
        "stall_ms": stats(&qa.probe.take()),
        "built_rows": built(),
    });
    if ready.get().is_none() {
        return json!({"mode": "table", "rows": rows, "columns": columns, "opening": opening});
    }
    let mut result = glide(&qa, &tab);
    result["mode"] = "table".into();
    result["rows"] = rows.into();
    result["columns"] = columns.into();
    result["opening"] = opening;
    result
}

// --------------------------------------------------------------------- modes
fn switch(rounds: usize) -> Value {
    let qa = Qa::launch(false);
    let mut paths = Vec::new();
    for name in ["a.rs", "b.rs", "c.rs", "d.rs", "e.rs"] {
        paths.push(qa.write(name, &repeat_lines(RUST, 2_000)));
    }
    paths.push(qa.write("large.rs", &repeat_lines(RUST, 11_000)));
    paths.push(qa.write("huge.rs", &repeat_lines(RUST, 38_000)));
    paths.push(qa.write("notes.md", &repeat_lines(MARKDOWN, 600)));
    paths.push(qa.write("Cargo.toml", &repeat_lines(TOML, 300)));
    paths.push(qa.write("tool.py", &repeat_lines(PYTHON, 1_000)));
    for path in &paths {
        qa.open(path);
    }
    let initial_settle = ms(qa.settle());
    painted(&qa.w.window, &qa.draws);
    let (key, state) = gtk::accelerator_parse("<Control>Page_Down");
    let notebook = qa.w.editor.notebook();
    let run = |count: usize| -> Value {
        qa.reset();
        let start = qa.mark();
        for _ in 0..count {
            let before = notebook.current_page();
            let draws = qa.draws.count.get();
            let sent = Instant::now();
            qa.draws.waiting.borrow_mut().push(sent);
            send_key(&qa.w.window, key, state);
            wait(Duration::from_secs(30), "the switched tab", || {
                notebook.current_page() != before && qa.draws.count.get() > draws
            });
            if std::env::var_os("IMPRO_PERF_FRAMES").is_some() {
                let shown = qa.w.editor.current_path().unwrap_or_default();
                eprintln!("{} after {:.1} ms", shown.display(), ms(sent.elapsed()));
            }
            let rest = SWITCH_GAP.saturating_sub(sent.elapsed());
            if !rest.is_zero() {
                pause(rest);
            }
        }
        let switched = qa.mark();
        let stalls = qa.probe.take();
        let settle = ms(qa.settle());
        let settled = qa.mark();
        let burst = Span::new(start, switched);
        json!({
            "switches": count,
            "per_switch": burst.per(count),
            "burst": burst.json(),
            "settle_ms": round(settle),
            "settle": Span::new(switched, settled).json(),
            "total_per_switch": Span::new(start, settled).per(count),
            "stall_ms": stats(&stalls),
            "settle_stall_ms": stats(&qa.probe.take()),
            "key_to_draw_ms": stats(&qa.draws.take()),
        })
    };
    let rapid = run(rounds * paths.len());
    // Visit every tab until its highlighting is complete, then switch again.
    for _ in 0..paths.len() {
        send_key(&qa.w.window, key, state);
        qa.settle();
    }
    pause(Duration::from_millis(300));
    let warm = run(2 * paths.len());
    json!({
        "mode": "switch",
        "tabs": paths.len(),
        "initial_settle_ms": round(initial_settle),
        "rapid": rapid,
        "warm": warm,
        "max_highlight_batch_ms": qa.w.editor.tabs().iter().map(|t| ms(t.highlighter.max_batch())).fold(0.0, f64::max),
    })
}

/// Turns the main loop until the GTK thread has had next to nothing to do for a while. The answer is
/// how much it did before.
fn calm(limit: Duration) -> Duration {
    let (begin, started) = (perf::thread_cpu(), Instant::now());
    let mut last = begin;
    loop {
        pause(Duration::from_millis(250));
        let now = perf::thread_cpu();
        if now - last < Duration::from_millis(8) || started.elapsed() > limit {
            return last - begin;
        }
        last = now;
    }
}
/// The keyboard focus leaves the text of a file and comes back.
fn focus(lines: usize) -> Value {
    let qa = Qa::launch(false);
    let tab = qa.open(&qa.write("large.rs", &repeat_lines(RUST, lines)));
    qa.settle();
    tab.view.grab_focus();
    focus_in(&qa.w.window);
    let opening = calm(Duration::from_secs(60));
    let (mut away, mut back) = (Vec::new(), Vec::new());
    for _ in 0..2 {
        qa.w.window.set_focus(None::<&gtk::Widget>);
        away.push(ms(calm(Duration::from_secs(30))));
        tab.view.grab_focus();
        back.push(ms(calm(Duration::from_secs(30))));
    }
    json!({
        "mode": "focus",
        "lines": tab.buffer.line_count(),
        "opening_work_ms": round(ms(opening)),
        "work_away_ms": stats(&away),
        "work_back_ms": stats(&back),
    })
}

/// Zoom steps and other themes with many open tabs: how long until they are seen, and the work after
/// that. With `visited`, all the tabs were shown before.
fn look(tabs: usize, visited: bool) -> Value {
    let qa = Qa::launch(false);
    for i in 0..tabs {
        qa.open(&qa.write(&format!("file{i}.rs"), &repeat_lines(RUST, 2_000)));
    }
    qa.settle();
    let notebook = qa.w.editor.notebook();
    for page in (0..tabs as u32).filter(|_| visited) {
        notebook.set_current_page(Some(page));
        painted(&qa.w.window, &qa.draws);
    }
    calm(Duration::from_secs(60));
    let change = |change: &dyn Fn(usize), count: usize| -> Value {
        let (mut seen, mut work) = (Vec::new(), Vec::new());
        for i in 0..count {
            let (draws, start) = (qa.draws.count.get(), Instant::now());
            let begin = perf::thread_cpu();
            change(i);
            wait(Duration::from_secs(60), "a frame", || {
                qa.draws.count.get() > draws
            });
            seen.push(ms(start.elapsed()));
            calm(Duration::from_secs(60));
            work.push(ms(perf::thread_cpu() - begin));
        }
        json!({"seen_ms": stats(&seen), "work_ms": stats(&work)})
    };
    let zoom = change(&|i| qa.w.editor.zoom(if i % 2 == 0 { 1 } else { -1 }), 4);
    let theme = change(&|_| qa.w.next_theme(), 4);
    // The next tab has to catch up.
    let next = change(
        &|i| notebook.set_current_page(Some(i as u32 % tabs as u32)),
        if tabs > 1 { 4.min(tabs) } else { 0 },
    );
    json!({"mode": "look", "tabs": tabs, "zoom": zoom, "theme": theme, "next_tab": next})
}

/// Types a word into the find bar that is not in the file, and one that is there often.
fn find(bytes: usize) -> Value {
    let qa = Qa::launch(false);
    let tab = qa.open(&qa.write("big.rs", &repeat_bytes(RUST, bytes)));
    qa.settle();
    tab.view.grab_focus();
    focus_in(&qa.w.window);
    calm(Duration::from_secs(60));
    qa.w.editor.focus_find();
    pause(Duration::from_millis(500));
    let entry = qa.w.editor.search_entry();
    qa.reset();
    let search = |word: &str, wait: u64| -> Value {
        let mut stops = Vec::new();
        for end in 1..=word.len() {
            qa.probe.take();
            entry.set_text(&word[..end]);
            pause(Duration::from_millis(wait));
            stops.push(qa.probe.take().into_iter().fold(0.0, f64::max));
        }
        json!({"longest_stop_ms": stats(&stops), "status": qa.w.editor.find_status()})
    };
    json!({
        "mode": "find",
        "bytes": tab.buffer.char_count(),
        "absent": search("zqxj", 700),
        "frequent": search("self", 700),
    })
}

/// With `long` the text goes to the end of a line that is as long as the view is wide already, with
/// `graph` the project graph is open.
fn typing(lines: usize, chars: usize, interval: Duration, long: bool, graph: bool) -> Value {
    let qa = Qa::launch(false);
    let path = qa.write("large.rs", &repeat_lines(RUST, lines));
    let tab = qa.open(&path);
    if std::env::var_os("IMPRO_PERF_PLAIN").is_some() {
        tab.highlighter.set_language("Plain Text");
    }
    let opened = ms(qa.settle());
    let buffer = tab.buffer.clone();
    buffer.place_cursor(&buffer.start_iter());
    // Changes of the view's scroll position (value) and extent (upper, page size).
    let scrolled = Rc::new(Cell::new((0u32, 0u32)));
    if let Some(adjustment) = tab.view.vadjustment() {
        let count = scrolled.clone();
        adjustment.connect_value_changed(move |_| count.set((count.get().0 + 1, count.get().1)));
        let count = scrolled.clone();
        adjustment.connect_changed(move |_| count.set((count.get().0, count.get().1 + 1)));
    }
    tab.view.grab_focus();
    focus_in(&qa.w.window);
    painted(&qa.w.window, &qa.draws);
    pause(Duration::from_millis(300));
    if graph {
        assert!(qa.w.open_graph().is_some(), "the graph");
        pause(Duration::from_millis(1500));
        tab.view.grab_focus();
        focus_in(&qa.w.window);
        pause(Duration::from_millis(500));
    }
    qa.draws.watch_text(&tab.view);
    let sideways = Rc::new(Cell::new(0u32));
    let count = sideways.clone();
    tab.view
        .hadjustment()
        .unwrap()
        .connect_value_changed(move |_| count.set(count.get() + 1));
    if long {
        // Line 3, a line of code.
        let mut at = buffer.iter_at_line(2);
        at.forward_to_line_end();
        buffer.place_cursor(&at);
        let bar = tab.view.hadjustment().unwrap();
        while bar.value() == bar.lower() {
            type_keys(&qa, text_keys("wide = 1 + "), Duration::from_millis(1));
            pause(Duration::from_millis(300));
        }
    }
    let phase = |count: usize, gap: Duration| -> Value {
        let before = buffer.char_count();
        qa.reset();
        let start = qa.mark();
        let (frames, pixels) = (qa.draws.count.get(), qa.draws.pixels.get());
        scrolled.set((0, 0));
        sideways.set(0);
        let keys = if long {
            text_keys(&typing_text(count))
        } else {
            typing_keys(count)
        };
        type_keys(&qa, keys, gap);
        let typed = qa.mark();
        let frames = qa.draws.count.get() - frames;
        let pixels = qa.draws.pixels.get() - pixels;
        let stalls = qa.probe.take();
        let keys = qa.draws.take();
        let settle = ms(qa.settle());
        pause(Duration::from_millis(200));
        let settled = qa.mark();
        let inserted = (buffer.char_count() - before) as usize;
        assert_eq!(inserted, count, "typed characters did not all arrive");
        let burst = Span::new(start, typed);
        json!({
            "chars": count,
            "interval_ms": ms(gap),
            "chars_per_s": round(count as f64 / (burst.wall / 1000.0)),
            "per_char": burst.per(count),
            "with_settle_per_char": Span::new(start, settled).per(count),
            "frames_per_char": round(frames as f64 / count as f64),
            "painted_kpx_per_frame": round(pixels / 1000.0 / frames.max(1) as f64),
            "scroll_changes": scrolled.get().0,
            "sideways": sideways.get(),
            "extent_changes": scrolled.get().1,
            "burst": burst.json(),
            "settle_ms": round(settle),
            "stall_ms": stats(&stalls),
            "settle_stall_ms": stats(&qa.probe.take()),
            "key_to_draw_ms": stats(&keys),
        })
    };
    let burst = phase(chars, interval);
    let paced = phase(30, Duration::from_millis(150));
    json!({
        "mode": "typing",
        "lines": buffer.line_count(),
        "open_settle_ms": round(opened),
        "burst": burst,
        "paced": paced,
        "max_highlight_batch_ms": round(ms(tab.highlighter.max_batch())),
    })
}

/// Opens a JSON file, or one that has no colours, with one line of `chars` characters, and presses
/// keys in that line.
fn wide(chars: usize, plain: bool) -> Value {
    let qa = Qa::launch(false);
    let item = r#"{"id": 17, "name": "alpha", "on": true, "at": [1, 2.5, null]}, "#;
    let line: String = item.chars().cycle().take(chars).collect();
    let name = if plain { "wide.txt" } else { "wide.json" };
    let path = qa.write(name, &format!("[\n{line}\n]\n"));
    let started = Instant::now();
    qa.probe.take();
    let tab = qa.open(&path);
    qa.settle();
    let opened = ms(started.elapsed());
    let opening = stats(&qa.probe.take());
    let mut caret = tab.buffer.iter_at_line(1);
    caret.forward_chars(20);
    tab.buffer.place_cursor(&caret);
    tab.view.grab_focus();
    focus_in(&qa.w.window);
    pause(Duration::from_millis(500));
    let press = |keyval: gdk::keys::Key| -> Value {
        qa.reset();
        let (mut stops, mut work) = (Vec::new(), Vec::new());
        for _ in 0..5 {
            qa.probe.take();
            let cpu = perf::thread_cpu();
            type_keys(
                &qa,
                vec![(*keyval, gdk::ModifierType::empty())],
                Duration::from_millis(1),
            );
            qa.settle();
            pause(Duration::from_millis(300));
            stops.push(qa.probe.take().into_iter().fold(0.0, f64::max));
            work.push(ms(perf::thread_cpu() - cpu));
        }
        json!({"longest_stop_ms": stats(&stops), "work_ms": stats(&work)})
    };
    json!({
        "mode": "wide",
        "chars": chars,
        "coloured": tab.buffer.iter_at_line_offset(1, 2).tags().len(),
        "open_ms": round(opened),
        "open_stall_ms": opening,
        "letter": press(gdk::keys::Key::from_unicode('n')),
        "right": press(gdk::keys::constants::Right),
        "down": press(gdk::keys::constants::Down),
    })
}

fn big(bytes: usize) -> Value {
    let qa = Qa::launch(false);
    let text = repeat_bytes(RUST, bytes);
    let size = text.len();
    let path = qa.write("big.rs", &text);
    drop(text);
    qa.reset();
    let start = qa.mark();
    qa.w.editor.open_file(&path);
    let loaded = wait(Duration::from_secs(120), "the file load", || {
        !qa.w.editor.is_busy() && qa.w.editor.tab_for_path(&path).is_some()
    });
    let tab = qa.w.editor.tab_for_path(&path).unwrap();
    let buffer = tab.buffer.clone();
    let visible = wait(SETTLE_LIMIT, "visible highlighting", || {
        line_highlighted(&buffer, 1)
    }) + loaded;
    let full = ms(qa.settle()) + ms(loaded);
    let opened = qa.mark();
    let open_stalls = qa.probe.take();
    // One edit near the top, then a short paced run.
    let mut iter = buffer.iter_at_line(10);
    buffer.place_cursor(&iter);
    tab.view.scroll_to_iter(&mut iter, 0.0, false, 0.0, 0.0);
    tab.view.grab_focus();
    focus_in(&qa.w.window);
    painted(&qa.w.window, &qa.draws);
    pause(Duration::from_millis(300));
    qa.reset();
    let trace = CpuTrace::start();
    let before = qa.mark();
    send_key(
        &qa.w.window,
        *gdk::keys::Key::from_unicode('x'),
        gdk::ModifierType::empty(),
    );
    let edit_settle = ms(qa.settle());
    let edited = qa.mark();
    let edit_trace = trace.finish();
    let edit_stalls = qa.probe.take();
    pause(Duration::from_millis(300));
    // Open a block comment above the rest of the file, then remove it again:
    // each step changes the highlighting of every following line.
    let mut cascade = Vec::new();
    for keys in [
        text_keys("/*"),
        vec![(*gdk::keys::constants::BackSpace, gdk::ModifierType::empty()); 2],
    ] {
        qa.reset();
        let trace = CpuTrace::start();
        let before = qa.mark();
        type_keys(&qa, keys, Duration::from_millis(10));
        let settle = ms(qa.settle());
        let after = qa.mark();
        cascade.push(json!({
            "settle_ms": round(settle),
            "cpu": Span::new(before, after).json(),
            "trace": trace.finish(),
            "stall_ms": stats(&qa.probe.take()),
        }));
        pause(Duration::from_millis(300));
    }
    let length = buffer
        .text(&buffer.start_iter(), &buffer.end_iter(), true)
        .map_or(0, |t| t.len());
    assert!(
        length == size + 1,
        "the cascading edit did not round-trip ({length} bytes, expected {})",
        size + 1
    );
    qa.reset();
    let paced_start = qa.mark();
    type_keys(&qa, text_keys(&typing_text(10)), Duration::from_millis(150));
    let paced_settle = ms(qa.settle());
    let paced_end = qa.mark();
    json!({
        "mode": "big",
        "bytes": size,
        "lines": buffer.line_count(),
        "skipped": tab.highlighter.skipped(),
        "open": {
            "loaded_ms": round(ms(loaded)),
            "visible_highlight_ms": round(ms(visible)),
            "full_highlight_ms": round(full),
            "cpu": Span::new(start, opened).json(),
            "stall_ms": stats(&open_stalls),
            "max_load_slice_ms": round(ms(tab.max_load_slice())),
        },
        "edit": {
            "settle_ms": round(edit_settle),
            "cpu": Span::new(before, edited).json(),
            "trace": edit_trace,
            "stall_ms": stats(&edit_stalls),
        },
        "cascade_open": cascade[0],
        "cascade_close": cascade[1],
        "paced": {
            "chars": 10,
            "settle_ms": round(paced_settle),
            "per_char": Span::new(paced_start, paced_end).per(10),
            "stall_ms": stats(&qa.probe.take()),
        },
        "max_highlight_batch_ms": round(ms(tab.highlighter.max_batch())),
    })
}

/// The visible rows.
fn terminal_text(terminal: &impro_vte::Terminal) -> String {
    terminal
        .text_format(impro_vte::Format::Text)
        .unwrap_or_default()
        .to_string()
}
/// Longest output-consumption callback (only the Windows widget records it).
fn output_slice_ms(terminal: &impro_vte::Terminal) -> Option<f64> {
    #[cfg(windows)]
    return Some(round(ms(terminal.maximum_output_slice())));
    #[cfg(not(windows))]
    {
        let _ = terminal;
        None
    }
}
/// Waits until the terminal has printed nothing for `quiet`.
fn quiet(terminal: &impro_vte::Terminal, quiet: Duration) {
    let last = Rc::new(Cell::new(Instant::now()));
    let seen = last.clone();
    let id = terminal.connect_contents_changed(move |_| seen.set(Instant::now()));
    wait(Duration::from_secs(60), "a quiet terminal", || {
        last.get().elapsed() >= quiet
    });
    terminal.disconnect(id);
}

fn terminal(chars: usize, interval: Duration) -> Value {
    let qa = Qa::launch(true);
    let pane = qa.terminal();
    let terminal = pane.terminal.clone().unwrap();
    quiet(&terminal, Duration::from_millis(1500));
    qa.w.terminal_bottom.focus_terminal();
    focus_in(&qa.w.window);
    painted(&qa.w.window, &qa.draws);
    quiet(&terminal, Duration::from_millis(500));
    let echoes = Rc::new(RefCell::new(Vec::new()));
    let pending = Rc::new(RefCell::new(VecDeque::<Instant>::new()));
    let (log, queue) = (echoes.clone(), pending.clone());
    let id = terminal.connect_contents_changed(move |_| {
        let now = Instant::now();
        for sent in queue.borrow_mut().drain(..) {
            log.borrow_mut().push(ms(now - sent));
        }
    });
    let text: String = "echo impro perf typing check "
        .chars()
        .cycle()
        .take(chars)
        .collect();
    qa.reset();
    let start = qa.mark();
    let frames = qa.draws.count.get();
    KEY_CPU.with(|k| k.set(Duration::ZERO));
    let keys = text_keys(&text);
    let count = keys.len();
    {
        let queue = Rc::new(RefCell::new(VecDeque::from(keys)));
        let finished = Rc::new(Cell::new(false));
        let (window, draws, done, sent) = (
            qa.w.window.clone(),
            qa.draws.clone(),
            finished.clone(),
            pending.clone(),
        );
        glib::timeout_add_local(interval, move || {
            let Some((keyval, state)) = queue.borrow_mut().pop_front() else {
                done.set(true);
                return glib::ControlFlow::Break;
            };
            let now = Instant::now();
            draws.waiting.borrow_mut().push(now);
            sent.borrow_mut().push_back(now);
            send_key(&window, keyval, state);
            glib::ControlFlow::Continue
        });
        wait(Duration::from_secs(120), "terminal typing", || {
            finished.get()
        });
    }
    let typed = qa.mark();
    let frames = qa.draws.count.get() - frames;
    let stalls = qa.probe.take();
    quiet(&terminal, Duration::from_millis(500));
    let settled = qa.mark();
    terminal.disconnect(id);
    let tail: String = text.chars().skip(count.saturating_sub(8)).collect();
    let echoed = terminal_text(&terminal).contains(tail.trim());
    // Clear the typed line: Escape in PSReadLine, Ctrl+U in POSIX shells.
    let (key, state) = gtk::accelerator_parse(if cfg!(windows) {
        "Escape"
    } else {
        "<Control>u"
    });
    send_key(&qa.w.window, key, state);
    let burst = Span::new(start, typed);
    let result = json!({
        "mode": "terminal",
        "chars": count,
        "frames_per_char": round(frames as f64 / count as f64),
        "key_dispatch_cpu_ms_per_char": round(ms(KEY_CPU.with(|k| k.get())) / count as f64),
        "interval_ms": ms(interval),
        "chars_per_s": round(count as f64 / (burst.wall / 1000.0)),
        "per_char": burst.per(count),
        "with_echo_per_char": Span::new(start, settled).per(count),
        "burst": burst.json(),
        "stall_ms": stats(&stalls),
        "settle_stall_ms": stats(&qa.probe.take()),
        "key_to_draw_ms": stats(&qa.draws.take()),
        "key_to_output_ms": stats(&echoes.borrow()),
        "max_output_slice_ms": output_slice_ms(&terminal),
        "echo_seen": echoed,
    });
    quiet(&terminal, Duration::from_millis(300));
    result
}

/// `bulk` writes the file with one console write instead of `type`: ConPTY then renders it in
/// large chunks, while `type` makes it emit about one line per read, which limits the rate to
/// what the console host produces rather than what the terminal consumes.
fn flood(lines: usize, columns: usize, bulk: bool) -> Value {
    let qa = Qa::launch(true);
    let pane = qa.terminal();
    let terminal = pane.terminal.clone().unwrap();
    quiet(&terminal, Duration::from_millis(1500));
    let mut text = String::with_capacity(lines * (columns + 2));
    for line in 0..lines {
        let head = format!("{line:06} ");
        text.push_str(&head);
        text.extend(
            "abcdefghijklmnopqrstuvwxyz0123456789"
                .chars()
                .cycle()
                .skip(line % 36)
                .take(columns.saturating_sub(head.len())),
        );
        text.push_str(if cfg!(windows) { "\r\n" } else { "\n" });
    }
    let path = qa.write("flood.txt", &text);
    let path_text = path.display().to_string();
    // The sentinel is built by the shell, so the echoed command line cannot match it.
    let command = if cfg!(windows) && bulk {
        format!("[Console]::Out.Write([IO.File]::ReadAllText('{path_text}')); 'FLOOD' + '-DONE'\r")
    } else if cfg!(windows) {
        format!("cmd /c type \"{path_text}\"; 'FLOOD' + '-DONE'\r")
    } else {
        format!("cat '{path_text}'; printf 'FLOOD%s\\n' -DONE\n")
    };
    painted(&qa.w.window, &qa.draws);
    qa.reset();
    let start = qa.mark();
    terminal.feed_child(command.as_bytes());
    // Reading the screen is not free: look after output, at most every 20 ms,
    // and on the wait's own 50 ms tick in case the last output came too soon.
    let seen = Rc::new(Cell::new(false));
    let checked = Rc::new(Cell::new(Instant::now()));
    let check = {
        let (seen, checked) = (seen.clone(), checked.clone());
        move |t: &impro_vte::Terminal, gap: Duration| {
            if !seen.get() && checked.get().elapsed() >= gap {
                checked.set(Instant::now());
                seen.set(terminal_text(t).contains("FLOOD-DONE"));
            }
            seen.get()
        }
    };
    let on_output = check.clone();
    let id = terminal.connect_contents_changed(move |t| {
        on_output(t, Duration::from_millis(20));
    });
    let debug = std::env::var_os("IMPRO_PERF_DEBUG").is_some();
    let dumped = Cell::new(Instant::now());
    let elapsed = wait(Duration::from_secs(300), "the flood sentinel", || {
        if debug && dumped.get().elapsed() > Duration::from_secs(5) {
            dumped.set(Instant::now());
            eprintln!("--- terminal ---\n{}", terminal_text(&terminal));
        }
        check(&terminal, Duration::from_millis(50))
    });
    let done = qa.mark();
    terminal.disconnect(id);
    let stalls = qa.probe.take();
    painted(&qa.w.window, &qa.draws);
    json!({
        "mode": if bulk { "flood-bulk" } else { "flood" },
        "lines": lines,
        "columns": columns,
        "bytes": text.len(),
        "elapsed_ms": round(ms(elapsed)),
        "mb_per_s": round(text.len() as f64 / 1_048_576.0 / elapsed.as_secs_f64()),
        "cpu": Span::new(start, done).json(),
        "stall_ms": stats(&stalls),
        "max_output_slice_ms": output_slice_ms(&terminal),
    })
}

/// Full-window redraws of the start-up layout (terminal dock shown): how long the
/// toplevel's draw handler runs once fonts, glyphs and icons are warm.
fn redraw(count: usize) -> Value {
    let qa = Qa::launch(true);
    qa.terminal();
    let window = qa.w.window.clone();
    let began = Rc::new(Cell::new(None::<Instant>));
    let took = Rc::new(RefCell::new(Vec::new()));
    let begin = began.clone();
    window.connect_draw(move |_, _| {
        begin.set(Some(Instant::now()));
        glib::Propagation::Proceed
    });
    let (end, durations) = (began.clone(), took.clone());
    window.connect_local("draw", true, move |_| {
        if let Some(at) = end.take() {
            durations.borrow_mut().push(ms(at.elapsed()));
        }
        Some(false.to_value())
    });
    pause(Duration::from_millis(500));
    let mut full = Vec::new();
    for _ in 0..count {
        took.borrow_mut().clear();
        window.queue_draw();
        painted(&window, &qa.draws);
        full.push(took.borrow().iter().copied().fold(0.0, f64::max));
        pause(Duration::from_millis(200));
    }
    json!({"mode": "redraw", "full_draw_ms": full.iter().map(|v| round(*v)).collect::<Vec<_>>()})
}

/// Pastes a long text into a source file, as the clipboard would.
fn paste(bytes: usize) -> Value {
    let qa = Qa::launch(false);
    let tab = qa.open(&qa.write("paste.rs", &repeat_lines(RUST, 500)));
    qa.settle();
    tab.view.grab_focus();
    focus_in(&qa.w.window);
    tab.buffer.place_cursor(&tab.buffer.iter_at_line(250));
    calm(Duration::from_secs(60));
    let clipboard = gtk::Clipboard::get(&gdk::SELECTION_CLIPBOARD);
    clipboard.set_text(&repeat_bytes(RUST, bytes));
    pause(Duration::from_millis(500));
    qa.reset();
    let (before, start, begin) = (tab.buffer.char_count(), Instant::now(), perf::thread_cpu());
    tab.view.emit_paste_clipboard();
    wait(Duration::from_secs(30), "the text", || {
        tab.buffer.char_count() > before
    });
    let there = ms(start.elapsed());
    painted(&qa.w.window, &qa.draws);
    let seen = ms(start.elapsed());
    calm(Duration::from_secs(60));
    json!({
        "mode": "paste",
        "bytes": bytes,
        "there_ms": round(there),
        "seen_ms": round(seen),
        "stall_ms": stats(&qa.probe.take()),
        "work_ms": round(ms(perf::thread_cpu() - begin)),
    })
}

/// The wheel over the explorer and over the results of Search in Files.
fn lists(files: usize) -> Value {
    let qa = Qa::launch(false);
    qa.w.window.maximize();
    for i in 0..files {
        let text = format!("// needle {i}\nfn one() {{}}\nlet needle = {i};\n");
        qa.write(&format!("file{i:04}.rs"), &text);
    }
    qa.w.explorer.refresh();
    pause(Duration::from_millis(500));
    let run = |list: &gtk::TreeView, name: &str| -> Value {
        qa.quiet();
        let bar = list.vadjustment().expect("a scrolled list");
        let film = Film::watch(&qa, list, &bar);
        let (view, first) = (list.clone(), bar.value().trunc());
        qa.reset();
        let screen = Compositions::watch();
        let start = qa.mark();
        steadily(50, Duration::from_millis(40), move || wheel(&view, 1.0));
        pause(Duration::from_millis(500));
        let end = qa.mark();
        #[cfg(windows)]
        sampler::report();
        let (refreshes, pictures) = (screen.finish(), film.take());
        json!({
            "list": name,
            "height": bar.upper(),
            "motion": motion(&pictures, first, &refreshes),
            "pictures": pictures.len(),
            "picture_ms": stats(&pictures.iter().map(|p| p.wall).collect::<Vec<_>>()),
            "picture_cpu_ms": stats(&pictures.iter().map(|p| p.cpu).collect::<Vec<_>>()),
            "per_step": Span::new(start, end).per(50),
            "steps": 50,
            "stall_ms": stats(&qa.probe.take()),
        })
    };
    let tree = qa.w.explorer.tree();
    tree.expand_row(&gtk::TreePath::new_first(), false);
    wait(Duration::from_secs(20), "the files in the explorer", || {
        let model = tree.model().expect("a model");
        let root = model.iter_first();
        root.is_some_and(|root| model.iter_n_children(Some(&root)) >= files as i32)
    });
    pause(Duration::from_millis(500));
    let explorer = run(&tree, "explorer");
    let search = qa.w.explorer.search();
    search.search_now(Some("needle"));
    wait(Duration::from_secs(30), "the search", || {
        !search.is_searching()
    });
    pause(Duration::from_secs(1));
    let results = run(&search.tree(), "results");
    json!({"mode": "lists", "files": files, "wheel_fast": explorer, "wheel_slow": results})
}

/// The page of a commit that adds so many source files, and how long its parts take.
fn commit(files: usize, lines: usize) -> Value {
    let qa = Qa::launch(false);
    let git = |args: &[&str]| -> String {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(&qa.root)
            .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
            .args(args)
            .output()
            .expect("git");
        assert!(out.status.success(), "{out:?}");
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    };
    git(&["init", "-q"]);
    qa.write("first.txt", "first\n");
    git(&["add", "."]);
    git(&["commit", "-qm", "first"]);
    let text = repeat_lines(RUST, lines);
    for i in 0..files {
        qa.write(&format!("file{i}.rs"), &format!("// file {i}\n{text}"));
    }
    git(&["add", "."]);
    git(&["commit", "-qm", "many files"]);
    let hash = git(&["rev-parse", "HEAD"]);
    let mut collect = Vec::new();
    for _ in 0..2 {
        let started = Instant::now();
        let limits = impro_gitviews::diff::Limits::default();
        let data = impro_gitviews::diff::commit_detail(
            &qa.root,
            &hash,
            limits,
            Some(&impro::DiffHighlighter),
        );
        collect.push(round(ms(started.elapsed())));
        assert_eq!(data["ok"], true, "{data}");
    }
    calm(Duration::from_secs(60));
    qa.reset();
    let (start, opened) = (qa.mark(), Instant::now());
    qa.w.open_commit(&hash);
    let view = qa.w.commit_views().remove(0);
    let shown = Rc::new(Cell::new(None));
    wait(Duration::from_secs(60), "the page", || {
        if shown.get().is_none() && view.timings().data_to_paint.is_some() {
            shown.set(Some(opened.elapsed()));
        }
        shown.get().is_some()
    });
    qa.quiet();
    let end = qa.mark();
    json!({
        "mode": "commit",
        "files": files,
        "lines": lines,
        "collect_ms": collect,
        "shown_ms": shown.get().map(|at| round(ms(at))),
        "until_quiet": Span::new(start, end).json(),
        "stall_ms": stats(&qa.probe.take()),
    })
}

/// What a hand at the right edge of the window does: each step takes away 6 pixels.
#[cfg(windows)]
fn pull_edge(window: &gtk::ApplicationWindow) -> Box<dyn Fn(i32)> {
    use glib::translate::ToGlibPtr;
    use windows_sys::Win32::{
        Foundation::{HWND, RECT},
        UI::WindowsAndMessaging::*,
    };
    extern "C" {
        fn gdk_win32_window_get_handle(window: *mut gdk::ffi::GdkWindow) -> HWND;
    }
    // GTK's own `resize` waits for an answer of the window before it paints. A hand does not.
    let native = window.window().expect("a window");
    // SAFETY: a live window of the Win32 backend, moved from the thread it belongs to.
    unsafe {
        let handle = gdk_win32_window_get_handle(native.to_glib_none().0);
        let mut place = RECT::default();
        GetWindowRect(handle, &mut place);
        let (width, height) = (place.right - place.left, place.bottom - place.top);
        let (goal, pulling) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(false)));
        Box::new(move |i| {
            // The window takes a while for each size, and then it gets the place of the mouse.
            goal.set(i);
            if pulling.replace(true) {
                return;
            }
            let (goal, pulling) = (goal.clone(), pulling.clone());
            glib::idle_add_local_full(glib::Priority::DEFAULT, move || {
                pulling.set(false);
                let flags = SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE;
                SetWindowPos(
                    handle,
                    HWND_TOP,
                    0,
                    0,
                    width - 6 * goal.get(),
                    height,
                    flags,
                );
                glib::ControlFlow::Break
            });
        })
    }
}
#[cfg(not(windows))]
fn pull_edge(window: &gtk::ApplicationWindow) -> Box<dyn Fn(i32)> {
    let (window, (width, height)) = (window.clone(), window.size());
    Box::new(move |i| window.resize(width - 6 * i, height))
}
/// The editor gets another width, 60 times a second: from the edge of the window, from the divider
/// next to the explorer, and for comparison another height from the divider above the terminal.
fn resize(lines: usize, maximized: bool) -> Value {
    let qa = Qa::launch(true);
    qa.terminal();
    let window = qa.w.window.clone();
    if maximized {
        window.maximize();
    } else {
        window.resize(2400, 1300);
    }
    let tab = qa.open(&qa.write("resize.rs", &repeat_lines(RUST, lines)));
    qa.settle();
    tab.view.grab_focus();
    focus_in(&window);
    let pictures = Rc::new(RefCell::new(Vec::<(Instant, f64)>::new()));
    let began = Rc::new(Cell::new(None::<Instant>));
    let begin = began.clone();
    window.connect_draw(move |_, _| {
        begin.set(Some(Instant::now()));
        glib::Propagation::Proceed
    });
    let film = pictures.clone();
    window.connect_local("draw", true, move |_| {
        if let Some(at) = began.take() {
            film.borrow_mut().push((at, ms(at.elapsed())));
        }
        Some(false.to_value())
    });
    calm(Duration::from_secs(60));
    let only = std::env::var("IMPRO_PERF_ONLY").unwrap_or_default();
    let run = |name: &str, step: Box<dyn Fn(i32)>| -> Value {
        if !only.is_empty() && !only.split(',').any(|part| part == name) {
            return Value::Null;
        }
        const STEPS: usize = 90;
        qa.reset();
        pictures.borrow_mut().clear();
        let start = qa.mark();
        let count = Cell::new(0);
        steadily(STEPS, Duration::from_micros(16_667), move || {
            count.set(count.get() + 1);
            step(count.get());
        });
        let end = qa.mark();
        #[cfg(windows)]
        sampler::report();
        let shown = std::mem::take(&mut *pictures.borrow_mut());
        let stalls = stats(&qa.probe.take());
        let gaps: Vec<_> = shown.windows(2).map(|p| ms(p[1].0 - p[0].0)).collect();
        let after = calm(Duration::from_secs(60));
        json!({
            "pictures": shown.len(),
            "per_s": round(shown.len() as f64 / (end.at - start.at).as_secs_f64()),
            "gap_ms": stats(&gaps),
            "draw_ms": stats(&shown.iter().map(|p| p.1).collect::<Vec<_>>()),
            "per_step": Span::new(start, end).per(STEPS),
            "stall_ms": stalls,
            "work_after_ms": round(ms(after)),
        })
    };
    let (width, height) = window.size();
    let edge = run("edge", pull_edge(&window));
    let sidebar = qa.w.sidebar.clone();
    let place = sidebar.position();
    let explorer = run(
        "explorer",
        Box::new(move |i| sidebar.set_position(place + 4 * i)),
    );
    let dock = qa.w.dock_bottom.clone();
    let place = dock.position();
    let terminal = run(
        "terminal",
        Box::new(move |i| dock.set_position(place - 3 * i)),
    );
    json!({
        "mode": "resize",
        "lines": tab.buffer.line_count(),
        "window": [width, height],
        "edge": edge,
        "explorer": explorer,
        "terminal": terminal,
    })
}

fn idle(seconds: u64) -> Value {
    let qa = Qa::launch(true);
    let pane = qa.terminal();
    let terminal = pane.terminal.clone().unwrap();
    quiet(&terminal, Duration::from_millis(1500));
    let path = qa.write("main.rs", &repeat_lines(RUST, 2_000));
    let tab = qa.open(&path);
    qa.settle();
    let window = Duration::from_secs(seconds);
    let mut phases = serde_json::Map::new();
    for (name, focus) in [("editor", true), ("terminal", false)] {
        if focus {
            tab.view.grab_focus();
        } else {
            qa.w.terminal_bottom.focus_terminal();
        }
        focus_in(&qa.w.window);
        pause(Duration::from_secs(2));
        qa.reset();
        let start = qa.mark();
        pause(window);
        let end = qa.mark();
        let span = Span::new(start, end);
        phases.insert(
            name.into(),
            json!({
                "cpu": span.json(),
                "cpu_percent_of_core": round(span.cpu / span.wall * 100.0),
                "draws_per_s": round(qa.draws.count.get() as f64 / seconds as f64),
                "stall_ms": stats(&qa.probe.take()),
            }),
        );
        qa.draws.count.set(0);
    }
    json!({"mode": "idle", "seconds": seconds, "phases": phases, "resident_kib": perf::resident_kib()})
}

fn main() {
    // Settings and the shell's profile data go to a scratch folder: config_root()
    // reads APPDATA on Windows and XDG_CONFIG_HOME elsewhere.
    let scratch = tempfile::tempdir().unwrap();
    std::env::set_var("XDG_CONFIG_HOME", scratch.path());
    #[cfg(windows)]
    {
        std::env::set_var("APPDATA", scratch.path());
        // The Windows IME module only commits text for real WM_KEYDOWN messages and
        // ignores synthesised key events; the simple module accepts them. Per-key cost
        // does not depend on the module (perf-audit.md).
        std::env::set_var("GTK_IM_MODULE", "gtk-im-context-simple");
        // An MSYS or Git Bash `SHELL` would replace the dock's PowerShell.
        std::env::remove_var("SHELL");
    }
    gtk::init().expect("a display");
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = |index: usize, default: u64| -> u64 {
        args.get(index + 1)
            .map(|v| v.parse().expect("a number"))
            .unwrap_or(default)
    };
    let mode = args.first().map(String::as_str).unwrap_or("switch");
    let started = Instant::now();
    let mut result = match mode {
        "switch" => switch(arg(0, 3) as usize),
        "typing" => typing(
            arg(0, 11_000) as usize,
            arg(1, 300) as usize,
            Duration::from_millis(arg(2, 6)),
            arg(3, 0) == 1,
            arg(4, 0) == 1,
        ),
        "focus" => focus(arg(0, 11_000) as usize),
        "look" => look(arg(0, 40) as usize, arg(1, 0) == 1),
        "find" => find(arg(0, 1_450_000) as usize),
        "wide" => wide(arg(0, 1_990) as usize, arg(1, 0) == 1),
        "big" => big(arg(0, 1_450_000) as usize),
        "terminal" => terminal(arg(0, 80) as usize, Duration::from_millis(arg(1, 6))),
        "flood" => flood(arg(0, 6_000) as usize, arg(1, 110) as usize, false),
        "flood-bulk" => flood(arg(0, 6_000) as usize, arg(1, 110) as usize, true),
        "idle" => idle(arg(0, 10)),
        "paste" => paste(arg(0, 1_000_000) as usize),
        "lists" => lists(arg(0, 1_000) as usize),
        "commit" => commit(arg(0, 250) as usize, arg(1, 238) as usize),
        "resize" => resize(arg(0, 2_000) as usize, arg(1, 0) == 1),
        "redraw" => redraw(arg(0, 5) as usize),
        "scroll" => scroll(arg(0, 3_000) as usize, arg(1, 0) as usize),
        "table" => table(arg(0, 200) as usize, arg(1, 6) as usize),
        other => panic!(
            "unknown mode {other}: switch|focus|look|find|typing|wide|big|commit|lists|paste|terminal|flood|flood-bulk|idle|redraw|resize|scroll|table"
        ),
    };
    #[cfg(windows)]
    sampler::report();
    widget_draws::report();
    #[cfg(windows)]
    invalidations::report();
    result["platform"] = std::env::consts::OS.into();
    result["harness_s"] = round(started.elapsed().as_secs_f64()).into();
    result["launch_quiet_ms"] = round(QUIET_MS.with(Cell::get)).into();
    result["process_cpu_ms"] = round(ms(perf::process_cpu())).into();
    println!("{result}");
}

/// A sampling profiler for the GTK thread: another thread suspends it every millisecond and
/// records its instruction pointer. Samples are attributed to modules and to the nearest
/// exported symbol at or below them (a static function shows up as the export before it).
#[cfg(windows)]
mod sampler {
    use std::{
        cell::RefCell,
        collections::HashMap,
        ffi::{c_char, CStr},
        sync::{
            atomic::{AtomicBool, Ordering},
            Arc,
        },
        thread::JoinHandle,
        time::Duration,
    };
    use windows_sys::Win32::{
        Foundation::{CloseHandle, DuplicateHandle, DUPLICATE_SAME_ACCESS, HANDLE, HMODULE},
        System::{
            Diagnostics::Debug::{GetThreadContext, CONTEXT, CONTEXT_CONTROL_AMD64},
            ProcessStatus::{
                K32EnumProcessModules, K32GetModuleBaseNameW, K32GetModuleInformation, MODULEINFO,
            },
            Threading::{GetCurrentProcess, GetCurrentThread, ResumeThread, SuspendThread},
        },
    };

    #[repr(C, align(16))]
    struct Context(CONTEXT);

    struct Running {
        stop: Arc<AtomicBool>,
        thread: JoinHandle<Vec<u64>>,
    }
    thread_local! {
        static RUNNING: RefCell<Option<Running>> = const { RefCell::new(None) };
    }

    /// Starts sampling the calling thread, discarding an earlier run.
    pub fn start() {
        let mut handle: HANDLE = std::ptr::null_mut();
        unsafe {
            DuplicateHandle(
                GetCurrentProcess(),
                GetCurrentThread(),
                GetCurrentProcess(),
                &mut handle,
                0,
                0,
                DUPLICATE_SAME_ACCESS,
            );
        }
        let target = handle as usize;
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let thread = std::thread::spawn(move || {
            let handle = target as HANDLE;
            let mut samples = Vec::with_capacity(1 << 16);
            while !flag.load(Ordering::Relaxed) {
                unsafe {
                    if SuspendThread(handle) != u32::MAX {
                        let mut context: Context = std::mem::zeroed();
                        context.0.ContextFlags = CONTEXT_CONTROL_AMD64;
                        if GetThreadContext(handle, &mut context.0) != 0 {
                            samples.push(context.0.Rip);
                        }
                        ResumeThread(handle);
                    }
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            unsafe { CloseHandle(handle) };
            samples
        });
        let previous = RUNNING.with(|r| r.borrow_mut().replace(Running { stop, thread }));
        if let Some(previous) = previous {
            previous.stop.store(true, Ordering::Relaxed);
            let _ = previous.thread.join();
        }
    }

    pub(super) struct Module {
        base: u64,
        size: u64,
        name: String,
        exports: Vec<(u32, String)>,
    }
    /// `module!nearest export` for an instruction address.
    pub(super) fn symbolize(modules: &[Module], ip: u64) -> String {
        let index = modules.partition_point(|m| m.base <= ip);
        let Some(module) = index
            .checked_sub(1)
            .map(|i| &modules[i])
            .filter(|m| ip < m.base + m.size)
        else {
            return format!("{ip:#x}");
        };
        let rva = (ip - module.base) as u32;
        let at = module.exports.partition_point(|e| e.0 <= rva);
        let symbol = at
            .checked_sub(1)
            .map(|i| module.exports[i].1.as_str())
            .unwrap_or("?");
        format!("{}!{symbol}", module.name)
    }
    pub(super) fn modules() -> Vec<Module> {
        let process = unsafe { GetCurrentProcess() };
        let mut handles: Vec<HMODULE> = vec![std::ptr::null_mut(); 1024];
        let mut needed = 0;
        unsafe {
            K32EnumProcessModules(
                process,
                handles.as_mut_ptr(),
                (handles.len() * std::mem::size_of::<HMODULE>()) as u32,
                &mut needed,
            );
        }
        handles.truncate(needed as usize / std::mem::size_of::<HMODULE>());
        let mut modules: Vec<Module> = handles
            .into_iter()
            .filter_map(|module| unsafe {
                let mut info: MODULEINFO = std::mem::zeroed();
                if K32GetModuleInformation(
                    process,
                    module,
                    &mut info,
                    std::mem::size_of::<MODULEINFO>() as u32,
                ) == 0
                {
                    return None;
                }
                let mut name = [0u16; 260];
                let length =
                    K32GetModuleBaseNameW(process, module, name.as_mut_ptr(), name.len() as u32);
                Some(Module {
                    base: info.lpBaseOfDll as u64,
                    size: info.SizeOfImage as u64,
                    name: String::from_utf16_lossy(&name[..length as usize]),
                    exports: exports(info.lpBaseOfDll as *const u8),
                })
            })
            .collect();
        modules.sort_by_key(|m| m.base);
        modules
    }
    /// The named exports of the PE image mapped at `base`, by address.
    unsafe fn exports(base: *const u8) -> Vec<(u32, String)> {
        let u32_at = |offset: usize| (base.add(offset) as *const u32).read_unaligned() as usize;
        let u16_at = |offset: usize| (base.add(offset) as *const u16).read_unaligned() as usize;
        let pe = u32_at(0x3c);
        if u32_at(pe) != 0x4550 {
            return Vec::new();
        }
        let optional = pe + 24;
        let directories = optional + if u16_at(optional) == 0x20b { 112 } else { 96 };
        let (table, size) = (u32_at(directories), u32_at(directories + 4));
        if table == 0 {
            return Vec::new();
        }
        let (names, functions, ordinals) = (
            u32_at(table + 0x20),
            u32_at(table + 0x1c),
            u32_at(table + 0x24),
        );
        let mut out: Vec<(u32, String)> = (0..u32_at(table + 0x18))
            .filter_map(|i| {
                let address = u32_at(functions + 4 * u16_at(ordinals + 2 * i));
                if (table..table + size).contains(&address) {
                    return None; // a forwarder
                }
                let name = CStr::from_ptr(base.add(u32_at(names + 4 * i)) as *const c_char);
                Some((address as u32, name.to_string_lossy().into_owned()))
            })
            .collect();
        out.sort_unstable();
        out
    }

    /// Stops sampling and prints where the GTK thread spent its time.
    pub fn report() {
        let Some(running) = RUNNING.with(|r| r.borrow_mut().take()) else {
            return;
        };
        running.stop.store(true, Ordering::Relaxed);
        let samples = running.thread.join().unwrap_or_default();
        let modules = modules();
        let mut by_module: HashMap<&str, usize> = HashMap::new();
        let mut by_symbol: HashMap<String, usize> = HashMap::new();
        for &rip in &samples {
            let index = modules.partition_point(|m| m.base <= rip);
            let module = index
                .checked_sub(1)
                .map(|i| &modules[i])
                .filter(|m| rip < m.base + m.size);
            let Some(module) = module else {
                *by_module.entry("?").or_default() += 1;
                continue;
            };
            *by_module.entry(&module.name).or_default() += 1;
            let rva = (rip - module.base) as u32;
            let at = module.exports.partition_point(|e| e.0 <= rva);
            let symbol = at
                .checked_sub(1)
                .map(|i| module.exports[i].1.as_str())
                .unwrap_or("?");
            *by_symbol
                .entry(format!("{}!{symbol}", module.name))
                .or_default() += 1;
        }
        let total = samples.len().max(1);
        eprintln!("sampler: {} samples of the GTK thread", samples.len());
        let mut modules: Vec<_> = by_module.into_iter().collect();
        modules.sort_by_key(|entry| std::cmp::Reverse(entry.1));
        for (name, count) in modules.iter().take(15) {
            eprintln!(
                "  module {:5.1}% {name}",
                *count as f64 * 100.0 / total as f64
            );
        }
        let mut symbols: Vec<_> = by_symbol.into_iter().collect();
        symbols.sort_by_key(|entry| std::cmp::Reverse(entry.1));
        for (name, count) in symbols.iter().take(45) {
            eprintln!(
                "  symbol {:5.1}% {name}",
                *count as f64 * 100.0 / total as f64
            );
        }
    }
}

/// With IMPRO_PERF_WIDGETS set: how often each widget drew after `Qa::reset`, how long it took
/// (inclusive of its children) and how many pixels its clip covered.
mod widget_draws {
    use gtk::prelude::*;
    use std::{cell::RefCell, collections::HashMap, rc::Rc, time::Instant};

    #[derive(Default)]
    struct Stats {
        count: u64,
        ms: f64,
        kpx: f64,
    }
    thread_local! {
        static STATS: Rc<RefCell<HashMap<String, Stats>>> = Rc::new(RefCell::new(HashMap::new()));
        static WATCHED: RefCell<bool> = const { RefCell::new(false) };
    }
    fn label(widget: &gtk::Widget) -> String {
        let classes = widget
            .style_context()
            .list_classes()
            .iter()
            .map(|c| c.to_string())
            .collect::<Vec<_>>()
            .join(".");
        format!(
            "{}#{}.{}",
            widget.type_().name(),
            widget.widget_name(),
            classes
        )
    }
    fn hook(widget: &gtk::Widget, stats: &Rc<RefCell<HashMap<String, Stats>>>) {
        let started = Rc::new(RefCell::new(None::<Instant>));
        let begin = started.clone();
        widget.connect_draw(move |_, _| {
            *begin.borrow_mut() = Some(Instant::now());
            glib::Propagation::Proceed
        });
        let log = stats.clone();
        widget.connect_local("draw", true, move |values| {
            let widget = values[0].get::<gtk::Widget>().ok()?;
            let at = started.borrow_mut().take()?;
            let kpx = values[1]
                .get::<gtk::cairo::Context>()
                .ok()
                .and_then(|cr| cr.clip_extents().ok())
                .map_or(0.0, |(x1, y1, x2, y2)| (x2 - x1) * (y2 - y1) / 1000.0);
            let mut log = log.borrow_mut();
            let entry = log.entry(label(&widget)).or_default();
            entry.count += 1;
            entry.ms += at.elapsed().as_secs_f64() * 1000.0;
            entry.kpx += kpx;
            Some(false.to_value())
        });
        if let Some(container) = widget.downcast_ref::<gtk::Container>() {
            container.forall(|child| hook(child, stats));
        }
    }
    pub fn watch(root: &gtk::Widget) {
        let stats = STATS.with(|s| s.clone());
        stats.borrow_mut().clear();
        if !WATCHED.with(|w| w.replace(true)) {
            hook(root, &stats);
        }
    }
    pub fn report() {
        let stats = STATS.with(|s| s.clone());
        let stats = stats.borrow();
        if stats.is_empty() {
            return;
        }
        let mut rows: Vec<_> = stats.iter().collect();
        rows.sort_by(|a, b| b.1.ms.total_cmp(&a.1.ms));
        eprintln!("widget draws since the last reset (count, inclusive ms, kpx):");
        for (name, s) in rows.iter().take(30) {
            eprintln!("  {:6} {:9.1} ms {:10.0} kpx  {name}", s.count, s.ms, s.kpx);
        }
    }
}

/// With IMPRO_PERF_INVALIDATE set (Windows): the call stacks that invalidate large parts of the
/// window after `Qa::reset`, from a GDK invalidate handler on the toplevel. With the value `text`,
/// those that invalidate large parts of the text.
#[cfg(windows)]
mod invalidations {
    use glib::translate::ToGlibPtr;
    use std::{cell::RefCell, collections::HashMap};

    /// Invalidations smaller than this many pixels are not recorded.
    const LARGE: i64 = 300_000;
    thread_local! {
        static STACKS: RefCell<Vec<Vec<u64>>> = const { RefCell::new(Vec::new()) };
    }
    unsafe extern "C" fn handler(
        _window: *mut gdk::ffi::GdkWindow,
        region: *mut gtk::cairo::ffi::cairo_region_t,
    ) {
        let mut extents = gtk::cairo::ffi::cairo_rectangle_int_t {
            x: 0,
            y: 0,
            width: 0,
            height: 0,
        };
        gtk::cairo::ffi::cairo_region_get_extents(region, &mut extents);
        if i64::from(extents.width) * i64::from(extents.height) < LARGE {
            return;
        }
        let mut frames = [std::ptr::null_mut(); 48];
        let count = windows_sys::Win32::System::Diagnostics::Debug::RtlCaptureStackBackTrace(
            1,
            frames.len() as u32,
            frames.as_mut_ptr(),
            std::ptr::null_mut(),
        );
        let stack = frames[..usize::from(count)]
            .iter()
            .map(|f| *f as u64)
            .collect();
        STACKS.with(|s| s.borrow_mut().push(stack));
    }
    pub fn watch(window: &gdk::Window) {
        STACKS.with(|s| s.borrow_mut().clear());
        let raw: *mut gdk::ffi::GdkWindow = window.to_glib_none().0;
        unsafe { gdk::ffi::gdk_window_set_invalidate_handler(raw, Some(handler)) };
    }
    pub fn report() {
        let stacks = STACKS.with(|s| std::mem::take(&mut *s.borrow_mut()));
        if stacks.is_empty() {
            return;
        }
        let modules = super::sampler::modules();
        let mut counts: HashMap<Vec<String>, usize> = HashMap::new();
        for stack in &stacks {
            let names = stack
                .iter()
                .map(|ip| super::sampler::symbolize(&modules, *ip))
                .collect::<Vec<_>>();
            *counts.entry(names).or_default() += 1;
        }
        let mut rows: Vec<_> = counts.into_iter().collect();
        rows.sort_by_key(|row| std::cmp::Reverse(row.1));
        eprintln!(
            "large invalidations: {} in {} distinct stacks",
            stacks.len(),
            rows.len()
        );
        for (stack, count) in rows.iter().take(6) {
            eprintln!("  {count} times:");
            for frame in stack.iter().take(28) {
                eprintln!("      {frame}");
            }
        }
    }
}
