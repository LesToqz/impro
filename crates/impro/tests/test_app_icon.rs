mod common;
use common::*;
use gtk::prelude::*;

#[test]
fn test_the_logo_is_available_at_every_display_scale() {
    run(|| {
        // 32 px at 100, 125, 150, 175, 200 and 400 percent, and larger than any PNG.
        for size in [32, 40, 48, 56, 64, 128, 300] {
            let icon = impro::app_icon::at_size(size).unwrap();
            assert_eq!((icon.width(), icon.height()), (size, size));
            // Transparent around the logo, whatever page it stands on.
            assert!(icon.has_alpha());
            assert_eq!(icon.read_pixel_bytes()[3], 0, "{size} px");
        }
    });
}

#[test]
fn test_default_icon_list_is_set_after_first_paint() {
    run(|| {
        let window = gtk::Window::new(gtk::WindowType::Toplevel);
        impro::app_icon::install_after_first_paint(&window);
        window.show_all();
        poll(|| gtk::Window::default_icon_list().len() >= 5);
        let sizes: Vec<i32> = gtk::Window::default_icon_list()
            .iter()
            .map(|pixbuf| pixbuf.width())
            .collect();
        assert!(sizes.contains(&16) && sizes.contains(&256), "{sizes:?}");
        assert!(sizes.iter().all(|&size| size > 0));
        window.hide();
    });
}
