//! Pure application logic; this crate deliberately has no GTK/GIO dependency.
pub mod fsops;
pub mod identity;
pub mod notes;
pub mod perf;
#[path = "exec.rs"]
pub mod platform;
pub mod process;
pub mod settings;
pub mod text;
pub mod textfile;
pub mod themes;
pub mod walk;
pub fn init() {}
