//! Keys, the `+` menu and the sizes of the panes with real shells. All GTK work stays on one thread.
#![cfg(windows)]
use gdk::keys::constants as key;
use gtk::prelude::*;
use impro_terminal::TerminalPanel;
use impro_vte::{Format, Terminal};
use std::time::{Duration, Instant};

fn wait(label: &str, panel: &TerminalPanel, condition: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !condition() {
        while gtk::events_pending() {
            gtk::main_iteration_do(false);
        }
        std::thread::sleep(Duration::from_millis(2));
        let texts: Vec<_> = terminals(panel).iter().map(text).collect();
        assert!(Instant::now() < end, "{label}\n{}", texts.join("\n-----\n"));
    }
}
fn terminals(panel: &TerminalPanel) -> Vec<Terminal> {
    let panes = panel.panes().into_iter();
    panes.filter_map(|pane| pane.terminal.clone()).collect()
}
fn text(terminal: &Terminal) -> String {
    let text = terminal.text_format(Format::Text);
    text.map(|t| t.to_string()).unwrap_or_default()
}
fn press(terminal: &Terminal, name: &str, keyval: gdk::keys::Key, code: u16, shift: bool) {
    use glib::translate::*;
    let kind = if name == "key-press-event" {
        gdk::EventType::KeyPress
    } else {
        gdk::EventType::KeyRelease
    };
    let mut event = gdk::Event::new(kind);
    let window = terminal.window().expect("a window");
    unsafe {
        let raw: *mut gdk::ffi::GdkEvent = event.to_glib_none_mut().0;
        (*raw).key.window = ToGlibPtr::<*mut gdk::ffi::GdkWindow>::to_glib_full(&window);
        (*raw).key.keyval = *keyval;
        (*raw).key.hardware_keycode = code;
        (*raw).key.state = gdk::ffi::GDK_CONTROL_MASK;
        if shift {
            (*raw).key.state |= gdk::ffi::GDK_SHIFT_MASK;
        }
    }
    terminal.emit_by_name::<bool>(name, &[&event]);
}

#[test]
fn keys_menu_and_sizes() {
    gtk::init().expect("Windows GTK display");
    impro_terminal::init();
    let panel = TerminalPanel::new(std::env::temp_dir(), false, false, 11);
    panel.set_animation_ms(0);
    panel.set_shell("cmd.exe");
    assert!(panel.new_terminal());
    let window = gtk::Window::new(gtk::WindowType::Toplevel);
    window.set_default_size(1300, 650);
    window.add(&panel);
    window.show_all();
    let first = terminals(&panel)[0].clone();
    wait("the prompt", &panel, || text(&first).contains('>'));

    // Ctrl+V pastes in cmd, which has no use for the key itself.
    gtk::Clipboard::get(&gdk::SELECTION_CLIPBOARD).set_text("echo impro-pasted");
    press(&first, "key-press-event", key::v, 0x56, false);
    wait("the paste", &panel, || {
        text(&first).contains("echo impro-pasted")
    });
    assert!(!text(&first).contains("^V"));

    // An editor has its own use for it. It shows its own screen.
    first.feed(b"\x1b[?1049h");
    assert!(first.is_full_screen());
    press(&first, "key-press-event", key::v, 0x56, false);
    first.feed(b"\x1b[?1049l");
    assert!(!first.is_full_screen());
    assert_eq!(text(&first).matches("impro-pasted").count(), 1);

    // Ctrl+Shift+0: only the release arrives.
    first.set_font_scale(1.5);
    press(&first, "key-release-event", key::_0, 0x30, false);
    assert_eq!(first.font_scale(), 1.5, "without Shift");
    press(&first, "key-release-event", key::parenright, 0x30, true);
    assert_eq!(first.font_scale(), 1.0);

    // The menu of the `+` button gives the keyboard back.
    window.present();
    first.grab_focus();
    let add = panel.add_button();
    add.open();
    add.handle_key(key::Escape);
    let focus = window.focused_widget();
    assert_eq!(focus, Some(first.clone().upcast::<gtk::Widget>()));

    // The Git graph gets the room of two terminals, and what is left keeps its proportions.
    assert!(panel.new_terminal());
    assert_eq!(panel.body().ratios(), [1., 1.]);
    panel.add_custom_pane("gitgraph", &gtk::Entry::new(), None);
    assert_eq!(
        panel.body().ratios(),
        [1., 2., 1.],
        "beside the focused pane"
    );
    panel.close_kind("gitgraph");
    wait("the page is gone", &panel, || panel.pane_count() == 2);
    assert_eq!(panel.body().ratios(), [1., 1.]);
    unsafe {
        window.destroy();
    }
}
