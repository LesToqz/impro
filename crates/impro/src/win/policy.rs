//! Window-frame decisions for the native Windows frame, as pure functions.
//!
//! This file is compiled on every host so the decisions can be unit-tested on Linux;
//! the operating-system calls that act on them live in the Windows-only siblings.
use impro_core::{
    identity,
    themes::{self, Theme, UiColors},
};
use std::path::Path;

/// The light theme chosen on a first run when Windows apps use the light colour mode.
/// It is the light sibling of the default `impro-dark` theme.
pub const FIRST_RUN_LIGHT_THEME: &str = "impro-light";
/// Lowest Windows build whose DWM honours caption, text and border colours (Windows 11 21H2).
pub const CAPTION_COLOR_MIN_BUILD: u32 = 22000;

// DWMWINDOWATTRIBUTE values (dwmapi.h). The Windows module asserts they match windows-sys.
pub const DWMWA_USE_IMMERSIVE_DARK_MODE_BEFORE_20H1: i32 = 19;
pub const DWMWA_USE_IMMERSIVE_DARK_MODE: i32 = 20;
pub const DWMWA_WINDOW_CORNER_PREFERENCE: i32 = 33;
pub const DWMWA_BORDER_COLOR: i32 = 34;
pub const DWMWA_CAPTION_COLOR: i32 = 35;
pub const DWMWA_TEXT_COLOR: i32 = 36;
/// DWM_WINDOW_CORNER_PREFERENCE: DWMWCP_DONOTROUND.
pub const DWMWCP_DONOTROUND: u32 = 1;

/// True when the menu/toggle bar is packed into the window content instead of being the
/// client-side header bar: always on Windows (the native caption stays), and on any other
/// platform in debug builds with `IMPRO_DOCKED_TITLEBAR=1`, to preview the Windows layout.
pub fn docked_titlebar() -> bool {
    docked_titlebar_for(
        cfg!(windows),
        cfg!(debug_assertions),
        std::env::var(identity::DOCKED_TITLEBAR_ENV).ok().as_deref(),
    )
}

pub fn docked_titlebar_for(windows: bool, debug_build: bool, env: Option<&str>) -> bool {
    windows || (debug_build && env == Some("1"))
}

/// Last path component, accepting both separators so Windows paths work on any host.
/// A bare drive root such as `C:\` yields `C:`; a filesystem root yields `None`.
pub fn folder_name(root: &Path) -> Option<String> {
    let text = root.to_string_lossy();
    let name = text
        .trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()?;
    (!name.is_empty()).then(|| name.to_owned())
}

/// Caption text of the native Windows frame: `<folder> - impro`.
pub fn caption_title(root: &Path) -> String {
    match folder_name(root) {
        Some(name) => format!("{name} - {}", identity::WINDOW_TITLE),
        None => identity::WINDOW_TITLE.to_owned(),
    }
}

/// Window title for the current platform; Linux keeps the plain application name.
pub fn window_title(root: &Path) -> String {
    window_title_for(cfg!(windows), root)
}

pub fn window_title_for(native_caption: bool, root: &Path) -> String {
    if native_caption {
        caption_title(root)
    } else {
        identity::WINDOW_TITLE.to_owned()
    }
}

/// The theme to use when settings hold no `theme` yet and Windows apps use the light mode.
/// `None` keeps the stored or default theme (dark mode, an unreadable registry, or a stored choice).
pub fn initial_theme(
    has_stored_theme: bool,
    apps_use_light: Option<bool>,
    catalogue: &[Theme],
) -> Option<&str> {
    if has_stored_theme || apps_use_light != Some(true) {
        return None;
    }
    catalogue
        .iter()
        .find(|t| t.id == FIRST_RUN_LIGHT_THEME && !t.dark)
        .or_else(|| catalogue.iter().find(|t| !t.dark))
        .map(|t| t.id.as_str())
}

/// Reduce motion when the OS has client-area animations off and the user never chose.
/// `None` leaves the stored or default preference untouched.
pub fn initial_reduce_motion(
    has_stored_choice: bool,
    client_area_animations: Option<bool>,
) -> Option<bool> {
    (!has_stored_choice && client_area_animations == Some(false)).then_some(true)
}

/// `#rrggbb` as a Win32 COLORREF (`0x00BBGGRR`).
pub fn colorref(color: &str) -> Option<u32> {
    if !themes::valid_color(color) {
        return None;
    }
    let channel = |at: usize| u32::from_str_radix(&color[at..at + 2], 16).ok();
    Some(channel(1)? | channel(3)? << 8 | channel(5)? << 16)
}

