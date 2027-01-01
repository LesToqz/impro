//! Application lifecycle and a first-paint PNG helper reused by later window tasks.
use crate::{
    launch::{Launch, RootSource},
    MainWindow,
};
use gtk::prelude::*;
use impro_core::identity;
use std::{
    cell::{Cell, RefCell},
    path::{Path, PathBuf},
    rc::Rc,
    time::Instant,
};
pub fn run(launch: Launch, started: Instant) -> glib::ExitCode {
    impro_ui::icons::init();
    // The welcome page's CSS joins the theme build, which happens when the window is made.
    crate::welcome::init();
    crate::launch::seed(launch.state.clone());
    // Read preferences before GTK starts dispatching UI events; no startup file IO in callbacks.
    let preferences = crate::preferences::load_values();
    let theme = preferences.get("theme").and_then(|v| v.as_str());
    let dark = impro_core::themes::get_theme(theme).dark;
    let preselected = impro_ui::style::preselect_dark_variant(dark);
    timing("preferences", started);
    let qa_path = std::env::var_os(identity::QA_SCREENSHOT_ENV).map(PathBuf::from);
    // Files without a folder go to the window that is open, if there is one.
    let files_only = launch.source == RootSource::FileParent && qa_path.is_none();
    if files_only && crate::win::hand_over(&launch.files) {
        return glib::ExitCode::SUCCESS;
    }
    // Windows is deployed without a session bus. NON_UNIQUE disables bus-name ownership and
    // remote activation, and `win::hand_over` stands in for them. On Linux a plain `impro`
    // focuses the running window and files open in it, but a folder gets its own process.
    let flags = if cfg!(windows) || qa_path.is_some() || launch.has_paths && !files_only {
        gio::ApplicationFlags::NON_UNIQUE
    } else {
        gio::ApplicationFlags::HANDLES_OPEN
    };
    timing("application-new", started);
    let app = gtk::Application::new(Some(identity::APP_ID), flags);
    timing("application", started);
    app.connect_startup(move |_| {
        impro_ui::style::gtk_started(preselected);
        timing("gtk-startup", started);
    });
    // Split "application" .. "gtk-startup": registering the application is where
    // GLib/GIO set up the platform backend. Timing runs only; a failure here
    // is left to run_with_args to report as before.
    if timing_enabled() {
        let _ = app.register(gio::Cancellable::NONE);
        timing("application-register", started);
    }
    if files_only && !flags.contains(gio::ApplicationFlags::NON_UNIQUE) {
        // The activation that `run_with_args` sends after this brings the other window forward.
        let registered = app.register(gio::Cancellable::NONE).is_ok();
        if registered && app.is_remote() {
            let files: Vec<_> = launch.files.iter().map(gio::File::for_path).collect();
            app.open(&files, "");
        }
    }
    app.connect_open(|app, files, _| {
        let files = files.iter().filter_map(|file| file.path()).collect();
        if let Some(window) = app.active_window() {
            OPEN_IN.with(|open| {
                if let Some(take) = open.borrow().as_ref() {
                    take(files);
                }
            });
            window.present();
        }
    });
    let failed = Rc::new(Cell::new(false));
    let preferences = Rc::new(RefCell::new(preferences));
    let activation_failed = failed.clone();
    let screenshot_failed = failed.clone();
    app.connect_activate(move |app| {
        if activation_failed.get() {
            app.quit();
            return;
        }
        if let Some(window) = app.active_window() {
            window.present();
            return;
        }
        timing("activate", started);
        // Files named on the command line are a visit: they do not become what is open here.
        let named = !launch.files.is_empty();
        let keep = qa_path.is_none();
        let session = (keep && !named).then(|| launch.state.session(&launch.root));
        let session = session.flatten();
        let owner = MainWindow::with_workplace(
            app,
            &launch.root,
            preferences.borrow().clone(),
            launch.state.frame.filter(|_| keep),
            session.as_ref(),
        );
        timing("window-shell", started);
        crate::welcome::install(&owner);
        if qa_path.is_none() {
            crate::updates::install(&owner);
            owner.keep_workplace(!named);
            take_files(&owner);
        }
        timing("window-built", started);
        let window = &owner.window;
        let state = preferences.clone();
        let keep = RefCell::new(Some(owner.clone()));
        window.connect_destroy(move |_| {
            if let Some(owner) = keep.borrow_mut().take() {
                *state.borrow_mut() = owner.values();
            }
        });
        if let Some(path) = qa_path.as_ref() {
            let weak = owner.weak();
            install_screenshot_helper_when(
                window,
                path.clone(),
                started,
                screenshot_failed.clone(),
                move || {
                    weak.upgrade()
                        .is_some_and(|owner| MainWindow(owner).layout_ready())
                },
            );
        }
        crate::app_icon::install_after_first_paint(window);
        window.show_all();
        timing("shown", started);
        window.present();
        timing("presented", started);
        if timing_enabled() {
            trace_frames(window, started);
            if std::env::var_os("IMPRO_QA_DRAW_PROFILE").is_some() {
                profile_draws(window.upcast_ref());
            }
        }
        crate::launch::start_background(launch.record_target());
        match &session {
            Some(session) => owner.restore_files(session),
            None => open_startup_files(&owner.editor, launch.files.clone()),
        }
    });
    let exit = app.run_with_args::<&str>(&[]);
    crate::launch::flush();
    if failed.get() {
        glib::ExitCode::FAILURE
    } else {
        exit
    }
}
type TakeFiles = dyn Fn(Vec<PathBuf>) -> bool;
thread_local! {
    /// Opens the files of another start in the window of this one.
    static OPEN_IN: RefCell<Option<Box<TakeFiles>>> = const { RefCell::new(None) };
}
/// Files that impro is started with from now on open in this window.
fn take_files(owner: &MainWindow) {
    let weak = owner.weak();
    let take = move |files: Vec<PathBuf>| {
        let Some(owner) = weak.upgrade().map(MainWindow) else {
            return false;
        };
        if owner.closed.get() || owner.quitting.get() {
            return false;
        }
        // The other impro waits for the answer, not for the files.
        let weak = owner.weak();
        glib::idle_add_local_once(move || {
            if let Some(owner) = weak.upgrade().map(MainWindow) {
                owner.restore_terminal_fullscreen();
                open_startup_files(&owner.editor, files);
            }
        });
        true
    };
    crate::win::accept_files(owner.window.upcast_ref(), take.clone());
    OPEN_IN.with(|open| *open.borrow_mut() = Some(Box::new(take)));
}
/// Open the files named on the command line once the window exists. Loads are chained so
/// the tabs appear in argument order, and the first file ends up selected.
pub fn open_startup_files(editor: &impro_editor::EditorPanel, files: Vec<PathBuf>) {
    if let Some(first) = files.first().cloned() {
        open_files(editor, files, first, || {});
    }
}
/// Open files one after the other, so that the tabs keep this order, and end at `front`.
pub(crate) fn open_files(
    editor: &impro_editor::EditorPanel,
    files: Vec<PathBuf>,
    front: PathBuf,
    done: impl FnOnce() + 'static,
) {
    fn step(
        editor: impro_editor::EditorPanel,
        mut files: std::vec::IntoIter<PathBuf>,
        front: PathBuf,
        done: Box<dyn FnOnce()>,
    ) {
        match files.next() {
            Some(path) => {
                let again = editor.clone();
                editor.open_file_with(path, move |_| step(again, files, front, done));
            }
            None => {
                if editor.tab_for_path(&front).is_some() {
                    editor.open_file(front);
                }
                done();
            }
        }
    }
    step(editor.clone(), files.into_iter(), front, Box::new(done));
}

