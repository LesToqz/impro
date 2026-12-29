//! The few Win32 and GDK-Win32 calls the native frame needs, wrapped in small safe functions.
//! Every wrapper tolerates failure by returning `None` or `false`; none of them panics.
use super::policy::{self, CaptionLayout, Hit};
use glib::translate::ToGlibPtr;
use gtk::prelude::*;
use std::{
    cell::RefCell,
    collections::HashMap,
    ffi::OsString,
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::PathBuf,
    rc::Rc,
};
use windows_sys::Win32::{
    Foundation::{ERROR_SUCCESS, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::{Dwm::DwmSetWindowAttribute, Gdi::ScreenToClient},
    System::DataExchange::COPYDATASTRUCT,
    System::Registry::{
        RegGetValueW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ,
    },
    UI::{
        Shell::{
            DefSubclassProc, RemoveWindowSubclass, SetCurrentProcessExplicitAppUserModelID,
            SetWindowSubclass,
        },
        WindowsAndMessaging::{
            EnableMenuItem, EnumWindows, GetClientRect, GetPropW, GetSystemMenu, GetSystemMetrics,
            GetWindowLongPtrW, GetWindowRect, IsIconic, IsWindowVisible, IsZoomed, PostMessageW,
            RemovePropW, SendMessageTimeoutW, SetForegroundWindow, SetPropW, SetWindowPos,
            ShowWindowAsync, SystemParametersInfoW, TrackPopupMenu, GWL_STYLE, HTCAPTION, HTCLIENT,
            HTLEFT, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT, MF_BYCOMMAND, MF_ENABLED, MF_GRAYED,
            NCCALCSIZE_PARAMS, SC_CLOSE, SC_MAXIMIZE, SC_MINIMIZE, SC_MOVE, SC_RESTORE, SC_SIZE,
            SMTO_ABORTIFHUNG, SM_CXPADDEDBORDER, SM_CYSIZEFRAME, SPI_GETCLIENTAREAANIMATION,
            SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE,
            SWP_NOZORDER, SW_RESTORE, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_COPYDATA, WM_NCCALCSIZE,
            WM_NCDESTROY, WM_NCHITTEST, WM_NCRBUTTONDOWN, WM_NCRBUTTONUP, WM_SYSCOMMAND,
            WS_THICKFRAME,
        },
    },
};

extern "C" {
    /// gdk/win32/gdkwin32window.h. Exported by libgdk-3, which gdk-sys already links; the
    /// bindings crate has no win32 module, so it is declared here. The handle type is
    /// `HGDIOBJ` in C, a plain pointer that is a valid `HWND` for a toplevel `GdkWindow`.
    fn gdk_win32_window_get_handle(window: *mut gdk::ffi::GdkWindow) -> HWND;
}

const PERSONALIZE_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
const VERSION_KEY: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";

/// Native handle of a realized toplevel; `None` before realize or if GDK has none.
pub fn hwnd(widget: &impl IsA<gtk::Widget>) -> Option<HWND> {
    let window = widget.as_ref().window()?;
    // SAFETY: `window` is a live GdkWindow of the Win32 backend (the only backend on Windows)
    // and the stash keeps it alive for the call; the function just reads its handle.
    let handle = unsafe { gdk_win32_window_get_handle(window.to_glib_none().0) };
    (!handle.is_null()).then_some(handle)
}

/// Set one 4-byte DWM window attribute. `false` when the attribute is unsupported on this
/// Windows version or the call fails; callers treat that as "not available", never an error.
pub fn set_window_attribute(hwnd: HWND, attribute: i32, value: u32) -> bool {
    if hwnd.is_null() {
        return false;
    }
    // SAFETY: `value` is a live 4-byte object for the duration of the call, which copies it;
    // `hwnd` is a window handle that DWM validates itself and rejects with an HRESULT if stale.
    let result = unsafe {
        DwmSetWindowAttribute(
            hwnd,
            attribute as u32,
            std::ptr::from_ref(&value).cast(),
            std::mem::size_of::<u32>() as u32,
        )
    };
    result >= 0
}

/// Make the shell group this process under `id` (taskbar pinning, jump lists, notifications).
pub fn set_app_user_model_id(id: &str) -> bool {
    let id = wide(id);
    // SAFETY: `id` is NUL-terminated and outlives the call; the shell copies the string.
    unsafe { SetCurrentProcessExplicitAppUserModelID(id.as_ptr()) >= 0 }
}

/// `AppsUseLightTheme`: `0` means dark apps, anything else light apps.
pub fn apps_use_light_theme() -> Option<bool> {
    registry_dword(HKEY_CURRENT_USER, PERSONALIZE_KEY, "AppsUseLightTheme").map(|v| v != 0)
}

/// Windows build number (for example `22631`), from `CurrentBuildNumber`.
pub fn build_number() -> Option<u32> {
    registry_string(HKEY_LOCAL_MACHINE, VERSION_KEY, "CurrentBuildNumber")
        .and_then(|text| crate::win::policy::parse_build_number(&text))
}

/// `SPI_GETCLIENTAREAANIMATION`: `Some(false)` when animations are switched off.
pub fn client_area_animations() -> Option<bool> {
    let mut enabled: i32 = 1;
    // SAFETY: this action writes exactly one BOOL (i32) through pvParam; `enabled` is one.
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            std::ptr::from_mut(&mut enabled).cast(),
            0,
        )
    };
    (ok != 0).then_some(enabled != 0)
}

