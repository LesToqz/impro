//! The update icon in the main window, with a canned GitHub in place of the network.
mod common;
#[path = "../../impro-update/tests/common/mod.rs"]
mod github;
use common::*;
use github::{installer, release, FakeNetwork, Page, Rig, API, HOUR, STORE};
use gtk::prelude::*;
use impro::updates;
use impro_update::{Network, Step, Updater};
use std::{
    sync::atomic::Ordering::SeqCst,
    time::{Duration, Instant},
};

struct Window {
    h: Harness,
    rig: Rig,
}

impl Window {
    /// Someone runs `version`; 1.0.1 is the newest release. The start is not over yet.
    fn new(version: &str) -> Self {
        let h = Harness::new();
        let rig = Rig::running(version);
        updates::install_with(&h.w, |changed| impro_update::Setup {
            changed,
            ..rig.setup(version)
        });
        frame(&h.w.window);
        Self { h, rig }
    }
    fn click(&self) {
        self.h.w.titlebar.update_button().clicked();
    }
    fn is_open(&self) -> bool {
        self.h.w.overlay.popup().is_some()
    }
    fn heading(&self) -> String {
        let panel = self.h.w.update_panel().expect("opened once");
        panel.heading().text().into()
    }
    fn wait_for(&self, heading: &str) {
        poll(|| self.heading() == heading);
    }
    /// The glyph of the icon.
    fn icon(&self) -> String {
        let glyph = self.h.w.titlebar.update_button().child().unwrap();
        impro_ui::glyphs::name_of(glyph.downcast_ref().unwrap()).unwrap()
    }
    /// The person comes back to the window.
    fn focus_in(&self) {
        let event = gdk::Event::new(gdk::EventType::FocusChange);
        let window = &self.h.w.window;
        window.emit_by_name::<bool>("focus-in-event", &[&event]);
    }
    /// Long enough for an answer that should not come.
    fn nothing_is_asked(&self) {
        let until = Instant::now() + Duration::from_millis(150);
        while Instant::now() < until {
            drain();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(self.rig.network.asked().is_empty());
    }
}

#[test]
fn test_window_without_an_updater_has_no_icon_and_no_command() {
    run(|| {
        let h = Harness::new();
        assert!(!h.w.titlebar.update_button().is_visible());
        let named = |c: &impro_chrome::Command| c.label.starts_with("Updates:");
        assert!(!h.w.commands().iter().any(named));
        h.w.start_looking();
        h.w.open_updates(false);
        assert!(h.w.overlay.popup().is_none());
        assert!(h.w.update_panel().is_none());
    });
}

#[test]
fn test_click_on_the_icon_looks_for_updates_and_a_second_one_closes_the_popup() {
    run(|| {
        let w = Window::new("1.0.1");
        let button = w.h.w.titlebar.update_button();
        assert!(button.is_visible());
        assert_eq!(w.icon(), "refresh");
        w.click();
        assert!(w.is_open());
        assert!(button.style_context().has_class("impro-open"));
        w.wait_for("You're up to date");
        assert_eq!(w.rig.network.asked(), [API]);
        // The popup hangs from the icon.
        frame(&w.h.w.window);
        let panel = w.h.w.update_panel().unwrap();
        let right = |widget: &gtk::Widget| {
            let at = widget.allocated_width();
            widget.translate_coordinates(&w.h.w.window, at, 0).unwrap()
        };
        let (icon, popup) = (
            right(button.upcast_ref()),
            right(panel.widget().upcast_ref()),
        );
        assert_eq!(popup.0, icon.0);
        assert_eq!(popup.1, icon.1 + impro_chrome::HEADER_HEIGHT);
        w.click();
        assert!(!w.is_open());
        assert!(!button.style_context().has_class("impro-open"));
        // Opened again, it looks again.
        w.rig.network.stall(Some(API));
        w.click();
        assert_eq!(w.heading(), "Checking for updates");
        w.rig.network.wait_until_stalled();
        w.rig.network.stall(None);
        w.rig.network.cancel(); // of the connection: the answer was there
        w.wait_for("You're up to date");
        assert_eq!(w.rig.network.asked(), [API]);
        panel.close_button().clicked();
        assert!(!w.is_open());
    });
}

#[test]
fn test_escape_closes_the_popup_and_the_palette_opens_it_for_the_keyboard() {
    run(|| {
        let w = Window::new("1.0.1");
        w.h.open("a.txt", "text\n");
        let view = w.h.w.editor.current_tab().unwrap().view.clone();
        view.grab_focus();
        w.click();
        assert!(view.is_focus(), "the keyboard stays in the editor");
        assert!(key(&w.h.w, "Escape"));
        assert!(!w.is_open());
        assert!(!key(&w.h.w, "Escape"), "there is nothing left to close");
        w.h.command("Updates: Check for updates");
        let panel = w.h.w.update_panel().unwrap();
        assert!(panel.news_button().is_focus() || panel.action_button().is_focus());
        w.wait_for("You're up to date");
        assert!(key(&w.h.w, "Escape"));
        assert!(view.is_focus(), "and it goes back there");
        // The command palette takes the popup's place.
        w.click();
        w.h.w.open_command_palette();
        assert!(!w.is_open());
        assert!(!w
            .h
            .w
            .titlebar
            .update_button()
            .style_context()
            .has_class("impro-open"));
    });
}

#[test]
fn test_daily_look_lights_the_icon_and_comes_again_with_the_person_the_next_day() {
    run(|| {
        let w = Window::new("1.0.0");
        w.focus_in(); // while impro starts
        w.nothing_is_asked();
        w.h.w.start_looking();
        poll(|| w.icon() == "download");
        assert_eq!(w.rig.network.asked(), [API]);
        let button = w.h.w.titlebar.update_button();
        assert_eq!(
            button.tooltip_text().as_deref(),
            Some("impro 1.0.1 is available")
        );
        assert!(!w.is_open(), "it says nothing else");
        assert!(w.h.w.overlay.notices().is_empty());
        for _ in 0..3 {
            w.focus_in();
        }
        w.nothing_is_asked();
        // The window stays open overnight, and the release was taken back.
        w.rig.network.publish(&release("1.0.0"));
        w.rig.pass(24 * HOUR);
        w.nothing_is_asked();
        w.focus_in();
        poll(|| w.icon() == "refresh");
        assert_eq!(w.rig.network.asked(), [API]);
    });
}

#[test]
fn test_setting_switches_only_the_daily_look_off() {
    run(|| {
        let w = Window::new("1.0.0");
        let set = |on: bool| {
            let setting = w.h.w.set_setting(updates::SETTING, on.into(), false);
            setting.unwrap();
        };
        assert_eq!(w.h.w.values()[updates::SETTING], true);
        set(false);
        w.h.w.start_looking();
        w.focus_in();
        w.nothing_is_asked();
        w.click(); // whoever asks is told
        w.wait_for("impro 1.0.1 is available");
        assert_eq!(w.icon(), "download");
        assert_eq!(w.rig.network.asked(), [API]);
        // Switched on again, the day's look is due at once.
        set(true);
        poll(|| w.rig.network.asked() == [API]);
    });
}

#[test]
fn test_download_goes_on_behind_the_closed_popup_and_tells_how_it_ended() {
    run(|| {
        let w = Window::new("1.0.0");
        let notices = || -> Vec<(String, String)> {
            let notices = w.h.w.overlay.notices();
            let told = |n: &impro_chrome::Notice| (n.text(), n.level().to_owned());
            notices.iter().map(told).collect()
        };
        w.click();
        w.wait_for("impro 1.0.1 is available");
        let panel = w.h.w.update_panel().unwrap();
        let download = |then: &dyn Fn()| {
            w.rig.network.stall(Some(STORE));
            panel.action_button().clicked();
            w.rig.network.wait_until_stalled();
            w.wait_for("Downloading impro 1.0.1");
            then();
            w.rig.network.stall(None);
            w.rig.network.cancel(); // of the connection: everything was there
        };
        // Someone who looks on needs no notice.
        w.rig.network.page(STORE, Page::new(200, "cut off"));
        download(&|| {});
        w.wait_for("impro was not updated");
        drain();
        assert_eq!(notices(), []);
        let close = || panel.close_button().clicked();
        download(&close);
        poll(|| notices().len() == 1);
        assert_eq!(
            notices()[0],
            (
                "impro was not updated: click the update icon in the top bar.".to_owned(),
                "warning".to_owned()
            )
        );
        w.rig.network.page(STORE, Page::new(200, installer()));
        w.click();
        download(&close);
        poll(|| notices().len() == 2);
        assert_eq!(
            notices()[1],
            (
                "impro 1.0.1 is ready to install: click the update icon in the top bar.".to_owned(),
                "info".to_owned()
            )
        );
        w.click();
        assert_eq!(w.heading(), "impro 1.0.1 is ready to install");
        assert_eq!(w.rig.launches(), 0);
        // The installer opens in front of this window.
        panel.action_button().clicked();
        w.wait_for("impro 1.0.1 is installed");
        let handle = w.rig.installer.launched.lock().unwrap()[0].1;
        assert_eq!(handle, impro::win::native_handle(w.h.w.window.upcast_ref()));
        assert_eq!(handle != 0, cfg!(windows));
    });
}

#[test]
fn test_closing_the_window_ends_a_download_at_once() {
    run(|| {
        let w = Window::new("1.0.0");
        w.click();
        w.wait_for("impro 1.0.1 is available");
        let network: FakeNetwork = w.rig.network.clone();
        network.stall(Some(STORE));
        w.h.w.update_panel().unwrap().action_button().clicked();
        network.wait_until_stalled();
        assert_eq!(w.rig.files().len(), 1);
        let before = Instant::now();
        unsafe { w.h.w.window.destroy() };
        assert!(before.elapsed() < Duration::from_secs(2));
        assert!(w.rig.files().is_empty(), "nothing is left half done");
        drain();
    });
}

#[test]
fn test_updater_of_the_window_is_the_only_one_that_changes_it() {
    run(|| {
        // Another window of the same person: what it finds shows here with the next look.
        let w = Window::new("1.0.0");
        let there = Updater::new(w.rig.setup("1.0.0"));
        there.check_if_due();
        there.finish();
        assert_eq!(there.step(), Step::Idle);
        drain();
        assert_eq!(w.icon(), "refresh");
        w.rig.network.asked();
        let changes = w.rig.changes.load(SeqCst);
        w.h.w.start_looking();
        poll(|| w.icon() == "download");
        assert!(w.rig.network.asked().is_empty(), "it was asked today");
        assert_eq!(w.rig.changes.load(SeqCst), changes);
    });
}