/// Attach before show_all(). Captures the first completed paint, with no fixed sleep/timer.
/// Later window implementations can reuse this directly.
pub fn install_screenshot_helper(
    window: &gtk::ApplicationWindow,
    path: PathBuf,
    started: Instant,
    failed: Rc<Cell<bool>>,
) {
    install_screenshot_helper_when(window, path, started, failed, || true);
}

fn install_screenshot_helper_when(
    window: &gtk::ApplicationWindow,
    path: PathBuf,
    started: Instant,
    failed: Rc<Cell<bool>>,
    ready: impl Fn() -> bool + 'static,
) {
    let armed = Rc::new(Cell::new(false));
    // map/after-paint can occur before GtkWidget has drawn its first contents.
    // Queue one idle from draw: GDK has ended its paint buffer before it executes.
    window.connect_draw(move |window, _| {
        if !ready() || armed.replace(true) {
            return glib::Propagation::Proceed;
        }
        timing("draw", started);
        let weak = window.downgrade();
        let path = path.clone();
        let failed = failed.clone();
        glib::idle_add_local_once(move || {
            let Some(window) = weak.upgrade() else {
                return;
            };
            window.display().sync();
            let elapsed = started.elapsed();
            // Read before the capture, which renders the window once more.
            let (process_cpu, main_cpu) = (
                impro_core::perf::process_cpu(),
                impro_core::perf::thread_cpu(),
            );
            if let Err(error) = capture_window(&window, &path) {
                eprintln!("impro: screenshot failed: {error}");
                failed.set(true);
            }
            if std::env::var_os(identity::QA_TIMING_ENV).is_some() {
                println!("first-paint-ms={:.3}", elapsed.as_secs_f64() * 1000.0);
                // Whole process (GIO's start-up threads included) and the GTK thread alone.
                println!(
                    "first-paint-cpu-ms={:.3}",
                    impro_core::perf::ms(process_cpu)
                );
                println!(
                    "first-paint-main-cpu-ms={:.3}",
                    impro_core::perf::ms(main_cpu)
                );
            }
            if let Some(app) = window.application() {
                app.quit();
            }
        });
        glib::Propagation::Proceed
    });
}

