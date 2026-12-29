mod common;
use common::*;
use gtk::prelude::*;
use impro_core::themes::*;
use impro_ui::style::*;
#[test]
fn test_every_theme_parses() {
    run(|| {
        impro_ui::init();
        for t in themes() {
            let css = build_css(t);
            create_provider(&css).unwrap();
            assert!(css.contains(".impro-resize-gate"));
            assert!(css.contains("impro-note-toolbar"));
            assert!(!css.contains("{ui["));
        }
    });
}
#[test]
fn test_impro_geometry_and_css_tokens() {
    assert_eq!(TOKENS["spacing"]["tight"], 3);
    assert_eq!(TOKENS["geometry"]["focus_ring"], 1);
    let theme = get_theme(None);
    let css = build_css(theme);
    assert!(css.contains("font-size: 14px"));
    assert!(css.contains("* { border-radius: 0; -gtk-outline-radius: 0; }"));
    assert!(css.contains(&format!("inset 0 0 0 1px {}", theme.ui["border"])));
}
/// The popups of the menus and popovers: a box in the side panels' colour with a 1 px line.
#[test]
fn test_popups_are_square_boxes_without_padding_or_check_column() {
    run(|| {
        impro_ui::init();
        let theme = get_theme(Some("impro-dark"));
        apply_style(Some(theme)).unwrap();
        let menu = impro_ui::widgets::menu();
        assert!(!menu.must_reserve_toggle_size());
        for name in ["First", "Second"] {
            menu.append(&gtk::MenuItem::with_label(name));
        }
        menu.show_all();
        let context = menu.style_context();
        let state = gtk::StateFlags::NORMAL;
        let line = context.border(state);
        assert_eq!((line.top, line.right, line.bottom, line.left), (1, 1, 1, 1));
        let padding = context.padding(state);
        assert_eq!((padding.top, padding.left), (0, 0));
        let radius = |context: &gtk::StyleContext| -> i32 {
            context
                .style_property_for_state("border-radius", state)
                .get()
                .unwrap()
        };
        assert_eq!(radius(&context), 0);
        assert_eq!(radius(&menu.children()[0].style_context()), 0);
        let label = gtk::Label::new(None);
        let popover = impro_ui::widgets::popover(&label);
        assert_eq!(radius(&popover.style_context()), 0);
        unsafe {
            popover.destroy();
            menu.destroy();
        }
    });
}
/// GTK 3 drops the placeholder of a focused entry; the panels' search strip keeps it.
#[test]
fn test_search_strip_holds_a_flat_entry_after_its_leading_widget() {
    run(|| {
        impro_ui::init();
        apply_style(None).unwrap();
        let leading = gtk::Label::new(Some("L"));
        let entry = gtk::SearchEntry::new();
        entry.set_placeholder_text(Some("Search files"));
        let strip = impro_ui::widgets::search_strip(&leading, &entry);
        let children = strip.children();
        assert_eq!(children[0], leading.clone().upcast::<gtk::Widget>());
        assert_eq!(children[1], entry.clone().upcast::<gtk::Widget>());
        assert!(entry.icon_name(gtk::EntryIconPosition::Primary).is_none());
        strip.set_valign(gtk::Align::Start);
        let window = window(&strip);
        entry.grab_focus();
        pump(20);
        assert_eq!(strip.allocated_height(), 32, "31 px and the rule");
        let border = entry.style_context().border(gtk::StateFlags::FOCUSED);
        assert_eq!((border.top, border.left), (0, 0));
        unsafe {
            window.destroy();
        }
    });
}
/// Two panes meet at a 1 px line, which the pointer finds from 3 px beside it too.
#[test]
fn test_dividers_are_lines_with_a_wider_grab_area() {
    run(|| {
        impro_ui::init();
        let theme = get_theme(Some("impro-dark"));
        apply_style(Some(theme)).unwrap();
        for orientation in [gtk::Orientation::Horizontal, gtk::Orientation::Vertical] {
            let along = |x: i32, y: i32| match orientation {
                gtk::Orientation::Horizontal => x,
                _ => y,
            };
            let paned = gtk::Paned::new(orientation);
            let (first, second) = (gtk::Label::new(None), gtk::Label::new(None));
            paned.pack1(&first, true, true);
            paned.pack2(&second, true, true);
            paned.set_position(100);
            let window = window(&paned);
            let (width, height) = (first.allocated_width(), first.allocated_height());
            assert_eq!(along(width, height), 100);
            let (x, y) = second.translate_coordinates(&paned, 0, 0).unwrap();
            assert_eq!(along(x, y), 101);
            let (x, y, width, height) = paned.handle_window().unwrap().geometry();
            assert_eq!((along(x, y), along(width, height)), (97, 7));
            // Only the line is painted.
            let mut surface =
                gtk::cairo::ImageSurface::create(gtk::cairo::Format::ARgb32, 200, 200).unwrap();
            paned.draw(&gtk::cairo::Context::new(&surface).unwrap());
            let stride = surface.stride() as usize;
            let data = surface.data().unwrap();
            let painted: Vec<(usize, String)> = (0..200)
                .filter_map(|i| {
                    let (x, y) = match orientation {
                        gtk::Orientation::Horizontal => (i, 50),
                        _ => (50, i),
                    };
                    let pixel = &data[y * stride + x * 4..][..4];
                    let colour = format!("#{:02x}{:02x}{:02x}", pixel[2], pixel[1], pixel[0]);
                    (pixel[3] != 0).then_some((i, colour))
                })
                .collect();
            assert_eq!(painted, [(100, theme.ui["border"].to_string())]);
            unsafe {
                window.destroy();
            }
        }
    });
}
#[test]
fn test_base_rules_and_instant_states() {
    let css = build_css(get_theme(None));
    assert!(css.contains("border-color 128ms"));
    assert!(css.contains("background-color 128ms"));
    assert!(css.contains("transition: none"));
    assert!(!css.contains(":focus-visible"));
}
#[test]
fn test_live_switch_uses_one_provider_and_updates_widgets() {
    run(|| {
        impro_ui::init();
        apply_style(None).unwrap();
        let initial = provider().unwrap();
        let label = gtk::Label::new(Some("hello"));
        let window = window(&label);
        for id in ["impro-light", "nord", "impro-dark"] {
            apply_style(Some(get_theme(Some(id)))).unwrap();
            assert_eq!(initial, provider().unwrap());
            assert_eq!(current_theme().unwrap().id, id);
            pump(20);
        }
        unsafe {
            window.destroy();
        }
    });
}
#[test]
fn test_invalid_css_raises_clear_exception() {
    run(|| {
        let e = create_provider("label { made-up-property: invalid; }").unwrap_err();
        assert!(e.to_string().contains("impro theme CSS failed to parse"));
    });
}
#[test]
fn test_css_registry_and_fstring_templates() {
    run(|| {
        register_css("test.label", |ui| {
            render_css(".test {{ color: {ui['accent']}; background: {bg}; }}", ui)
        });
        let theme = get_theme(None);
        let css = build_css(theme);
        assert!(css.contains(&format!(
            ".test {{ color: {}; background: {}; }}",
            theme.ui["accent"], theme.ui["bg"]
        )));
        create_provider(&css).unwrap();
    });
}
#[test]
fn test_font_overrides_and_accent() {
    for t in themes() {
        let changed = with_accent(t, Some("#3B82F6"));
        assert_eq!(changed.ui["accent"], "#3b82f6");
        assert!(contrast(&changed.ui["accent_fg"], &changed.ui["accent"]) >= 4.5);
        assert!(contrast(&changed.ui["accent_text"], &changed.ui["bg"]) >= 3.0);
    }
    let css = build_overrides(Some("Inter\";{}\\"), Some("Fira Code"));
    // On Windows the fonts for the scripts that these lack follow in the same list.
    assert!(css.contains("font-family: \"Inter"));
    assert!(css.contains("font-family: \"Fira Code"));
    let list = |name: &str| font_family(Some(name));
    assert_eq!(cfg!(windows), list("Inter").contains("Inter,Nirmala UI,"));
    assert_eq!(cfg!(unix), list("Inter") == "\"Inter\"");
    assert_eq!(list(" "), "");
    assert_eq!(with_accent(get_theme(None), None), *get_theme(None));
}
#[test]
fn test_non_overlay_scrollbars_are_ten_pixels() {
    run(|| {
        impro_ui::init();
        apply_style(None).unwrap();
        let scroll = gtk::ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
        scroll.set_overlay_scrolling(false);
        let content = gtk::Label::new(Some("Scrollable content"));
        content.set_size_request(1000, 1000);
        scroll.add(&content);
        let window = window(&scroll);
        pump(50);
        assert_eq!(scroll.vscrollbar().unwrap().allocated_width(), 10);
        assert_eq!(scroll.hscrollbar().unwrap().allocated_height(), 10);
        unsafe {
            window.destroy();
        }
    });
}
#[test]
fn test_failed_apply_preserves_previous_theme_and_provider() {
    run(|| {
        impro_ui::init();
        apply_style(Some(get_theme(Some("impro-light")))).unwrap();
        let old = provider().unwrap();
        let mut broken = get_theme(None).clone();
        broken.ui.insert("bg".into(), "invalid-colour".into());
        assert!(apply_style(Some(&broken)).is_err());
        assert_eq!(current_theme().unwrap().id, "impro-light");
        assert_eq!(provider().unwrap(), old);
        assert!(!gtk::Settings::default()
            .unwrap()
            .is_gtk_application_prefer_dark_theme());
    });
}
#[test]
fn test_requires_display() {
    assert!(apply_style(None)
        .unwrap_err()
        .to_string()
        .contains("initialized GTK display"));
}
