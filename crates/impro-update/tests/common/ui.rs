//! GTK's thread for the tests of the popup.
use gtk::prelude::*;
use std::{
    sync::{mpsc, OnceLock},
    time::{Duration, Instant},
};

pub fn run(f: impl FnOnce() + Send + 'static) {
    type Job = Box<dyn FnOnce() + Send>;
    static GTK: OnceLock<mpsc::Sender<Job>> = OnceLock::new();
    let worker = GTK.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<Job>();
        std::thread::spawn(move || {
            // Geometry assertions are written for 100 percent; keep the Windows display scale out.
            std::env::set_var("IMPRO_UI_SCALE", "1");
            gtk::init().expect("a display");
            impro_ui::init();
            impro_update::init();
            impro_ui::apply_style(Some(impro_core::themes::get_theme(None))).unwrap();
            while let Ok(job) = rx.recv() {
                job();
            }
        });
        tx
    });
    let (tx, rx) = mpsc::channel();
    worker
        .send(Box::new(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
            tx.send(result).unwrap();
        }))
        .unwrap();
    if let Err(error) = rx.recv().unwrap() {
        std::panic::resume_unwind(error);
    }
}

pub fn pump(milliseconds: u64) {
    let end = Instant::now() + Duration::from_millis(milliseconds);
    loop {
        while gtk::events_pending() {
            gtk::main_iteration_do(false);
        }
        if Instant::now() >= end {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

pub fn has_class(widget: &impl IsA<gtk::Widget>, class: &str) -> bool {
    widget.style_context().has_class(class)
}