/// Identifies impro's subclass of a main window (any value unique to this process works).
const CAPTION_SUBCLASS: usize = 0x696d_7072;

thread_local! {
    /// The caption bar of each window whose native caption is removed, by window handle. The
    /// window procedure runs on the GTK thread, which owns these windows.
    static CAPTIONS: RefCell<HashMap<isize, CaptionLayout>> = RefCell::new(HashMap::new());
}

/// Remove the native caption of `hwnd`: the client area grows over it, and impro's bar takes
/// its place (see `set_caption_layout` and `policy::hit_test`). The side and bottom borders,
/// the shadow, snapping and the system menu stay the system's.
/// Idempotent; `false` when the window could not be subclassed.
pub fn remove_caption(hwnd: HWND) -> bool {
    if hwnd.is_null() {
        return false;
    }
    CAPTIONS.with(|c| {
        c.borrow_mut().entry(hwnd as isize).or_default();
    });
    // SAFETY: `caption_proc` matches SUBCLASSPROC and stays valid for the process; the window
    // is a live top-level window of this thread (GTK's), as SetWindowSubclass requires.
    if unsafe { SetWindowSubclass(hwnd, Some(caption_proc), CAPTION_SUBCLASS, 0) } == 0 {
        return false;
    }
    let keep = SWP_NOMOVE | SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_NOACTIVATE;
    let before = client_height(hwnd);
    // Recompute the frame now, so the first frame is drawn without the caption.
    // SAFETY: plain call on a live window; every flag keeps its position, size and order.
    unsafe {
        SetWindowPos(
            hwnd,
            std::ptr::null_mut(),
            0,
            0,
            0,
            0,
            SWP_FRAMECHANGED | SWP_NOSIZE | keep,
        );
    }
    // The caption's rows are client area now. Give them back by making the window as much
    // shorter, so the client area keeps the size GTK asked for: otherwise it grows after GTK's
    // first layout and paint, and the startup sizing of the docks has to start over.
    let grown = client_height(hwnd) - before;
    // SAFETY: reads the state of a live window.
    let maximized = unsafe { IsZoomed(hwnd) } != 0;
    let mut outer = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    // SAFETY: `outer` is a live local the call fills in.
    if grown > 0 && !maximized && unsafe { GetWindowRect(hwnd, &mut outer) } != 0 {
        // SAFETY: plain call on a live window; position and order are kept.
        unsafe {
            SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                0,
                0,
                outer.right - outer.left,
                outer.bottom - outer.top - grown,
                keep,
            );
        }
    }
    true
}

/// Height of the client area of `hwnd`, 0 when it cannot be read.
fn client_height(hwnd: HWND) -> i32 {
    let mut client = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    // SAFETY: `client` is a live local the call fills in.
    if unsafe { GetClientRect(hwnd, &mut client) } == 0 {
        return 0;
    }
    client.bottom - client.top
}

/// The bar that stands for the caption of `hwnd`, in client pixels.
pub fn set_caption_layout(hwnd: HWND, layout: CaptionLayout) {
    CAPTIONS.with(|c| {
        if let Some(current) = c.borrow_mut().get_mut(&(hwnd as isize)) {
            *current = layout;
        }
    });
}