pub fn capture_window(window: &impl IsA<gtk::Widget>, path: &Path) -> Result<(), String> {
    let window = window.as_ref();
    // The Windows GDK backend returns a blank buffer from GdkWindow::pixbuf, so
    // render the widget tree offscreen. An unallocated top level keeps the old path.
    #[cfg(windows)]
    {
        if std::env::var_os(identity::QA_TIMING_ENV).is_some() {
            eprintln!(
                "impro: capture: mapped={} allocated={}x{} scale={}",
                window.is_mapped(),
                window.allocated_width(),
                window.allocated_height(),
                window.scale_factor()
            );
        }
        if window.is_mapped() && window.allocated_width() > 1 && window.allocated_height() > 1 {
            return capture_offscreen(window, path);
        }
    }
    let native = window.window().ok_or("window has no native surface")?;
    let pixbuf = native
        .pixbuf(0, 0, window.allocated_width(), window.allocated_height())
        .ok_or("cannot read the window surface")?;
    pixbuf.savev(path, "png", &[]).map_err(|e| e.to_string())
}

#[cfg(windows)]
fn capture_offscreen(window: &gtk::Widget, path: &Path) -> Result<(), String> {
    // GTK draws nothing while something waits for its place.
    if let Some(window) = window.downcast_ref::<gtk::Container>() {
        window.check_resize();
    }
    let scale = window.scale_factor().max(1);
    let (w, h) = (window.allocated_width(), window.allocated_height());
    let (pw, ph) = (w * scale, h * scale);
    let surface = gtk::cairo::ImageSurface::create(gtk::cairo::Format::ARgb32, pw, ph)
        .map_err(|e| e.to_string())?;
    surface.set_device_scale(f64::from(scale), f64::from(scale));
    {
        let cr = gtk::cairo::Context::new(&surface).map_err(|e| e.to_string())?;
        window.draw(&cr);
    }
    surface.flush();
    let pixbuf = gdk::pixbuf_get_from_surface(&surface, 0, 0, pw, ph)
        .ok_or("cannot convert the surface to a pixbuf")?;
    pixbuf.savev(path, "png", &[]).map_err(|e| e.to_string())
}

