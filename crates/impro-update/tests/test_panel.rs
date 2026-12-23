//! The popup over an updater without a network: what it shows at each step, and what its buttons do.
mod common;
use common::{ui::*, *};
use gtk::{atk::prelude::*, prelude::*};
use impro_update::{news_of, Launch, Network, Step, UpdatePanel, Updater, RELEASE_PAGE, WIDTH};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::atomic::Ordering::SeqCst,
};

struct Popup {
    rig: Rig,
    updater: Rc<Updater>,
    panel: UpdatePanel,
    window: gtk::Window,
    pages: Rc<RefCell<Vec<String>>>,
    closed: Rc<Cell<u32>>,
}

impl Popup {
    /// Someone runs `version` and opens the popup; 1.0.1 is the newest release.
    fn new(version: &str) -> Self {
        Self::with(Rig::running(version), version, true)
    }
    fn with(rig: Rig, version: &str, installs: bool) -> Self {
        let mut setup = rig.setup(version);
        if !installs {
            setup.launch = None;
        }
        let updater = Rc::new(Updater::new(setup));
        let panel = UpdatePanel::new(updater.clone(), || 7);
        let pages: Rc<RefCell<Vec<String>>> = Rc::default();
        let opened = pages.clone();
        panel.set_page_opener(move |url| {
            opened.borrow_mut().push(url.to_owned());
            true
        });
        let closed = Rc::new(Cell::new(0));
        let count = closed.clone();
        panel.connect_close(move || count.set(count.get() + 1));
        let window = gtk::Window::new(gtk::WindowType::Toplevel);
        let place = gtk::Box::new(gtk::Orientation::Vertical, 0);
        place.set_halign(gtk::Align::Start);
        place.set_valign(gtk::Align::Start);
        place.add(panel.widget());
        window.add(&place);
        window.set_default_size(500, 400);
        window.show_all();
        pump(30);
        Self {
            rig,
            updater,
            panel,
            window,
            pages,
            closed,
        }
    }
    /// Do something that makes the updater ask GitHub, and look at the popup before the answer.
    fn while_asking(&self, begin: impl FnOnce(), look: impl FnOnce()) {
        self.rig.network.stall(Some(API));
        begin();
        self.panel.refresh();
        self.rig.network.wait_until_stalled();
        look();
        self.rig.network.stall(None);
        self.rig.network.cancel(); // of the connection: the answer was there
        self.settle();
    }
    /// The updater has done what it was asked, and the popup was told.
    fn settle(&self) {
        self.updater.finish();
        self.panel.refresh();
        pump(20);
    }
    fn open(&self) {
        self.panel.prepare();
        self.settle();
    }
    fn click(&self) {
        self.panel.action_button().clicked();
    }
    fn heading(&self) -> String {
        self.panel.heading().text().into()
    }
    fn text(&self) -> String {
        self.panel.text().text().into()
    }
    fn button(&self) -> String {
        self.panel.action_button().label().unwrap().into()
    }
}
impl Drop for Popup {
    fn drop(&mut self) {
        unsafe { self.window.destroy() };
        pump(5);
    }
}

/// The colour a widget has now, in the state it is in.
fn painted(widget: &impl IsA<gtk::Widget>) -> gtk::gdk::RGBA {
    widget.style_context().color(widget.state_flags())
}

#[test]
fn test_opening_looks_for_a_newer_version_and_says_there_is_none() {
    run(|| {
        let p = Popup::new("1.0.1");
        let checking = || {
            assert_eq!(p.heading(), "Checking for updates");
            assert!(!p.panel.action_button().is_sensitive());
            assert!(!p.panel.version().is_visible());
        };
        p.while_asking(|| p.panel.prepare(), checking);
        assert_eq!(p.heading(), "You're up to date");
        assert_eq!(p.text(), "No new updates found.");
        assert_eq!(p.panel.version().text(), "Version 1.0.1");
        assert!(p.panel.version().is_visible());
        assert!(!p.panel.progress().is_visible());
        assert_eq!(p.button(), "Try again");
        assert!(p.panel.action_button().is_sensitive());
        assert_eq!(p.rig.network.asked(), [API]);
        p.while_asking(|| p.click(), checking);
        assert_eq!(p.heading(), "You're up to date");
        assert_eq!(p.rig.network.asked(), [API]);
    });
}

#[test]
fn test_known_version_is_offered_without_asking_again() {
    run(|| {
        let rig = Rig::new();
        rig.check();
        rig.network.asked();
        let p = Popup::with(rig, "1.0.0", true);
        p.open();
        assert_eq!(p.heading(), "impro 1.0.1 is available");
        assert_eq!(p.button(), "Update now");
        assert!(has_class(&p.panel.action_button(), "impro-update-action"));
        assert!(p.rig.network.asked().is_empty());
        assert!(p.rig.files().is_empty());
    });
}

