//! The update icon beside the window buttons, its popup, and the daily look for a newer version.
//!
//! `impro_update` does the work on a thread of its own; this puts it into the window. The daily look
//! needs no timer that runs while impro is idle: it comes shortly after the start, and on later days
//! when the person comes back to the window.
use crate::{launch, MainWindow};
use gtk::prelude::*;
use impro_chrome::Command;
use impro_core::{identity, platform, settings};
use impro_settings_ui::writer;
use impro_update::{news_of, Memory, Remembered, Setup, Step, UpdatePanel, Updater};
use std::{
    cell::{Cell, OnceCell},
    rc::Rc,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// The setting for the daily look.
pub const SETTING: &str = "update_check";
/// The first look waits until impro is up and the person has begun.
const AFTER_START: Duration = Duration::from_secs(5);

/// Calls back on GTK's thread from any other.
pub type Changed = Box<dyn Fn() + Send + Sync>;

/// The updater of a window, with its popup.
pub(crate) struct Updates {
    updater: Rc<Updater>,
    /// Made when it is first opened.
    panel: OnceCell<UpdatePanel>,
    /// The popup was closed over a download that went on: its end is news.
    awaited: Cell<bool>,
    /// The start is over.
    settled: Cell<bool>,
}

/// `state.json` and `settings.json`, as other windows left them.
struct Files;

impl Memory for Files {
    fn load(&self) -> Remembered {
        launch::load_updates()
    }
    fn save(&self, remembered: &Remembered) {
        launch::save_updates(remembered);
    }
    fn daily(&self) -> bool {
        // A change of this window's own may still be on its way to the file.
        writer::unsaved_value(&settings::settings_path(), SETTING)
            .or_else(|| settings::load().remove(SETTING))
            .and_then(|value| value.as_bool())
            .unwrap_or(true)
    }
}

/// Give the window an updater that asks GitHub. Tests and QA runs do without: they never use the
/// network, and their bar has no update icon.
pub fn install(window: &MainWindow) {
    install_with(window, |changed| Setup {
        network: Box::new(impro_update::platform::WebNetwork::default()),
        launch: impro_update::platform::launcher(),
        now: Box::new(|| {
            let since = SystemTime::now().duration_since(UNIX_EPOCH);
            since.map_or(0, |time| time.as_millis() as i64)
        }),
        folder: platform::cache_root()
            .join(identity::CONFIG_DIR)
            .join("updates"),
        version: running_version(),
        memory: Box::new(Files),
        remembered: launch::updates(),
        changed,
    });
    let weak = window.weak();
    glib::timeout_add_local_once(AFTER_START, move || {
        if let Some(window) = weak.upgrade().map(MainWindow) {
            window.start_looking();
        }
    });
}

fn running_version() -> String {
    std::env::var(identity::UPDATE_VERSION_ENV)
        .ok()
        .filter(|_| cfg!(debug_assertions))
        .unwrap_or_else(|| identity::VERSION.to_owned())
}

/// Give the window the updater that `setup` describes; it gets what the updater calls when
/// something changes. Nothing is asked before [`MainWindow::start_looking`].
pub fn install_with(window: &MainWindow, setup: impl FnOnce(Changed) -> Setup) {
    let updater = Rc::new(Updater::new(setup(notifier(window))));
    window.titlebar.show_update(updater.offered().as_deref());
    *window.updates.borrow_mut() = Some(Rc::new(Updates {
        updater,
        panel: OnceCell::new(),
        awaited: Cell::new(false),
        settled: Cell::new(false),
    }));
    let toggle = window.callback(|w| {
        if !w.overlay.hide_popup() {
            w.open_updates(false);
        }
    });
    window
        .titlebar
        .update_button()
        .connect_clicked(move |_| toggle());
    let closed = window.callback(|w| {
        w.titlebar.set_update_open(false);
        if let (Some(updates), Some(panel)) = (w.updates(), w.update_panel()) {
            updates.awaited.set(panel.shows_download());
        }
    });
    window.overlay.connect_popup_hidden(closed);
    window.commands.borrow_mut().push(Command::new(
        "Updates: Check for updates",
        window.callback(|w| w.open_updates(true)),
        vec![],
    ));
    let weak = window.weak();
    window.window.connect_focus_in_event(move |_, _| {
        if let Some(window) = weak.upgrade().map(MainWindow) {
            window.look_for_updates();
        }
        glib::Propagation::Proceed
    });
}

/// Tells the window, on GTK's thread, that something about its updater changed. A download changes
/// with every few kilobytes: what the window has not seen yet is told only once.
#[allow(deprecated)]
fn notifier(window: &MainWindow) -> Changed {
    let (tell, changes) = glib::MainContext::channel(glib::Priority::DEFAULT);
    let told = Arc::new(AtomicBool::new(false));
    let weak = window.weak();
    let seen = told.clone();
    changes.attach(None, move |()| {
        seen.store(false, Ordering::SeqCst);
        match weak.upgrade().map(MainWindow) {
            Some(window) if !window.closed.get() => {
                window.updates_changed();
                glib::ControlFlow::Continue
            }
            _ => glib::ControlFlow::Break,
        }
    });
    let tell = Mutex::new(tell);
    Box::new(move || {
        if !told.swap(true, Ordering::SeqCst) {
            let _ = tell.lock().unwrap_or_else(|e| e.into_inner()).send(());
        }
    })
}

impl MainWindow {
    fn updates(&self) -> Option<Rc<Updates>> {
        self.updates.borrow().clone()
    }

    /// The popup of the update icon, once it was opened.
    pub fn update_panel(&self) -> Option<UpdatePanel> {
        self.updates()?.panel.get().cloned()
    }

    /// The start is over: take the day's look for a newer version, if it is due.
    pub fn start_looking(&self) {
        if let Some(updates) = self.updates() {
            updates.settled.set(true);
            self.look_for_updates();
        }
    }

    /// The day's look for a newer version, if it is switched on and due.
    pub(crate) fn look_for_updates(&self) {
        let wanted = self.values.borrow().get(SETTING).and_then(|v| v.as_bool()) != Some(false);
        if let Some(updates) = self.updates().filter(|u| wanted && u.settled.get()) {
            updates.updater.check_if_due();
        }
    }

    /// Open the popup under the update icon. It looks for a newer version unless one is known.
    /// `keyboard` gives it the keyboard, for someone who did not come with the pointer.
    pub fn open_updates(&self, keyboard: bool) {
        let Some(updates) = self.updates() else {
            return;
        };
        let panel = updates
            .panel
            .get_or_init(|| self.make_update_panel(&updates));
        panel.prepare();
        self.overlay
            .show_popup(panel.widget(), &self.titlebar.update_button());
        self.titlebar.set_update_open(true);
        updates.awaited.set(false);
        if keyboard {
            panel.grab_focus();
        }
    }

    fn make_update_panel(&self, updates: &Updates) -> UpdatePanel {
        let weak = self.weak();
        let panel = UpdatePanel::new(updates.updater.clone(), move || {
            weak.upgrade()
                .map_or(0, |w| crate::win::native_handle(w.window.upcast_ref()))
        });
        panel.connect_close(self.callback(|w| {
            w.overlay.hide_popup();
        }));
        panel
    }

    fn updates_changed(&self) {
        let Some(updates) = self.updates() else {
            return;
        };
        let offered = updates.updater.offered();
        self.titlebar.show_update(offered.as_deref());
        if let Some(panel) = updates.panel.get() {
            panel.refresh();
        }
        let step = updates.updater.step();
        if updates.awaited.get() && !matches!(step, Step::Downloading { .. }) {
            updates.awaited.set(false);
            if let Some(news) = news_of(&step) {
                let level = match step {
                    Step::Failed(_) => "warning",
                    _ => "info",
                };
                self.notify(
                    &format!("{news}: click the update icon in the top bar."),
                    level,
                );
            }
        }
    }

    /// The window closes. Whatever the updater is doing ends here.
    pub(crate) fn stop_updates(&self) {
        self.overlay.hide_popup();
        let updates = self.updates.borrow_mut().take();
        drop(updates);
    }
}
