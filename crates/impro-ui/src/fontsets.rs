//! Windows: remember which fonts belong to a list of families.
//!
//! Pango loads every font of the list again for each piece of text it lays out. With the fonts for
//! all scripts (`impro_core::platform::with_fallbacks`) that takes ten times as long as the layout
//! itself, and large files need twice the time to measure. Where fontconfig finds the fonts, Pango
//! has such a memory of its own.
use glib::{gobject_ffi, translate::ToGlibPtr};
use gtk::cairo;
use pango::ffi::{
    PangoContext, PangoFontDescription, PangoFontMap, PangoFontMapClass, PangoFontset,
    PangoLanguage,
};
use std::{cell::RefCell, collections::HashMap, ffi::CStr, sync::OnceLock};

type Load = unsafe extern "C" fn(
    *mut PangoFontMap,
    *mut PangoContext,
    *const PangoFontDescription,
    *mut PangoLanguage,
) -> *mut PangoFontset;

/// Pango's own function.
static LOAD: OnceLock<Load> = OnceLock::new();
/// Zooming makes new sizes; start over before they pile up.
const MOST: usize = 400;

/// What the fonts depend on besides their description.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Place {
    map: usize,
    serial: u32,
    language: usize,
    resolution: u64,
    options: u64,
}
/// The fonts stay loaded until the program ends, so there is no order of cleaning up to get wrong.
struct Known {
    font: pango::FontDescription,
    set: *mut PangoFontset,
}
#[derive(Default)]
struct Memory {
    count: usize,
    known: HashMap<(Place, u32), Vec<Known>>,
}
thread_local! {
    static MEMORY: RefCell<Memory> = RefCell::default();
}

/// Put the memory in front of Pango's function. Does nothing the second time, or if Pango uses
/// fontconfig.
pub(crate) fn install() {
    // SAFETY: the default font map lives as long as its thread, and its class as long as the program.
    // The replacement has the signature of the function it stands in front of.
    unsafe {
        let map = pangocairo::ffi::pango_cairo_font_map_get_default();
        if map.is_null() {
            return;
        }
        let class = (*map.cast::<gobject_ffi::GTypeInstance>()).g_class;
        let name = CStr::from_ptr(gobject_ffi::g_type_name((*class).g_type));
        let class = class.cast::<PangoFontMapClass>();
        if name.to_bytes() == b"PangoCairoWin32FontMap" {
            if let Some(load) = (*class).load_fontset {
                if LOAD.set(load).is_ok() {
                    (*class).load_fontset = Some(remembered);
                }
            }
        }
    }
}

unsafe extern "C" fn remembered(
    map: *mut PangoFontMap,
    context: *mut PangoContext,
    font: *const PangoFontDescription,
    language: *mut PangoLanguage,
) -> *mut PangoFontset {
    let load = LOAD.get().expect("set before the function is in place");
    let options = pangocairo::ffi::pango_cairo_context_get_font_options(context);
    // GTK's widgets set all options. Without them, or turned around, the fonts depend on more.
    if options.is_null() || !pango::ffi::pango_context_get_matrix(context).is_null() {
        return load(map, context, font, language);
    }
    let place = Place {
        map: map as usize,
        serial: pango::ffi::pango_font_map_get_serial(map),
        language: language as usize,
        resolution: pangocairo::ffi::pango_cairo_context_get_resolution(context).to_bits(),
        options: u64::from(cairo::ffi::cairo_font_options_hash(options.cast()) as u32),
    };
    let key = (place, pango::ffi::pango_font_description_hash(font));
    let same = |known: &&Known| {
        pango::ffi::pango_font_description_equal(known.font.to_glib_none().0, font) != 0
    };
    let found = MEMORY.with(|memory| {
        let memory = memory.borrow();
        let known = memory.known.get(&key)?.iter().find(same)?;
        Some(gobject_ffi::g_object_ref(known.set.cast()).cast())
    });
    if let Some(set) = found {
        return set;
    }
    let set = load(map, context, font, language);
    if set.is_null() {
        return set;
    }
    MEMORY.with(|memory| {
        let mut memory = memory.borrow_mut();
        if memory.count >= MOST {
            for known in memory.known.drain().flat_map(|(_, known)| known) {
                gobject_ffi::g_object_unref(known.set.cast());
            }
            memory.count = 0;
        }
        memory.count += 1;
        memory.known.entry(key).or_default().push(Known {
            font: glib::translate::from_glib_none(font),
            set: gobject_ffi::g_object_ref(set.cast()).cast(),
        });
    });
    set
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fonts_are_loaded_once_for_each_description() {
        install();
        install();
        let context = pangocairo::FontMap::default();
        let context = pango::prelude::FontMapExt::create_context(&context);
        let options = cairo::FontOptions::new().unwrap();
        pangocairo::functions::context_set_font_options(&context, Some(&options));
        let count = || MEMORY.with(|memory| memory.borrow().count);
        let size = |font: &str| {
            let layout = pango::Layout::new(&context);
            layout.set_font_description(Some(&pango::FontDescription::from_string(font)));
            layout.set_text("Plan हिन्दी 한국어");
            layout.pixel_size()
        };
        let families = impro_core::platform::with_fallbacks("Segoe UI");
        let small = size(&format!("{families} 10"));
        let known = count();
        assert!(known > 0);
        assert_eq!(size(&format!("{families} 10")), small);
        assert_eq!(count(), known);
        assert!(size(&format!("{families} 20")).0 > small.0);
        assert!(count() > known);
        for points in 30..30 + 2 * MOST {
            size(&format!("Segoe UI {points}"));
        }
        assert!(count() <= MOST);
        assert_eq!(size(&format!("{families} 10")), small);
    }
}