#[test]
fn test_update_goes_from_the_offer_to_the_installed_version() {
    run(|| {
        let p = Popup::new("1.0.0");
        p.open();
        p.rig.network.stall(Some(STORE));
        p.click(); // Update now
        assert_eq!(p.heading(), "Downloading impro 1.0.1");
        p.rig.network.wait_until_stalled();
        p.panel.refresh();
        assert!(p.panel.progress().is_visible());
        assert_eq!(p.panel.progress().fraction(), 1.0);
        assert_eq!(p.text(), "0.1 of 0.1 MB");
        assert_eq!(p.button(), "Cancel");
        assert!(!has_class(&p.panel.action_button(), "impro-update-action"));
        let (action, news) = (p.panel.action_button(), p.panel.news_button());
        assert_eq!(
            painted(&action),
            painted(&news),
            "Cancel does not stand out"
        );
        // The second half of a double-click on "Update now" does not cancel.
        p.click();
        assert!(matches!(p.updater.step(), Step::Downloading { .. }));
        assert!(p.panel.shows_download());
        p.rig.network.stall(None);
        p.rig.network.cancel();
        p.settle();
        assert!(!p.panel.shows_download());
        assert_eq!(p.heading(), "impro 1.0.1 is ready to install");
        assert!(p.text().contains("Save your files first"));
        assert!(!p.panel.progress().is_visible());
        assert_eq!(p.rig.launches(), 0);
        // The installer opens in front of the window.
        p.rig.installer.stays.store(true, SeqCst);
        p.click(); // Start installer
        wait_for(&p.updater, |step| matches!(step, Step::Started { .. }));
        p.panel.refresh();
        assert_eq!(p.heading(), "The installer is open");
        assert!(!p.panel.action_button().is_sensitive());
        assert_eq!(p.rig.installer.launched.lock().unwrap()[0].1, 7);
        // It is closed too early, and started again.
        *p.rig.installer.ends.lock().unwrap() = Launch::Closed;
        p.rig.installer.stays.store(false, SeqCst);
        p.settle();
        assert!(p.text().contains("closed before it was done"));
        assert!(has_class(&p.panel.text(), "impro-update-problem"));
        *p.rig.installer.ends.lock().unwrap() = Launch::Done;
        p.click();
        p.settle();
        assert_eq!(p.heading(), "impro 1.0.1 is installed");
        assert!(!has_class(&p.panel.text(), "impro-update-problem"));
        assert_eq!((p.button().as_str(), p.closed.get()), ("Close", 0));
        p.click();
        assert_eq!(p.closed.get(), 1);
    });
}

#[test]
fn test_download_can_be_cancelled_and_goes_back_to_the_offer() {
    run(|| {
        let p = Popup::new("1.0.0");
        p.open();
        p.rig.network.stall(Some(STORE));
        p.click();
        p.rig.network.wait_until_stalled();
        pump(550); // longer than a double-click takes
        p.click();
        p.settle();
        assert_eq!(p.heading(), "impro 1.0.1 is available");
        assert!(p.rig.files().is_empty());
    });
}

#[test]
fn test_problems_stand_out_and_can_be_tried_again() {
    run(|| {
        let p = Popup::new("1.0.0");
        p.rig.network.unplug(API);
        p.open();
        assert_eq!(p.heading(), "Could not check for updates");
        assert!(p.text().starts_with("GitHub did not answer."));
        assert!(has_class(&p.panel.text(), "impro-update-problem"));
        let ui = impro_ui::current_theme().unwrap().ui.clone();
        assert_eq!(
            painted(&p.panel.text()),
            gtk::gdk::RGBA::parse(&ui["warning"]).unwrap()
        );
        p.rig.network.publish(&release("1.0.1"));
        p.click(); // Try again
        p.settle();
        assert_eq!(p.heading(), "impro 1.0.1 is available");
        assert!(!has_class(&p.panel.text(), "impro-update-problem"));
        assert_eq!(painted(&p.panel.text()), painted(&p.panel.heading()));
        p.rig.network.unplug(STORE);
        p.click();
        p.settle();
        assert_eq!(p.heading(), "impro was not updated");
        assert_eq!(p.button(), "Try again");
        p.rig.network.page(STORE, Page::new(200, installer()));
        p.click();
        p.settle();
        assert_eq!(p.heading(), "impro 1.0.1 is ready to install");
    });
}

#[test]
fn test_popup_closes_when_its_offer_is_taken_back() {
    run(|| {
        let p = Popup::new("1.0.0");
        p.open();
        assert_eq!(p.closed.get(), 0);
        p.rig.network.publish(&release("1.0.0"));
        p.updater.check_if_due(); // the day's look
        p.settle();
        assert_eq!(p.closed.get(), 1);
        // Opened again, it looks for itself.
        p.open();
        assert_eq!(p.heading(), "You're up to date");
    });
}

