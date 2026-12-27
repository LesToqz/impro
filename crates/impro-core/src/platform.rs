//! Per-user directories with platform conventions, kept free of GTK/GLib.
//!
//! Unix follows XDG (`XDG_CONFIG_HOME`, else `~/.config`); Windows uses `%APPDATA%`
//! (the roaming profile), falling back to `%USERPROFILE%\AppData\Roaming`. What can be made
//! again goes to `XDG_CACHE_HOME`, else `~/.cache`, or to `%LOCALAPPDATA%`. The lookups
//! take an environment getter so both rules are unit-testable on any host.
use std::ffi::OsString;
use std::path::{Path, PathBuf};

fn non_empty(get: &impl Fn(&str) -> Option<OsString>, key: &str) -> Option<OsString> {
    get(key).filter(|v| !v.is_empty())
}

/// Home directory exactly as the Unix code has always read it: `$HOME`, even if empty.
#[cfg_attr(windows, allow(dead_code))]
fn unix_home_dir(get: &impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    get("HOME").map(PathBuf::from)
}

/// `%USERPROFILE%`, then `$HOME` (set by MSYS2/Git-bash style shells).
#[cfg_attr(not(windows), allow(dead_code))]
fn windows_home_dir(get: &impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    non_empty(get, "USERPROFILE")
        .or_else(|| non_empty(get, "HOME"))
        .map(PathBuf::from)
}

#[cfg_attr(windows, allow(dead_code))]
fn unix_config_root(get: &impl Fn(&str) -> Option<OsString>) -> PathBuf {
    non_empty(get, "XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            unix_home_dir(get)
                .unwrap_or_else(|| PathBuf::from("."))
                .join(".config")
        })
}

#[cfg_attr(not(windows), allow(dead_code))]
fn windows_config_root(get: &impl Fn(&str) -> Option<OsString>) -> PathBuf {
    non_empty(get, "APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            windows_home_dir(get)
                .unwrap_or_else(|| PathBuf::from("."))
                .join("AppData")
                .join("Roaming")
        })
}

#[cfg_attr(windows, allow(dead_code))]
fn unix_cache_root(get: &impl Fn(&str) -> Option<OsString>) -> PathBuf {
    non_empty(get, "XDG_CACHE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            unix_home_dir(get)
                .unwrap_or_else(|| PathBuf::from("."))
                .join(".cache")
        })
}

#[cfg_attr(not(windows), allow(dead_code))]
fn windows_cache_root(get: &impl Fn(&str) -> Option<OsString>) -> PathBuf {
    non_empty(get, "LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            windows_home_dir(get)
                .unwrap_or_else(|| PathBuf::from("."))
                .join("AppData")
                .join("Local")
        })
}

fn env(key: &str) -> Option<OsString> {
    std::env::var_os(key)
}

/// The user's home directory (`$HOME`; on Windows `%USERPROFILE%`, then `$HOME`).
pub fn home_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    return windows_home_dir(&env);
    #[cfg(not(windows))]
    return unix_home_dir(&env);
}

/// The directory that holds per-application config directories.
pub fn config_root() -> PathBuf {
    #[cfg(windows)]
    return windows_config_root(&env);
    #[cfg(not(windows))]
    return unix_config_root(&env);
}

/// The directory that holds per-application folders for what can be made or fetched again, on this
/// computer only (not in a roaming profile).
pub fn cache_root() -> PathBuf {
    #[cfg(windows)]
    return windows_cache_root(&env);
    #[cfg(not(windows))]
    return unix_cache_root(&env);
}

/// Expands a leading `~` / `~/…` (and `~\…` on Windows) with [`home_dir`]; any other
/// input, or a missing home directory, is returned unchanged.
pub fn expand_tilde(path: &Path) -> PathBuf {
    expand_tilde_with(home_dir(), path)
}

fn expand_tilde_with(home: Option<PathBuf>, path: &Path) -> PathBuf {
    let Some(home) = home else {
        return path.to_path_buf();
    };
    match path.strip_prefix("~") {
        Ok(rest) => home.join(rest),
        Err(_) => path.to_path_buf(),
    }
}