/// Takes files that another start of impro was given; `false` leaves them to that one.
pub type FilesHandler = Rc<dyn Fn(Vec<PathBuf>) -> bool>;

thread_local! {
    static FILES: RefCell<HashMap<isize, FilesHandler>> = RefCell::new(HashMap::new());
}

/// Marks a main window that takes files (a window property), and the message that brings them.
const FILES_PROPERTY: &str = "dev.impro.impro.files";
const FILES_MESSAGE: usize = 0x696d_7066;
/// How long another window may take to answer before impro opens one of its own.
const ANSWER_MS: u32 = 3000;

/// Let other starts of impro find the window `hwnd` and give it their files. The window needs the
/// procedure that `remove_caption` installs.
pub fn accept_files(hwnd: HWND, handler: FilesHandler) {
    FILES.with(|f| f.borrow_mut().insert(hwnd as isize, handler));
    let name = wide(FILES_PROPERTY);
    // SAFETY: `name` is NUL-terminated and outlives the call; the value is a number, not a pointer
    // that anybody follows. The property is removed when the window goes (WM_NCDESTROY).
    unsafe {
        SetPropW(hwnd, name.as_ptr(), std::ptr::without_provenance_mut(1));
    }
}

/// Give `files` to the impro window that was used last. `false` when there is none that takes them.
pub fn hand_over(files: &[PathBuf]) -> bool {
    unsafe extern "system" fn look(hwnd: HWND, found: LPARAM) -> i32 {
        let name = wide(FILES_PROPERTY);
        // SAFETY: EnumWindows passes live windows, and `found` as `hand_over` gave it.
        unsafe {
            if IsWindowVisible(hwnd) != 0 && !GetPropW(hwnd, name.as_ptr()).is_null() {
                *(found as *mut HWND) = hwnd;
                return 0;
            }
        }
        1
    }
    let mut target: HWND = std::ptr::null_mut();
    // The windows come from front to back, so the first one is the one used last.
    // SAFETY: `look` only runs during this call, while `target` lives.
    unsafe {
        EnumWindows(Some(look), std::ptr::from_mut(&mut target) as LPARAM);
    }
    if target.is_null() {
        return false;
    }
    let text = encode_files(files);
    let data = COPYDATASTRUCT {
        dwData: FILES_MESSAGE,
        cbData: std::mem::size_of_val(text.as_slice()) as u32,
        lpData: text.as_ptr().cast_mut().cast(),
    };
    let mut answer = 0usize;
    // SAFETY: the system copies `data` and `text`, which live until the call returns.
    let sent = unsafe {
        SendMessageTimeoutW(
            target,
            WM_COPYDATA,
            0,
            std::ptr::from_ref(&data) as LPARAM,
            SMTO_ABORTIFHUNG,
            ANSWER_MS,
            &mut answer,
        )
    };
    if sent == 0 || answer != 1 {
        return false;
    }
    // This process was just started by the person, so Windows lets it choose the front window.
    // SAFETY: plain calls; a window that has gone in the meantime makes them fail.
    unsafe {
        if IsIconic(target) != 0 {
            ShowWindowAsync(target, SW_RESTORE);
        }
        SetForegroundWindow(target);
    }
    true
}

/// Paths as UTF-16, each with a NUL behind it. Names that are not valid Unicode survive.
fn encode_files(files: &[PathBuf]) -> Vec<u16> {
    let units = |path: &PathBuf| {
        let units: Vec<u16> = path.as_os_str().encode_wide().collect();
        units.into_iter().chain(std::iter::once(0))
    };
    files.iter().flat_map(units).collect()
}

fn decode_files(text: &[u16]) -> Vec<PathBuf> {
    text.split(|unit| *unit == 0)
        .filter(|path| !path.is_empty())
        .map(|path| PathBuf::from(OsString::from_wide(path)))
        .filter(|path| path.is_absolute())
        .collect()
}