/// Colours the native caption takes from the theme so it blends with the docked bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CaptionStyle {
    /// Light caption glyphs and system menu (DWM immersive dark mode).
    pub dark: bool,
    pub caption: Option<u32>,
    pub text: Option<u32>,
    pub border: Option<u32>,
}

/// The docked bar paints `bg` with `foreground` text and a `border` rule (see titlebar.css).
/// The native caption itself is removed (see `hit_test`), but these colours still reach the
/// system menu, the window border and the first frame before the caption goes, so they use
/// exactly the bar's keys.
pub fn caption_style(ui: &UiColors) -> CaptionStyle {
    let color = |key: &str| ui.get(key).map(String::as_str);
    let caption = color("bg");
    CaptionStyle {
        // Whichever of white and black glyphs contrasts better with the caption colour.
        dark: caption
            .is_none_or(|c| themes::contrast("#ffffff", c) >= themes::contrast("#000000", c)),
        caption: caption.and_then(colorref),
        text: color("foreground").and_then(colorref),
        border: color("border").and_then(colorref),
    }
}

/// `(attribute, value)` pairs applied only where `supports_caption_colors` holds.
/// A colour missing from the theme is skipped rather than guessed.
pub fn caption_attributes(style: &CaptionStyle) -> Vec<(i32, u32)> {
    let mut list = vec![(DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND)];
    for (attribute, color) in [
        (DWMWA_BORDER_COLOR, style.border),
        (DWMWA_CAPTION_COLOR, style.caption),
        (DWMWA_TEXT_COLOR, style.text),
    ] {
        list.extend(color.map(|c| (attribute, c)));
    }
    list
}

pub fn supports_caption_colors(build: Option<u32>) -> bool {
    build.is_some_and(|b| b >= CAPTION_COLOR_MIN_BUILD)
}

/// `CurrentBuildNumber` is a decimal string such as `22631`.
pub fn parse_build_number(text: &str) -> Option<u32> {
    text.trim_matches(|c: char| c.is_whitespace() || c == '\0')
        .parse()
        .ok()
}

/// Width and height the native frame (side borders, caption, bottom border) takes on top of the
/// client area, plus a little slack, when sizing a window to a monitor's usable area.
pub const NATIVE_FRAME_ALLOWANCE: (i32, i32) = (24, 56);
/// A fitted default never shrinks below this client size.
pub const MIN_DEFAULT_SIZE: (i32, i32) = (640, 420);

/// The smallest client size of a window whose layout is fine at `wanted`: that, or on a screen
/// without room for it, as much as fits.
pub fn smallest_size(wanted: (i32, i32), work_area: Option<(i32, i32)>) -> (i32, i32) {
    let Some((work_width, work_height)) = work_area else {
        return wanted;
    };
    let fit = |want: i32, available: i32, allowance: i32| {
        if available <= allowance {
            want
        } else {
            want.min(available - allowance)
        }
    };
    (
        fit(wanted.0, work_width, NATIVE_FRAME_ALLOWANCE.0),
        fit(wanted.1, work_height, NATIVE_FRAME_ALLOWANCE.1),
    )
}

/// The smallest width of a window whose open parts need `needed`. It stays at half the screen, which
/// is what the window gets at a side of it, and at the width it has `now`: a window that is already
/// smaller does not grow by itself. `least` is the width of `smallest_size`.
pub fn smallest_width(least: i32, needed: i32, now: i32, work_width: Option<i32>) -> i32 {
    let half = work_width.map_or(i32::MAX, |width| width / 2 - NATIVE_FRAME_ALLOWANCE.0);
    needed.min(now).min(half).max(least)
}

/// Client size to ask for at start. `preferred` is kept unless the primary monitor's usable area
/// (taskbar excluded) cannot hold it together with the native frame, then it shrinks to fit, but
/// never below `MIN_DEFAULT_SIZE` and never above `preferred`. Windows does not shrink an
/// oversized default window to the screen (a 1024x768 display or a heavily scaled laptop would
/// push the bottom of the window off screen), so the application does it. An unknown or empty
/// work area leaves `preferred` untouched.
pub fn fit_default_size(preferred: (i32, i32), work_area: Option<(i32, i32)>) -> (i32, i32) {
    let Some((work_width, work_height)) = work_area else {
        return preferred;
    };
    let fit = |want: i32, available: i32, allowance: i32, floor: i32| {
        if available <= 0 {
            want
        } else {
            want.min(available - allowance).max(floor.min(want))
        }
    };
    (
        fit(
            preferred.0,
            work_width,
            NATIVE_FRAME_ALLOWANCE.0,
            MIN_DEFAULT_SIZE.0,
        ),
        fit(
            preferred.1,
            work_height,
            NATIVE_FRAME_ALLOWANCE.1,
            MIN_DEFAULT_SIZE.1,
        ),
    )
}

