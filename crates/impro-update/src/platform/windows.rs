//! WinHTTP, and the shell for installers and pages.
use super::{TIMEOUT_SECONDS, USER_AGENT};
use crate::updater::{Launch, Launcher, Network, Reply, Sink, Stop};
use std::{
    ffi::{c_void, OsStr},
    os::windows::ffi::OsStrExt,
    path::Path,
    ptr::{from_mut, from_ref, null, null_mut},
    sync::{atomic::Ordering, Mutex, MutexGuard},
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, GetLastError, ERROR_CANCELLED, WAIT_TIMEOUT},
    Networking::WinHttp::{
        WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders,
        WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetOption,
        WinHttpSetTimeouts, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_DISABLE_COOKIES,
        WINHTTP_FLAG_ESCAPE_DISABLE, WINHTTP_FLAG_SECURE, WINHTTP_OPTION_DISABLE_FEATURE,
        WINHTTP_OPTION_REDIRECT_POLICY, WINHTTP_OPTION_REDIRECT_POLICY_NEVER,
        WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_LOCATION, WINHTTP_QUERY_STATUS_CODE,
    },
    System::{
        Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE},
        Threading::{GetExitCodeProcess, WaitForSingleObject},
    },
    UI::{
        Shell::{
            ShellExecuteExW, ShellExecuteW, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC,
            SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
        },
        WindowsAndMessaging::SW_SHOWNORMAL,
    },
};

fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain(Some(0)).collect()
}

// --- The network ----------------------------------------------------------------------------

/// How long a server may take to accept a connection, in milliseconds; WinHTTP makes it 8 seconds.
/// Less than for an answer: this is what one dead server among several costs before the next one is
/// tried. The secure handshake is not part of it.
const CONNECT_TIMEOUT: i32 = 5000;

/// A WinHTTP handle, closed when it is dropped.
struct Handle(*mut c_void);

// SAFETY: WinHTTP handles may be used and closed from any thread.
unsafe impl Send for Handle {}

impl Handle {
    fn new(raw: *mut c_void) -> Option<Self> {
        (!raw.is_null()).then_some(Self(raw))
    }

    fn set_option(&self, option: u32, value: u32) -> bool {
        // SAFETY: `value` is a live DWORD, the type of the options used here, and is copied.
        let set = unsafe {
            WinHttpSetOption(
                self.0,
                option,
                from_ref(&value).cast(),
                size_of::<u32>() as u32,
            )
        };
        set != 0
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle is open: this value owns it and closes it only here.
        unsafe { WinHttpCloseHandle(self.0) };
    }
}

/// The parts of an address that WinHTTP wants one by one. The rest of the address stays as it is: a
/// redirect's is signed, and taking it further apart could change it.
#[derive(Debug, PartialEq, Eq)]
struct Address<'a> {
    secure: bool,
    host: &'a str,
    port: u16,
    path: &'a str,
}

fn address(url: &str) -> Option<Address<'_>> {
    let (secure, rest) = match url.strip_prefix("https://") {
        Some(rest) => (true, rest),
        None => (false, url.strip_prefix("http://")?),
    };
    let (server, path) = rest.split_at(rest.find('/')?);
    let (host, port) = match server.split_once(':') {
        Some((host, port)) => (host, port.parse().ok()?),
        None => (server, if secure { 443 } else { 80 }),
    };
    (!host.is_empty()).then_some(Address {
        secure,
        host,
        port,
        path,
    })
}

/// HTTPS through WinHTTP.
#[derive(Default)]
pub struct WebNetwork {
    /// The request under way. Whoever takes it out closes it.
    request: Mutex<Option<Handle>>,
}