/// Fonts of Windows for scripts that the usual ones lack: Indian scripts, Korean, Thai, Japanese,
/// Chinese, Ethiopic, Burmese, symbols and emoji. Pango does not find them there by itself and draws
/// boxes with numbers. Elsewhere fontconfig does the searching.
macro_rules! fallback_families {
    () => {
        "Nirmala UI,Malgun Gothic,Leelawadee UI,Yu Gothic UI,Microsoft YaHei UI,Ebrima,\
         Myanmar Text,Segoe UI Symbol,Segoe UI Emoji"
    };
}
/// `family` followed by the fonts for what it lacks (Pango syntax, comma separated).
pub fn with_fallbacks(family: &str) -> String {
    if cfg!(windows) {
        format!("{family},{}", fallback_families!())
    } else {
        family.to_owned()
    }
}

/// Default family list (Pango syntax, comma separated) for terminals and code. On Windows Pango
/// resolves the generic `Monospace` to Courier New; Windows' own console and editor fonts read
/// better and match other Windows software (Cascadia Mono ships with recent Windows and Windows
/// Terminal, Consolas with every supported Windows). MS Gothic has the Japanese letters exactly two
/// columns wide.
pub const MONOSPACE_FAMILY: &str = if cfg!(windows) {
    concat!(
        "Cascadia Mono,Consolas,Courier New,MS Gothic,",
        fallback_families!()
    )
} else {
    "Monospace"
};

/// Default family for running text outside the chrome (notes). On Windows the generic
/// `sans-serif` resolves to Arial; the system's interface font is Segoe UI.
pub const SANS_FAMILY: &str = if cfg!(windows) {
    concat!("Segoe UI,", fallback_families!())
} else {
    "sans-serif"
};

/// `std::fs::canonicalize` without the Windows verbatim prefix where the plain path names the
/// same file: what the application shows, stores and hands to other programs.
///
/// On Windows `canonicalize` returns `\\?\C:\...` (or `\\?\UNC\server\share\...`). Many programs
/// mishandle that spelling: Windows PowerShell started in such a directory shows its prompt as
/// `Microsoft.PowerShell.Core\FileSystem::\\?\C:\...`, `cmd.exe` refuses UNC-style working
/// directories, and the path reads oddly in titles and dialogs. On other platforms this is
/// exactly `std::fs::canonicalize`.
pub fn canonicalize(path: impl AsRef<Path>) -> std::io::Result<PathBuf> {
    std::fs::canonicalize(path).map(|p| simplified(&p))
}

/// [`canonicalize`]'s prefix removal on its own, for paths that are already absolute.
pub fn simplified(path: &Path) -> PathBuf {
    #[cfg(windows)]
    if let Some(plain) = path.to_str().and_then(simplify_verbatim) {
        return PathBuf::from(plain);
    }
    path.to_path_buf()
}

/// The plain spelling of a verbatim Windows path when it means the same thing, else `None`.
///
/// Only drive (`\\?\C:\...`) and UNC (`\\?\UNC\server\share\...`) paths qualify, and only when
/// the plain form stays under `MAX_PATH` and no component is one Win32 path parsing would alter:
/// a reserved device name (`CON`, `NUL`, `COM1`, ...), a name ending in a dot or a space, `.` or
/// `..`, or one with characters a plain path cannot carry. Pure, so every host can test it.
#[cfg_attr(not(windows), allow(dead_code))]
fn simplify_verbatim(text: &str) -> Option<String> {
    const MAX_PATH: usize = 260;
    let (plain, components) = if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        let plain = format!(r"\\{rest}");
        let mut parts = rest.split('\\');
        let (server, share) = (parts.next()?, parts.next()?);
        if server.is_empty() || share.is_empty() {
            return None;
        }
        (plain, rest.to_owned())
    } else {
        let rest = text.strip_prefix(r"\\?\")?;
        let bytes = rest.as_bytes();
        let drive = bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && bytes[2] == b'\\';
        if !drive {
            return None;
        }
        (rest.to_owned(), rest[3..].to_owned())
    };
    if plain.len() >= MAX_PATH {
        return None;
    }
    let safe = components
        .split('\\')
        .filter(|part| !part.is_empty())
        .all(|part| {
            !is_device_name(part)
                && part != "."
                && part != ".."
                && !part.ends_with('.')
                && !part.ends_with(' ')
                && !part
                    .chars()
                    .any(|c| c < ' ' || matches!(c, '<' | '>' | ':' | '"' | '/' | '|' | '?' | '*'))
        });
    safe.then_some(plain)
}

/// Names Windows keeps for devices, in any case and with any ending (`CON`, `nul.txt`, `COM1`).
fn is_device_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end();
    let upper = stem.to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || ((upper.starts_with("COM") || upper.starts_with("LPT"))
        && upper.len() == 4
        && matches!(upper.as_bytes()[3], b'1'..=b'9'))
}

