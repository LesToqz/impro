//! Child-process spawning that behaves the same way on every platform.
use std::ffi::OsStr;
use std::process::{Command, Stdio};

/// `CREATE_NO_WINDOW`: do not allocate a console for a console-subsystem child.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// A [`Command`] for `program`. Standard input defaults to the null device on every
/// platform: a GUI process has no usable stdin to inherit (on Windows the handle can be
/// invalid, which makes some runtimes abort), and no caller wants a child reading the
/// parent's terminal. Callers that feed the child call `.stdin(..)` themselves. On Windows
/// the child is also created without a console window, so running `git` from the GUI
/// never flashes a terminal.
pub fn command(program: impl AsRef<OsStr>) -> Command {
    let mut command = Command::new(program);
    command.stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// Whether another program runs in the process `pid`, a shell for example. A console host, which
/// Windows adds by itself, does not count.
#[cfg(windows)]
pub fn has_children(pid: u32) -> bool {
    use windows_sys::Win32::{
        Foundation::{CloseHandle, INVALID_HANDLE_VALUE},
        System::Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
            TH32CS_SNAPPROCESS,
        },
    };
    // SAFETY: the snapshot is closed below, and the entry has the size the calls expect.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return true;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(snapshot, &mut entry) != 0;
        let mut found = false;
        while more && !found {
            if entry.th32ParentProcessID == pid && entry.th32ProcessID != pid {
                let end = entry.szExeFile.iter().position(|c| *c == 0);
                let name = &entry.szExeFile[..end.unwrap_or(entry.szExeFile.len())];
                found = !String::from_utf16_lossy(name).eq_ignore_ascii_case("conhost.exe");
            }
            more = Process32NextW(snapshot, &mut entry) != 0;
        }
        CloseHandle(snapshot);
        found
    }
}
/// Whether another program runs in the process `pid`, a shell for example.
#[cfg(unix)]
pub fn has_children(pid: u32) -> bool {
    let Ok(processes) = std::fs::read_dir("/proc") else {
        return true;
    };
    processes.flatten().any(|process| {
        std::fs::read_to_string(process.path().join("stat")).is_ok_and(|stat| {
            // "pid (name) state parent ...", and the name can contain anything.
            let rest = stat.rsplit_once(')').map_or("", |(_, rest)| rest);
            let mut fields = rest.split_whitespace();
            let state = fields.next();
            state != Some("Z") && fields.next().and_then(|p| p.parse().ok()) == Some(pid)
        })
    })
}

#[cfg(test)]
mod child_tests {
    use super::*;

    #[test]
    fn a_running_child_is_seen() {
        let mut child = if cfg!(windows) {
            command("ping").args(["-n", "30", "127.0.0.1"]).spawn()
        } else {
            command("sleep").arg("30").spawn()
        }
        .unwrap();
        assert!(has_children(std::process::id()));
        assert!(!has_children(child.id()));
        child.kill().unwrap();
        child.wait().unwrap();
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::process::Stdio;

    #[test]
    fn runs_the_program_with_arguments() {
        let out = command("sh")
            .args(["-c", "printf '%s' \"$0\"", "hello"])
            .output()
            .unwrap();
        assert!(out.status.success());
        assert_eq!(out.stdout, b"hello");
    }

    #[test]
    fn is_a_plain_command_on_unix() {
        let c = command("echo");
        assert_eq!(c.get_program(), "echo");
        assert_eq!(c.get_args().count(), 0);
        assert!(c.get_envs().next().is_none());
    }

    #[test]
    fn stdin_defaults_to_the_null_device() {
        // A plain `spawn` would inherit the parent's stdin; `cat` must see end-of-file at once.
        let child = command("cat").stdout(Stdio::piped()).spawn().unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success());
        assert!(out.stdout.is_empty());
    }

    #[test]
    fn stdin_can_be_overridden_by_the_caller() {
        use std::io::Write;
        let mut child = command("cat")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(b"fed").unwrap();
        let out = child.wait_with_output().unwrap();
        assert_eq!(out.stdout, b"fed");
    }

    #[test]
    fn missing_program_is_an_error_not_a_panic() {
        assert!(command("impro-no-such-program-xyz").output().is_err());
    }
}