impl WebNetwork {
    fn request(&self) -> MutexGuard<'_, Option<Handle>> {
        self.request.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Send the request and read its answer. Any call fails once `cancel` has closed the handle.
    fn transfer(request: *mut c_void, sink: Sink<'_>) -> Option<Reply> {
        // SAFETY: the request is open, or closed by `cancel`, which WinHTTP reports as an error; no
        // headers and no body are passed.
        let answered = unsafe {
            WinHttpSendRequest(request, null(), 0, null(), 0, 0, 0) != 0
                && WinHttpReceiveResponse(request, null_mut()) != 0
        };
        if !answered {
            return None;
        }
        let reply = Reply {
            status: status_of(request)?,
            location: location_of(request),
        };
        let mut buffer = vec![0_u8; 1 << 15];
        let mut more = reply.status == 200;
        while more {
            let mut read = 0;
            // SAFETY: `buffer` has the length that is passed, and `read` is a live DWORD.
            let went = unsafe {
                WinHttpReadData(
                    request,
                    buffer.as_mut_ptr().cast(),
                    buffer.len() as u32,
                    &mut read,
                ) != 0
            };
            more = went && read > 0 && sink(&buffer[..read as usize]);
        }
        Some(reply)
    }
}

fn status_of(request: *mut c_void) -> Option<u32> {
    let (mut status, mut size) = (0_u32, size_of::<u32>() as u32);
    // SAFETY: with FLAG_NUMBER the status is written as one DWORD into `status`, whose size is
    // passed; the name and the index are optional.
    let known = unsafe {
        WinHttpQueryHeaders(
            request,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            from_mut(&mut status).cast(),
            &mut size,
            null_mut(),
        )
    };
    (known != 0).then_some(status)
}

/// Where a redirect leads, or nothing.
fn location_of(request: *mut c_void) -> String {
    let query = |buffer: *mut u16, bytes: &mut u32| {
        // SAFETY: `buffer` holds `bytes` bytes, or is null to ask for the size.
        unsafe {
            WinHttpQueryHeaders(
                request,
                WINHTTP_QUERY_LOCATION,
                null(),
                buffer.cast(),
                bytes,
                null_mut(),
            ) != 0
        }
    };
    let mut bytes = 0;
    query(null_mut(), &mut bytes); // fails, and says how much room it needs
    let mut buffer = vec![0_u16; bytes as usize / 2];
    if buffer.is_empty() || !query(buffer.as_mut_ptr(), &mut bytes) {
        return String::new();
    }
    // The size leaves out the NUL at the end now.
    String::from_utf16_lossy(&buffer[..(bytes as usize / 2).min(buffer.len())])
}

impl Network for WebNetwork {
    fn get(&self, url: &str, stop: &Stop, sink: Sink<'_>) -> Option<Reply> {
        let address = address(url)?;
        let timeout = TIMEOUT_SECONDS as i32 * 1000;
        // SAFETY: every string is NUL-terminated and outlives its call; the handles are checked and
        // closed after the request, in the opposite order.
        let session = Handle::new(unsafe {
            WinHttpOpen(
                wide(USER_AGENT).as_ptr(),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                null(),
                null(),
                0,
            )
        })?;
        // SAFETY: plain call on an open handle.
        unsafe { WinHttpSetTimeouts(session.0, timeout, CONNECT_TIMEOUT, timeout, timeout) };
        // SAFETY: as above.
        let connection = Handle::new(unsafe {
            WinHttpConnect(session.0, wide(address.host).as_ptr(), address.port, 0)
        })?;
        let secure = if address.secure {
            WINHTTP_FLAG_SECURE
        } else {
            0
        };
        // SAFETY: as above.
        let request = Handle::new(unsafe {
            WinHttpOpenRequest(
                connection.0,
                wide("GET").as_ptr(),
                wide(address.path).as_ptr(),
                null(),
                null(),
                null(),
                WINHTTP_FLAG_ESCAPE_DISABLE | secure,
            )
        })?;
        if !request.set_option(
            WINHTTP_OPTION_REDIRECT_POLICY,
            WINHTTP_OPTION_REDIRECT_POLICY_NEVER,
        ) || !request.set_option(WINHTTP_OPTION_DISABLE_FEATURE, WINHTTP_DISABLE_COOKIES)
        {
            return None;
        }
        let raw = request.0;
        {
            let mut current = self.request();
            // `cancel` comes after `stop`: it either finds the request here, or this sees `stop`.
            if stop.load(Ordering::SeqCst) {
                return None;
            }
            *current = Some(request);
        }
        let reply = Self::transfer(raw, sink);
        let request = self.request().take();
        drop(request); // before the connection and the session it belongs to
        reply
    }