/// Why this system cannot keep a file under `name`, in words for the user, else `None`.
pub(crate) fn name_problem(name: &str) -> Option<String> {
    if cfg!(windows) {
        windows_name_problem(name)
    } else {
        None
    }
}

/// [`name_problem`] on Windows.
///
/// Windows itself refuses only some of these. `a:b` makes an empty file `a` with a hidden part,
/// `..\a` lands in the folder above, and `a.` turns into `a`. Pure, so every host can test it.
fn windows_name_problem(name: &str) -> Option<String> {
    const REFUSED: &str = r#"\ / : * ? " < > |"#;
    if let Some(c) = name.chars().find(|c| *c != ' ' && REFUSED.contains(*c)) {
        return Some(format!(
            "A name cannot contain '{c}'. Windows does not allow {REFUSED} in names."
        ));
    }
    if name.chars().any(|c| c < ' ') {
        return Some("A name cannot contain control characters.".into());
    }
    if name.ends_with(['.', ' ']) {
        return Some("A name cannot end with a dot or a space.".into());
    }
    is_device_name(name)
        .then(|| format!("Windows keeps the name '{name}' for a device. Choose another one."))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn getter(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<OsString> {
        let map: HashMap<String, OsString> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), OsString::from(v)))
            .collect();
        move |key| map.get(key).cloned()
    }

    #[test]
    fn unix_prefers_xdg_then_home_then_dot() {
        let env = getter(&[("XDG_CONFIG_HOME", "/x"), ("HOME", "/h")]);
        assert_eq!(unix_config_root(&env), PathBuf::from("/x"));
        let env = getter(&[("XDG_CONFIG_HOME", ""), ("HOME", "/h")]);
        assert_eq!(unix_config_root(&env), PathBuf::from("/h/.config"));
        assert_eq!(unix_config_root(&getter(&[])), PathBuf::from("./.config"));
    }

    #[test]
    fn windows_prefers_appdata_then_userprofile() {
        let env = getter(&[
            ("APPDATA", "C:/Users/a/AppData/Roaming"),
            ("USERPROFILE", "C:/u"),
        ]);
        assert_eq!(
            windows_config_root(&env),
            PathBuf::from("C:/Users/a/AppData/Roaming")
        );
        let env = getter(&[("APPDATA", ""), ("USERPROFILE", "C:/u")]);
        assert_eq!(
            windows_config_root(&env),
            PathBuf::from("C:/u").join("AppData").join("Roaming")
        );
        assert_eq!(
            windows_config_root(&getter(&[])),
            PathBuf::from(".").join("AppData").join("Roaming")
        );
    }

    #[test]
    fn caches_stay_on_this_computer() {
        let env = getter(&[("XDG_CACHE_HOME", "/c"), ("HOME", "/h")]);
        assert_eq!(unix_cache_root(&env), PathBuf::from("/c"));
        let env = getter(&[("XDG_CACHE_HOME", ""), ("HOME", "/h")]);
        assert_eq!(unix_cache_root(&env), PathBuf::from("/h/.cache"));
        assert_eq!(unix_cache_root(&getter(&[])), PathBuf::from("./.cache"));
        let env = getter(&[
            ("LOCALAPPDATA", "C:/Users/a/AppData/Local"),
            ("APPDATA", "C:/Users/a/AppData/Roaming"),
        ]);
        assert_eq!(
            windows_cache_root(&env),
            PathBuf::from("C:/Users/a/AppData/Local")
        );
        let env = getter(&[("LOCALAPPDATA", ""), ("USERPROFILE", "C:/u")]);
        assert_eq!(
            windows_cache_root(&env),
            PathBuf::from("C:/u").join("AppData").join("Local")
        );
    }

    #[test]
    fn windows_home_falls_back_to_home() {
        let env = getter(&[("USERPROFILE", ""), ("HOME", "C:/msys/home/a")]);
        assert_eq!(
            windows_home_dir(&env),
            Some(PathBuf::from("C:/msys/home/a"))
        );
        assert_eq!(windows_home_dir(&getter(&[])), None);
    }

    #[test]
    fn unix_home_is_taken_verbatim() {
        assert_eq!(
            unix_home_dir(&getter(&[("HOME", "")])),
            Some(PathBuf::new())
        );
        assert_eq!(unix_home_dir(&getter(&[])), None);
    }

    #[test]
    fn tilde_expands_only_as_a_whole_leading_component() {
        let home = Some(PathBuf::from("/h"));
        let expand = |p: &str| expand_tilde_with(home.clone(), Path::new(p));
        assert_eq!(expand("~"), PathBuf::from("/h"));
        assert_eq!(expand("~/a/b"), PathBuf::from("/h/a/b"));
        assert_eq!(expand("~other/a"), PathBuf::from("~other/a"));
        assert_eq!(expand("/a/~"), PathBuf::from("/a/~"));
        assert_eq!(
            expand_tilde_with(None, Path::new("~/a")),
            PathBuf::from("~/a")
        );
    }

    #[test]
    fn verbatim_drive_and_unc_paths_lose_the_prefix() {
        let plain = |p: &str| simplify_verbatim(p);
        assert_eq!(
            plain(r"\\?\C:\Users\me\Projects\impro").as_deref(),
            Some(r"C:\Users\me\Projects\impro")
        );
        assert_eq!(plain(r"\\?\C:\").as_deref(), Some(r"C:\"));
        assert_eq!(plain(r"\\?\d:\a b\c.txt").as_deref(), Some(r"d:\a b\c.txt"));
        assert_eq!(
            plain(r"\\?\UNC\server\share\dir").as_deref(),
            Some(r"\\server\share\dir")
        );
        assert_eq!(
            plain(r"\\?\UNC\server\share").as_deref(),
            Some(r"\\server\share")
        );
    }

    #[test]
    fn paths_that_win32_would_reinterpret_stay_verbatim() {
        for path in [
            r"\\?\C:\a\CON",
            r"\\?\C:\a\nul.txt",
            r"\\?\C:\a\com1",
            r"\\?\C:\a\LPT9.log",
            r"\\?\C:\a\trailing.",
            r"\\?\C:\a\trailing ",
            r"\\?\C:\a\..\b",
            r"\\?\C:\a\.\b",
            r"\\?\C:\a\b?c",
            r"\\?\Volume{0b1c}\dir",
            r"\\?\GLOBALROOT\Device\x",
            r"\\?\UNC\server",
            r"\\?\UNC\\share",
            r"C:\already\plain",
            r"\\server\share",
            "",
        ] {
            assert_eq!(simplify_verbatim(path), None, "{path}");
        }
        assert!(simplify_verbatim(r"\\?\C:\a\com10").is_some());
        assert!(simplify_verbatim(r"\\?\C:\a\console").is_some());
        assert!(simplify_verbatim(r"\\?\C:\a\.git").is_some());
    }

    #[test]
    fn names_windows_cannot_keep_are_explained() {
        for name in [
            "a.txt",
            ".git",
            "a b",
            "\u{3bb}.py",
            "com10",
            "console.log",
            "a.b.c",
            "-",
            "a'b",
        ] {
            assert_eq!(windows_name_problem(name), None, "{name}");
        }
        for (name, reason) in [
            ("Meeting: Monday.md", "':'"),
            (r"..\escaped.txt", r"'\'"),
            ("a/b", "'/'"),
            ("what?.txt", "'?'"),
            ("a*b", "'*'"),
            ("\"a\"", "'\"'"),
            ("<a>", "'<'"),
            ("a|b", "'|'"),
            ("a\tb", "control"),
            ("dotted.", "end with a dot"),
            ("..", "end with a dot"),
            ("spaced ", "end with a dot or a space"),
            ("con", "'con' for a device"),
            ("NUL.txt", "'NUL.txt' for a device"),
            ("Lpt1.md", "for a device"),
        ] {
            let problem = windows_name_problem(name).unwrap_or_default();
            assert!(problem.contains(reason), "{name}: {problem}");
        }
    }

    #[test]
    fn long_paths_keep_the_prefix() {
        // MAX_PATH (260) counts the terminating NUL, so a plain path holds 259 characters.
        let long = format!(r"\\?\C:\{}", "a".repeat(257));
        assert_eq!(simplify_verbatim(&long), None);
        let fits = format!(r"\\?\C:\{}", "a".repeat(256));
        assert_eq!(simplify_verbatim(&fits).map(|p| p.len()), Some(259));
    }

    #[test]
    fn canonicalize_matches_std_apart_from_the_prefix() {
        let dir = std::env::temp_dir();
        let ours = canonicalize(&dir).unwrap();
        let theirs = std::fs::canonicalize(&dir).unwrap();
        assert_eq!(ours, simplified(&theirs));
        #[cfg(windows)]
        assert!(!ours.to_string_lossy().starts_with(r"\\?\"));
        #[cfg(not(windows))]
        assert_eq!(ours, theirs);
    }
}