/// A rectangle in client pixels of the window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Rect {
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && x < self.x + self.width && y >= self.y && y < self.y + self.height
    }
}

/// The bar that stands in for the native caption: its height from the top of the client area
/// and the parts of it that take clicks themselves (the menus and the window buttons).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CaptionLayout {
    pub height: i32,
    pub controls: Vec<Rect>,
}

/// What a point of the client area stands for, once the native caption is gone: the window's
/// top resize edge (and its corners), the caption that moves the window, or ordinary content.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    Client,
    Caption,
    Top,
    TopLeft,
    TopRight,
}

/// Hit-test client point (`x`, `y`) of a window `width` pixels wide. The top `border` pixels
/// resize the window, as the native frame's top edge did (not while maximised); the rest of the
/// bar moves it, except over its controls.
pub fn hit_test(
    x: i32,
    y: i32,
    width: i32,
    layout: &CaptionLayout,
    border: i32,
    maximized: bool,
) -> Hit {
    if y < 0 {
        return Hit::Client;
    }
    if !maximized && y < border {
        return if x < 2 * border {
            Hit::TopLeft
        } else if x >= width - 2 * border {
            Hit::TopRight
        } else {
            Hit::Top
        };
    }
    if y < layout.height && !layout.controls.iter().any(|rect| rect.contains(x, y)) {
        return Hit::Caption;
    }
    Hit::Client
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar() -> CaptionLayout {
        CaptionLayout {
            height: 32,
            controls: vec![
                Rect {
                    x: 6,
                    y: 4,
                    width: 150,
                    height: 24,
                },
                Rect {
                    x: 904,
                    y: 0,
                    width: 96,
                    height: 31,
                },
            ],
        }
    }

    #[test]
    fn the_bar_moves_the_window_except_over_its_menus_and_buttons() {
        let layout = bar();
        assert_eq!(hit_test(500, 16, 1000, &layout, 8, false), Hit::Caption);
        assert_eq!(hit_test(40, 16, 1000, &layout, 8, false), Hit::Client);
        assert_eq!(hit_test(990, 16, 1000, &layout, 8, false), Hit::Client);
        // Below the bar is content.
        assert_eq!(hit_test(500, 32, 1000, &layout, 8, false), Hit::Client);
        assert_eq!(hit_test(500, 400, 1000, &layout, 8, false), Hit::Client);
        // Points above the client area (the frame) are not the bar's.
        assert_eq!(hit_test(500, -1, 1000, &layout, 8, false), Hit::Client);
    }

    #[test]
    fn the_top_edge_resizes_unless_maximised() {
        let layout = bar();
        assert_eq!(hit_test(500, 0, 1000, &layout, 8, false), Hit::Top);
        assert_eq!(hit_test(500, 7, 1000, &layout, 8, false), Hit::Top);
        assert_eq!(hit_test(3, 2, 1000, &layout, 8, false), Hit::TopLeft);
        assert_eq!(hit_test(995, 2, 1000, &layout, 8, false), Hit::TopRight);
        // Over the close button the edge still resizes, as the native caption's did.
        assert_eq!(hit_test(990, 2, 1000, &layout, 8, false), Hit::TopRight);
        // Maximised, the top pixels belong to the bar and its buttons.
        assert_eq!(hit_test(500, 0, 1000, &layout, 8, true), Hit::Caption);
        assert_eq!(hit_test(990, 0, 1000, &layout, 8, true), Hit::Client);
    }

    #[test]
    fn an_empty_layout_leaves_everything_to_the_content() {
        let layout = CaptionLayout::default();
        assert_eq!(hit_test(500, 16, 1000, &layout, 8, true), Hit::Client);
    }

    #[test]
    fn docked_on_windows_always_and_elsewhere_only_for_the_debug_switch() {
        assert!(docked_titlebar_for(true, false, None));
        assert!(docked_titlebar_for(true, true, Some("0")));
        assert!(!docked_titlebar_for(false, true, None));
        assert!(!docked_titlebar_for(false, true, Some("0")));
        assert!(docked_titlebar_for(false, true, Some("1")));
        assert!(!docked_titlebar_for(false, false, Some("1")));
    }

    #[test]
    fn folder_name_handles_windows_and_unix_paths() {
        for (path, expected) in [
            (r"C:\Users\me\proj", Some("proj")),
            (r"C:\Users\me\proj\", Some("proj")),
            (r"\\?\C:\Users\me\My Notes", Some("My Notes")),
            (r"\\server\share", Some("share")),
            (r"C:\", Some("C:")),
            (r"\\?\C:\", Some("C:")),
            ("/home/me/proj", Some("proj")),
            ("/home/me/proj/", Some("proj")),
            ("C:/Users/me/proj", Some("proj")),
            ("proj", Some("proj")),
            ("/", None),
            ("", None),
        ] {
            assert_eq!(folder_name(Path::new(path)).as_deref(), expected, "{path}");
        }
    }

    #[test]
    fn caption_is_folder_dash_application() {
        assert_eq!(
            caption_title(Path::new(r"C:\Users\me\proj")),
            "proj - impro"
        );
        assert_eq!(caption_title(Path::new("/")), "impro");
        assert_eq!(caption_title(Path::new("")), "impro");
    }

    #[test]
    fn linux_title_stays_the_application_name() {
        let root = Path::new("/home/me/proj");
        assert_eq!(window_title_for(false, root), identity::WINDOW_TITLE);
        assert_eq!(window_title_for(true, root), "proj - impro");
        if !cfg!(windows) {
            assert_eq!(window_title(root), "impro");
        }
    }

    #[test]
    fn first_run_follows_the_windows_colour_mode_only_without_a_stored_theme() {
        let catalogue = themes::themes();
        assert_eq!(
            initial_theme(false, Some(true), catalogue),
            Some("impro-light")
        );
        assert_eq!(initial_theme(false, Some(false), catalogue), None);
        assert_eq!(initial_theme(false, None, catalogue), None);
        assert_eq!(initial_theme(true, Some(true), catalogue), None);
        assert_eq!(initial_theme(true, Some(false), catalogue), None);
    }

    #[test]
    fn light_choice_exists_is_light_and_has_a_fallback() {
        let catalogue = themes::themes();
        let id = initial_theme(false, Some(true), catalogue).unwrap();
        assert!(!themes::get_theme(Some(id)).dark);
        assert_eq!(themes::get_theme(Some(id)).id, id);
        // Without impro-light the first light theme of the catalogue is used.
        let reduced: Vec<Theme> = catalogue
            .iter()
            .filter(|t| t.id != "impro-light")
            .cloned()
            .collect();
        let fallback = initial_theme(false, Some(true), &reduced).unwrap();
        assert!(reduced.iter().any(|t| t.id == fallback && !t.dark));
        // A catalogue without any light theme keeps the default.
        let dark: Vec<Theme> = catalogue.iter().filter(|t| t.dark).cloned().collect();
        assert_eq!(initial_theme(false, Some(true), &dark), None);
        assert_eq!(initial_theme(false, Some(true), &[]), None);
    }

    #[test]
    fn reduce_motion_follows_the_os_unless_the_user_chose() {
        assert_eq!(initial_reduce_motion(false, Some(false)), Some(true));
        assert_eq!(initial_reduce_motion(false, Some(true)), None);
        assert_eq!(initial_reduce_motion(false, None), None);
        assert_eq!(initial_reduce_motion(true, Some(false)), None);
        assert_eq!(initial_reduce_motion(true, Some(true)), None);
    }

    #[test]
    fn colorref_is_blue_green_red() {
        assert_eq!(colorref("#000000"), Some(0));
        assert_eq!(colorref("#ffffff"), Some(0x00ff_ffff));
        assert_eq!(colorref("#ff0000"), Some(0x0000_00ff));
        assert_eq!(colorref("#00ff00"), Some(0x0000_ff00));
        assert_eq!(colorref("#0000ff"), Some(0x00ff_0000));
        assert_eq!(colorref("#202c32"), Some(0x0032_2c20));
        for bad in [
            "",
            "#fff",
            "202c32",
            "#12345g",
            "#1234567",
            "alpha(#fff, 0.1)",
        ] {
            assert_eq!(colorref(bad), None, "{bad}");
        }
    }

    #[test]
    fn caption_matches_the_docked_bar_colours_for_every_theme() {
        for theme in themes::themes() {
            let style = caption_style(&theme.ui);
            let id = &theme.id;
            assert_eq!(style.caption, colorref(&theme.ui["bg"]), "{id}");
            assert_eq!(style.text, colorref(&theme.ui["foreground"]), "{id}");
            assert_eq!(style.border, colorref(&theme.ui["border"]), "{id}");
            assert!(style.caption.is_some() && style.text.is_some() && style.border.is_some());
            // Light glyphs exactly for the themes the catalogue calls dark.
            assert_eq!(style.dark, theme.dark, "{id}");
        }
    }

    #[test]
    fn caption_style_survives_a_theme_without_colours() {
        let style = caption_style(&UiColors::new());
        assert!(style.dark);
        assert_eq!(
            (style.caption, style.text, style.border),
            (None, None, None)
        );
        assert_eq!(
            caption_attributes(&style),
            vec![(DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND)]
        );
    }

    #[test]
    fn caption_attributes_are_square_corners_then_border_caption_text() {
        let style = CaptionStyle {
            dark: true,
            caption: Some(1),
            text: Some(2),
            border: Some(3),
        };
        assert_eq!(
            caption_attributes(&style),
            vec![(33, 1), (34, 3), (35, 1), (36, 2)]
        );
    }

    #[test]
    fn caption_colours_need_windows_11() {
        assert!(!supports_caption_colors(None));
        assert!(!supports_caption_colors(Some(19045)));
        assert!(!supports_caption_colors(Some(21999)));
        assert!(supports_caption_colors(Some(22000)));
        assert!(supports_caption_colors(Some(26100)));
    }

    #[test]
    fn build_number_parses_the_registry_string() {
        assert_eq!(parse_build_number("22631"), Some(22631));
        assert_eq!(parse_build_number(" 19045\0"), Some(19045));
        assert_eq!(parse_build_number(""), None);
        assert_eq!(parse_build_number("22631.1"), None);
        assert_eq!(parse_build_number("abc"), None);
    }

    #[test]
    fn the_smallest_size_fits_the_screen() {
        assert_eq!(smallest_size((640, 420), None), (640, 420));
        assert_eq!(smallest_size((640, 420), Some((1920, 1040))), (640, 420));
        assert_eq!(smallest_size((640, 420), Some((0, 0))), (640, 420));
        // 1280 x 720 at 200 percent.
        assert_eq!(smallest_size((640, 420), Some((640, 330))), (616, 274));
    }

    #[test]
    fn the_smallest_width_follows_the_open_parts() {
        assert_eq!(smallest_width(640, 500, 1200, None), 640);
        assert_eq!(smallest_width(640, 800, 1200, Some(1920)), 800);
        assert_eq!(smallest_width(640, 1100, 1200, Some(1920)), 936);
        // Smaller already.
        assert_eq!(smallest_width(640, 800, 700, Some(1920)), 700);
        assert_eq!(smallest_width(640, 800, 1200, Some(0)), 640);
    }

    #[test]
    fn default_size_is_kept_when_the_work_area_is_large_or_unknown() {
        let preferred = (1200, 790);
        assert_eq!(fit_default_size(preferred, None), preferred);
        assert_eq!(fit_default_size(preferred, Some((1920, 1040))), preferred);
        // Exactly enough room for the client area plus the frame allowance.
        assert_eq!(fit_default_size(preferred, Some((1224, 846))), preferred);
        // An empty work area from the platform leaves the preference alone.
        assert_eq!(fit_default_size(preferred, Some((0, 0))), preferred);
        // A non-positive dimension is ignored on its own; the other one still fits.
        assert_eq!(fit_default_size(preferred, Some((-5, 700))), (1200, 644));
    }

    #[test]
    fn default_size_shrinks_to_the_usable_area_of_a_small_screen() {
        // A 1024x768 display with the taskbar taking 40 px: the runner's real case.
        assert_eq!(
            fit_default_size((1200, 790), Some((1024, 728))),
            (1000, 672)
        );
        // Only one dimension is too big.
        assert_eq!(
            fit_default_size((1200, 790), Some((1600, 700))),
            (1200, 644)
        );
        assert_eq!(
            fit_default_size((1200, 790), Some((1100, 1000))),
            (1076, 790)
        );
    }

    #[test]
    fn default_size_has_a_floor_and_never_grows() {
        assert_eq!(fit_default_size((1200, 790), Some((300, 200))), (640, 420));
        // A preference below the floor stays as asked.
        assert_eq!(fit_default_size((500, 300), Some((300, 200))), (500, 300));
        assert_eq!(fit_default_size((500, 300), Some((4000, 3000))), (500, 300));
    }
}