/// QA timing: when each of the first frames starts, finishes layout and finishes painting,
/// and how long the toplevel's draw handler ran.
fn trace_frames(window: &gtk::ApplicationWindow, started: Instant) {
    let Some(clock) = window.frame_clock() else {
        return;
    };
    let frame = Rc::new(Cell::new(0u32));
    let count = frame.clone();
    clock.connect_before_paint(move |_| {
        count.set(count.get() + 1);
        if count.get() <= 8 {
            timing(&format!("frame{}-start", count.get()), started);
        }
    });
    for (phase, signal) in [("layout", "layout"), ("painted", "paint")] {
        let count = frame.clone();
        clock.connect_local(signal, false, move |_| {
            if count.get() <= 8 {
                timing(&format!("frame{}-{phase}", count.get()), started);
            }
            None
        });
    }
    let drawing = Rc::new(Cell::new(None::<Instant>));
    let (begin, count) = (drawing.clone(), frame.clone());
    window.connect_draw(move |_, _| {
        if count.get() <= 8 {
            begin.set(Some(Instant::now()));
        }
        glib::Propagation::Proceed
    });
    window.connect_local("draw", true, move |_| {
        if let Some(begin) = drawing.take() {
            println!(
                "app-frame{}-draw-took-ms={:.3}",
                frame.get(),
                begin.elapsed().as_secs_f64() * 1000.0
            );
        }
        Some(false.to_value())
    });
}

/// QA profiling: inclusive draw time of every widget in the tree during the first two
/// toplevel draws, printed as the 40 slowest with their depth, type, name and classes.
fn profile_draws(root: &gtk::Widget) {
    type Times = Rc<RefCell<Vec<(usize, String, f64, Option<Instant>)>>>;
    fn walk(widget: &gtk::Widget, depth: usize, times: &Times) {
        let index = times.borrow().len();
        let classes = widget
            .style_context()
            .list_classes()
            .iter()
            .map(|c| c.to_string())
            .collect::<Vec<_>>()
            .join(".");
        let label = format!(
            "{}#{}.{}",
            widget.type_().name(),
            widget.widget_name(),
            classes
        );
        times.borrow_mut().push((depth, label, 0.0, None));
        let begin = times.clone();
        widget.connect_draw(move |_, _| {
            begin.borrow_mut()[index].3 = Some(Instant::now());
            glib::Propagation::Proceed
        });
        let end = times.clone();
        widget.connect_local("draw", true, move |_| {
            let mut times = end.borrow_mut();
            if let Some(at) = times[index].3.take() {
                times[index].2 += at.elapsed().as_secs_f64() * 1000.0;
            }
            Some(false.to_value())
        });
        if let Some(container) = widget.downcast_ref::<gtk::Container>() {
            container.forall(|child| walk(child, depth + 1, times));
        }
    }
    let times: Times = Rc::new(RefCell::new(Vec::new()));
    walk(root, 0, &times);
    let draws = Rc::new(Cell::new(0));
    root.connect_local("draw", true, move |_| {
        draws.set(draws.get() + 1);
        if draws.get() == 2 {
            let mut rows = times.borrow().clone();
            rows.sort_by(|a, b| b.2.total_cmp(&a.2));
            for (depth, label, ms, _) in rows.iter().take(40) {
                println!("draw-profile depth={depth} ms={ms:.2} {label}");
            }
        }
        Some(false.to_value())
    });
}

fn timing_enabled() -> bool {
    std::env::var_os("IMPRO_QA_TIMING").is_some()
}

fn timing(phase: &str, started: Instant) {
    let elapsed = started.elapsed().as_secs_f64() * 1000.0;
    if std::env::var_os("IMPRO_QA_TIMING").is_some() {
        println!("app-{phase}-ms={elapsed:.3}");
    } else if std::env::var_os("IMPRO_QA_TRACE").is_some() {
        eprintln!("app-{phase}-ms={elapsed:.3}");
    }
}