/// The files in a `WM_COPYDATA` message; `None` for a message of another program.
///
/// # Safety
/// `lparam` must be that of a `WM_COPYDATA` message that is being handled.
unsafe fn files_of(lparam: LPARAM) -> Option<Vec<PathBuf>> {
    // SAFETY: lParam points to a COPYDATASTRUCT for the time of the message (Win32 contract).
    let data = unsafe { &*(lparam as *const COPYDATASTRUCT) };
    if data.dwData != FILES_MESSAGE || data.lpData.is_null() {
        return None;
    }
    let mut text = vec![0u16; data.cbData as usize / 2];
    // SAFETY: the sender's buffer has `cbData` bytes, and `text` has room for as many. Copying
    // bytes asks nothing of its alignment.
    unsafe {
        std::ptr::copy_nonoverlapping(
            data.lpData.cast::<u8>(),
            text.as_mut_ptr().cast::<u8>(),
            text.len() * 2,
        );
    }
    Some(decode_files(&text))
}

/// The system menu (Restore, Move, Size, ...) at a point of the screen, as a right click on a native
/// caption shows it.
fn show_system_menu(hwnd: HWND, x: i32, y: i32) {
    // SAFETY: plain calls on a live window of this thread; the menu belongs to the window.
    unsafe {
        let menu = GetSystemMenu(hwnd, 0);
        if menu.is_null() {
            return;
        }
        let maximized = IsZoomed(hwnd) != 0;
        for (item, enabled) in [
            (SC_RESTORE, maximized),
            (SC_MOVE, !maximized),
            (SC_SIZE, !maximized),
            (SC_MINIMIZE, true),
            (SC_MAXIMIZE, !maximized),
            (SC_CLOSE, true),
        ] {
            let state = if enabled { MF_ENABLED } else { MF_GRAYED };
            EnableMenuItem(menu, item, MF_BYCOMMAND | state);
        }
        let flags = TPM_RETURNCMD | TPM_RIGHTBUTTON;
        let chosen = TrackPopupMenu(menu, flags, x, y, 0, hwnd, std::ptr::null());
        if chosen != 0 {
            PostMessageW(hwnd, WM_SYSCOMMAND, chosen as WPARAM, 0);
        }
    }
}

/// Height of the native top border (resize edge) at the system DPI, which is also how far a
/// maximised window reaches above the monitor.
fn top_border() -> i32 {
    // SAFETY: GetSystemMetrics only reads system values.
    unsafe { GetSystemMetrics(SM_CYSIZEFRAME) + GetSystemMetrics(SM_CXPADDEDBORDER) }
}