    fn cancel(&self) {
        let request = self.request().take();
        drop(request); // which ends the call that is waiting on it
    }
}

// --- The shell ------------------------------------------------------------------------------

/// Installers are Windows programs.
pub fn launcher() -> Option<Launcher> {
    Some(Box::new(launch))
}

/// Open the installer as a double-click would, and stay with it: it asks Windows for the
/// administrator's permission itself where it needs that, and only its end tells how it went.
fn launch(installer: &Path, window: isize, stop: &Stop, opened: &dyn Fn()) -> Launch {
    let file = wide(installer);
    // Not the folder impro was started in, which could be anyone's project.
    let folder = wide(installer.parent().unwrap_or(installer));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI | SEE_MASK_NOCLOSEPROCESS,
        hwnd: window as *mut c_void,
        lpFile: file.as_ptr(),
        lpDirectory: folder.as_ptr(),
        nShow: SW_SHOWNORMAL,
        ..Default::default()
    };
    // SAFETY: COM is set up for this thread as ShellExecuteEx wants it, and given back below only
    // when it was. The strings are NUL-terminated and outlive the call.
    let (started, error) = unsafe {
        let com = CoInitializeEx(
            null(),
            (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
        );
        let started = ShellExecuteExW(&mut info) != 0;
        let error = GetLastError();
        if com >= 0 {
            CoUninitialize();
        }
        (started, error)
    };
    if !started {
        return if error == ERROR_CANCELLED {
            Launch::Closed
        } else {
            Launch::Failed
        };
    }
    opened();
    let process = info.hProcess;
    if process.is_null() {
        return Launch::Closed; // nothing to follow: it can be started again
    }
    let mut code = 1; // 0 once the installer has done its work
                      // SAFETY: SEE_MASK_NOCLOSEPROCESS makes the process handle this function's own; it is open
                      // until it is closed here, once.
    unsafe {
        while !stop.load(Ordering::SeqCst) && WaitForSingleObject(process, 50) == WAIT_TIMEOUT {}
        GetExitCodeProcess(process, &mut code);
        CloseHandle(process);
    }
    if code == 0 {
        Launch::Done
    } else {
        Launch::Closed
    }
}

/// Open a page in the browser; false when Windows could not.
pub fn open_page(url: &str, _parent: Option<&gtk::Window>) -> bool {
    // SAFETY: the strings are NUL-terminated and outlive the call; everything else is optional.
    let result = unsafe {
        ShellExecuteW(
            null_mut(),
            wide("open").as_ptr(),
            wide(url).as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        )
    };
    result as isize > 32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_taken_apart_no_further_than_needed() {
        let parts = |url| address(url).map(|a| (a.secure, a.host, a.port, a.path));
        assert_eq!(
            parts("https://api.github.com/repos/LesToqz/impro/releases/latest"),
            Some((
                true,
                "api.github.com",
                443,
                "/repos/LesToqz/impro/releases/latest"
            ))
        );
        assert_eq!(
            parts("https://files.example/a%2Bb/c?sig=x%3D&next=https://y/"),
            Some((
                true,
                "files.example",
                443,
                "/a%2Bb/c?sig=x%3D&next=https://y/"
            ))
        );
        assert_eq!(
            parts("http://127.0.0.1:8080/"),
            Some((false, "127.0.0.1", 8080, "/"))
        );
        for url in [
            "",
            "https://",
            "https:///x",
            "https://host",
            "ftp://host/",
            "file:///C:/x",
            "https://host:port/",
            "https://host:99999/",
        ] {
            assert_eq!(parts(url), None, "{url}");
        }
    }
}
