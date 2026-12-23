//! In-app updates from the GitHub releases of this repository. There is no server of our own and no
//! account: publishing a release is what offers it to everyone.
//!
//! ```text
//! release on GitHub (tag v<version>, file impro-<version>-x64-setup.exe)
//!    |   GitHub works out the file's size and SHA-256
//!    v
//! api.github.com/repos/LesToqz/impro/releases/latest     asked once a day, or by a click on the icon
//!    |   newer than the running version? the right file, address, size and digest?
//!    v
//! the icon lights up  ->  popup: What's new, Update now
//!    |   Update now asks GitHub again, then downloads
//!    v
//! %LOCALAPPDATA%\impro\updates\impro-<version>-x64-setup.exe     kept only when size and digest match
//!    |   Start installer: checked once more and held, so that nothing can replace it
//!    v
//! the installer  ->  the person closes impro and goes on
//! ```
//!
//! - [`release`]: which version is newer, and what GitHub's answer means. Pure.
//! - [`Updater`]: the steps from a look to an installed version, on one thread. No GTK; everything it
//!   needs from outside comes with its [`Setup`], so tests use neither the network nor the clock.
//! - [`platform`]: HTTPS, installers and the browser. On Linux there is no installer to start: a
//!   newer version is found and pointed out, and its page says how to get it.
//! - [`UpdatePanel`]: the popup. The icon that opens it belongs to `impro-chrome`'s title bar, and
//!   `impro` puts the two together.
//!
//! Rules to keep: run nothing whose size and SHA-256 are not the release's; take it from this
//! repository's release address over HTTPS alone; download and start nothing until the person says
//! so; never work on GTK's thread; let a closing window go at once, whatever is under way.
mod panel;
pub mod platform;
pub mod release;
mod updater;
mod view;

pub use panel::{css, init, news_of, UpdatePanel, WIDTH};
pub use release::{is_newer, Installer, Release, RELEASE_PAGE};
pub use updater::{
    is_intact, Launch, Launcher, Memory, Network, Remembered, Reply, Setup, Sink, Step, Stop,
    Updater,
};
pub use view::{describe, Action, View};
