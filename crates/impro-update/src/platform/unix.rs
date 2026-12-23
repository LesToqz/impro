//! libsoup, which the Git pages' WebKitGTK already brings along. There is no installer to start:
//! releases are built from source or installed with the system's own tools, so a newer version is
//! only pointed out.
use super::{TIMEOUT_SECONDS, USER_AGENT};
use crate::updater::{Launcher, Network, Reply, Sink, Stop};
use gio::prelude::*;
use soup::prelude::*;
use std::sync::{atomic::Ordering, Mutex, MutexGuard};

/// HTTPS through libsoup.
#[derive(Default)]
pub struct WebNetwork {
    /// Ends the request under way.
    request: Mutex<Option<gio::Cancellable>>,
}

impl WebNetwork {
    fn request(&self) -> MutexGuard<'_, Option<gio::Cancellable>> {
        self.request.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn transfer(url: &str, request: &gio::Cancellable, sink: Sink<'_>) -> Option<Reply> {
        let message = soup::Message::new("GET", url).ok()?;
        message.set_flags(soup::MessageFlags::NO_REDIRECT);
        // A session of its own for every request: it keeps no cookies and belongs to this thread.
        let session = soup::Session::builder()
            .user_agent(USER_AGENT)
            .timeout(TIMEOUT_SECONDS)
            .build();
        let body = session.send(&message, Some(request)).ok()?;
        let status = message.status_code();
        let location = message
            .response_headers()
            .and_then(|headers| headers.one("Location"))
            .map(String::from)
            .unwrap_or_default();
        let mut buffer = vec![0_u8; 1 << 15];
        let mut more = status == 200;
        while more {
            let read = body.read(&mut buffer[..], Some(request)).unwrap_or(0);
            more = read > 0 && sink(&buffer[..read]);
        }
        Some(Reply { status, location })
    }
}

impl Network for WebNetwork {
    fn get(&self, url: &str, stop: &Stop, sink: Sink<'_>) -> Option<Reply> {
        let request = gio::Cancellable::new();
        {
            let mut current = self.request();
            // `cancel` comes after `stop`: it either finds the request here, or this sees `stop`.
            if stop.load(Ordering::SeqCst) {
                return None;
            }
            *current = Some(request.clone());
        }
        let reply = Self::transfer(url, &request, sink);
        self.request().take();
        reply
    }

    fn cancel(&self) {
        let request = self.request().take();
        if let Some(request) = request {
            request.cancel();
        }
    }
}

pub fn launcher() -> Option<Launcher> {
    None
}

/// Open a page in the browser; false when the desktop could not.
pub fn open_page(url: &str, parent: Option<&gtk::Window>) -> bool {
    gtk::show_uri_on_window(parent, url, 0).is_ok()
}
