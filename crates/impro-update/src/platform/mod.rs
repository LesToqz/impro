//! What each operating system brings: HTTPS with the system's proxy settings and certificate checks,
//! the start of an installer, and the browser.
#[cfg(unix)]
mod unix;
#[cfg(unix)]
pub use unix::{launcher, open_page, WebNetwork};
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::{launcher, open_page, WebNetwork};

/// How impro names itself to a server. A request says nothing else about who sends it.
const USER_AGENT: &str = "impro";
/// How long a server may take to answer, or to send the next bytes.
const TIMEOUT_SECONDS: u32 = 15;