unsafe extern "system" fn caption_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    match message {
        // The default computes the client area inside the borders and below the caption; give
        // the caption's rows back to the client area. Maximised, the window reaches above the
        // monitor by its top border, which must stay out of sight.
        WM_NCCALCSIZE if wparam != 0 => {
            // SAFETY: with wParam TRUE, lParam points to an NCCALCSIZE_PARAMS (Win32 contract)
            // that stays valid for this call; it is only accessed through the raw pointer.
            let params = lparam as *mut NCCALCSIZE_PARAMS;
            let top = unsafe { (*params).rgrc[0].top };
            let result = unsafe { DefSubclassProc(hwnd, message, wparam, lparam) };
            let maximized = unsafe { IsZoomed(hwnd) } != 0;
            unsafe {
                (*params).rgrc[0].top = top + if maximized { top_border() } else { 0 };
            }
            result
        }
        WM_NCHITTEST => {
            let hit = unsafe { DefSubclassProc(hwnd, message, wparam, lparam) };
            // SAFETY: reads the style of a live window.
            let style = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) } as u32;
            // A window without a sizing frame (full screen) keeps the default answers.
            if style & WS_THICKFRAME == 0 {
                return hit;
            }
            let mut point = POINT {
                x: (lparam & 0xffff) as u16 as i16 as i32,
                y: ((lparam >> 16) & 0xffff) as u16 as i16 as i32,
            };
            let mut client = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            // SAFETY: both structures are live locals the calls fill in.
            unsafe {
                ScreenToClient(hwnd, &mut point);
                GetClientRect(hwnd, &mut client);
            }
            let maximized = unsafe { IsZoomed(hwnd) } != 0;
            let border = top_border();
            // The side borders keep the system's answer, turned into the corners near the top.
            if !maximized && point.y < border {
                if hit == HTLEFT as LRESULT {
                    return HTTOPLEFT as LRESULT;
                }
                if hit == HTRIGHT as LRESULT {
                    return HTTOPRIGHT as LRESULT;
                }
            }
            if hit != HTCLIENT as LRESULT {
                return hit;
            }
            let layout = CAPTIONS.with(|c| c.borrow().get(&(hwnd as isize)).cloned());
            let Some(layout) = layout else {
                return hit;
            };
            (match policy::hit_test(point.x, point.y, client.right, &layout, border, maximized) {
                Hit::Client => HTCLIENT,
                Hit::Caption => HTCAPTION,
                Hit::Top => HTTOP,
                Hit::TopLeft => HTTOPLEFT,
                Hit::TopRight => HTTOPRIGHT,
            }) as LRESULT
        }
        // impro's bar is a caption that the system does not draw, so its menu is left to impro.
        WM_NCRBUTTONDOWN if wparam == HTCAPTION as WPARAM => 0,
        WM_NCRBUTTONUP if wparam == HTCAPTION as WPARAM => {
            let x = (lparam & 0xffff) as u16 as i16 as i32;
            let y = ((lparam >> 16) & 0xffff) as u16 as i16 as i32;
            show_system_menu(hwnd, x, y);
            0
        }
        WM_COPYDATA => {
            let handler = FILES.with(|f| f.borrow().get(&(hwnd as isize)).cloned());
            // SAFETY: this is a WM_COPYDATA message.
            let files = handler.and_then(|h| unsafe { files_of(lparam) }.map(|files| (h, files)));
            match files {
                Some((handler, files)) => LRESULT::from(!files.is_empty() && handler(files)),
                None => unsafe { DefSubclassProc(hwnd, message, wparam, lparam) },
            }
        }
        WM_NCDESTROY => {
            CAPTIONS.with(|c| {
                c.borrow_mut().remove(&(hwnd as isize));
            });
            let handler = FILES.with(|f| f.borrow_mut().remove(&(hwnd as isize)));
            if handler.is_some() {
                let name = wide(FILES_PROPERTY);
                // SAFETY: removes what `accept_files` set; `name` outlives the call.
                unsafe {
                    RemovePropW(hwnd, name.as_ptr());
                }
            }
            // SAFETY: removes this procedure from the window it was installed on.
            unsafe {
                RemoveWindowSubclass(hwnd, Some(caption_proc), CAPTION_SUBCLASS);
                DefSubclassProc(hwnd, message, wparam, lparam)
            }
        }
        _ => unsafe { DefSubclassProc(hwnd, message, wparam, lparam) },
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn registry_dword(root: HKEY, subkey: &str, name: &str) -> Option<u32> {
    let (subkey, name) = (wide(subkey), wide(name));
    let mut data = 0u32;
    let mut size = std::mem::size_of::<u32>() as u32;
    // SAFETY: both names are NUL-terminated and outlive the call; `data` is a 4-byte buffer
    // whose length is passed in `size`; the type filter limits the result to REG_DWORD.
    let status = unsafe {
        RegGetValueW(
            root,
            subkey.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            std::ptr::from_mut(&mut data).cast(),
            &mut size,
        )
    };
    (status == ERROR_SUCCESS).then_some(data)
}

fn registry_string(root: HKEY, subkey: &str, name: &str) -> Option<String> {
    let (subkey, name) = (wide(subkey), wide(name));
    let mut buffer = [0u16; 64];
    let mut size = std::mem::size_of_val(&buffer) as u32;
    // SAFETY: as for `registry_dword`; `buffer` holds `size` bytes, and RegGetValueW writes a
    // NUL-terminated REG_SZ no longer than that or fails with an error code.
    let status = unsafe {
        RegGetValueW(
            root,
            subkey.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buffer.as_mut_ptr().cast(),
            &mut size,
        )
    };
    if status != ERROR_SUCCESS {
        return None;
    }
    let written = (size as usize / 2).min(buffer.len());
    let text = &buffer[..written];
    let end = text.iter().position(|&unit| unit == 0).unwrap_or(written);
    String::from_utf16(&text[..end]).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_survive_the_way_to_another_window() {
        let odd = OsString::from_wide(&[0x43, 0x3a, 0x5c, 0xd800, 0x78]);
        let files = vec![PathBuf::from(r"C:\a b\ü.md"), PathBuf::from(odd)];
        assert_eq!(decode_files(&encode_files(&files)), files);
        // Whatever another program sends: only whole paths count.
        assert!(decode_files(&wide("relative.txt")).is_empty());
        assert!(decode_files(&[]).is_empty());
    }
}