#[test]
fn test_whats_new_opens_the_releases_page() {
    run(|| {
        let p = Popup::new("1.0.0");
        p.open();
        p.panel.news_button().clicked();
        assert_eq!(*p.pages.borrow(), [RELEASE_PAGE]);
        assert_eq!(p.closed.get(), 0);
        p.panel.close_button().clicked();
        assert_eq!(p.closed.get(), 1);
        // Where impro cannot install an update, that page is the way to it.
        let p = Popup::with(Rig::new(), "1.0.0", false);
        p.open();
        assert!(!p.panel.news_button().is_visible());
        assert_eq!(p.button(), "Open release page");
        p.click();
        assert_eq!(*p.pages.borrow(), [RELEASE_PAGE]);
        assert_eq!(p.updater.step(), Step::Idle);
        p.rig.network.publish(&release("1.0.0"));
        p.updater.check_now();
        p.settle();
        assert_eq!(p.button(), "Try again");
        assert!(p.panel.news_button().is_visible());
    });
}

#[test]
fn test_page_that_does_not_open_is_named() {
    run(|| {
        let p = Popup::new("1.0.1");
        p.open();
        p.panel.set_page_opener(|_| false);
        p.panel.news_button().clicked();
        assert!(p.text().contains("could not be opened"));
        assert!(p.text().ends_with(RELEASE_PAGE));
        assert!(has_class(&p.panel.text(), "impro-update-problem"));
        // It is not there any more when the popup is opened again.
        p.open();
        assert_eq!(p.text(), "No new updates found.");
        assert!(!has_class(&p.panel.text(), "impro-update-problem"));
    });
}

#[test]
fn test_popup_keeps_its_size_and_every_text_fits() {
    run(|| {
        let p = Popup::new("1.0.0-rc2");
        let size = || {
            pump(20);
            let widget = p.panel.widget();
            let text = p.panel.text();
            let (_, y) = text.translate_coordinates(widget, 0, 0).unwrap();
            let buttons = p.panel.action_button();
            let (_, below) = buttons.translate_coordinates(widget, 0, 0).unwrap();
            assert!(!text.layout().unwrap().is_ellipsized());
            assert!(y + text.allocated_height() < below, "{}", p.text());
            (widget.allocated_width(), widget.allocated_height())
        };
        p.open();
        let offer = size();
        assert_eq!(offer.0, WIDTH);
        let mut sizes = vec![offer];
        p.rig.network.stall(Some(STORE));
        p.click();
        p.rig.network.wait_until_stalled();
        p.panel.refresh();
        sizes.push(size());
        p.updater.cancel_download();
        // The longest texts there are, and a folder in the middle of one.
        for step in ["not the file GitHub", "could not be saved"] {
            p.rig.network.stall(None);
            if step.starts_with("not") {
                let mut other = installer();
                other[0] ^= 1;
                p.rig.network.page(STORE, Page::new(200, other));
            } else {
                std::fs::remove_dir_all(p.rig.downloads()).unwrap();
                std::fs::write(p.rig.downloads(), "in the way").unwrap();
            }
            p.settle();
            p.click();
            p.settle();
            assert!(p.text().contains(step), "{}", p.text());
            sizes.push(size());
        }
        p.rig.network.publish(&release("1.0.0-rc2"));
        p.updater.check_now();
        p.settle();
        assert_eq!(p.heading(), "You're up to date");
        sizes.push(size());
        // The one with a long path may need another line; nothing else moves.
        sizes.remove(3);
        assert!(sizes.iter().all(|size| *size == offer), "{sizes:?}");
    });
}

#[test]
fn test_keyboard_reaches_the_buttons_and_is_never_lost() {
    run(|| {
        let p = Popup::new("1.0.0");
        p.open();
        p.panel.grab_focus();
        assert!(p.panel.action_button().is_focus());
        p.rig.network.publish(&release("1.0.0"));
        let accessible = p.panel.widget().accessible().unwrap();
        // The button has nothing to do meanwhile.
        p.while_asking(
            || p.updater.check_now(),
            || {
                assert!(!p.panel.action_button().is_sensitive());
                assert!(p.panel.news_button().is_focus());
                assert_eq!(accessible.name().as_deref(), Some("Checking for updates"));
            },
        );
        assert_eq!(accessible.name().as_deref(), Some("You're up to date"));
        assert_eq!(
            accessible.description().as_deref(),
            Some("No new updates found. Version 1.0.0")
        );
    });
}

#[test]
fn test_ends_of_a_download_are_news() {
    let version = || "1.0.1".to_owned();
    assert_eq!(
        news_of(&ready("1.0.1", false)).as_deref(),
        Some("impro 1.0.1 is ready to install")
    );
    assert_eq!(
        news_of(&Step::Failed("Cut off.".into())).as_deref(),
        Some("impro was not updated")
    );
    for step in [
        Step::Idle, // cancelled
        Step::Checking,
        Step::Installed { version: version() },
    ] {
        assert_eq!(news_of(&step), None);
    }
}

#[test]
fn test_stylesheet_is_valid_in_every_theme() {
    run(|| {
        for theme in impro_core::themes::themes() {
            gtk::CssProvider::new()
                .load_from_data(impro_update::css(&theme.ui).as_bytes())
                .unwrap_or_else(|error| panic!("{}: {error}", theme.id));
        }
    });
}
