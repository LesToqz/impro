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

/// Whether another program runs in the process `pid`, a shell for example. True when the system does
/// not say.
pub fn has_children(pid: u32) -> bool {
    children(pid).is_none_or(|names| !names.is_empty())
}
/// The names of the programs that run in the process `pid`, a shell for example.
pub fn child_programs(pid: u32) -> Vec<String> {
    children(pid).unwrap_or_default()
}
/// The program in front in the terminal of the shell `pid`: the shell, or what was started last in
/// it.
#[cfg(windows)]
pub fn front_program(pid: u32) -> Option<String> {
    let all = processes()?;
    let mut front = all.iter().find(|process| process.0 == pid)?;
    while let Some(child) = started_by(&all, front.0).pop() {
        front = child;
    }
    Some(front.2.clone())
}
#[cfg(windows)]
fn children(pid: u32) -> Option<Vec<String>> {
    let all = processes()?;
    let own_name = all.iter().find(|process| process.0 == pid);
    let own_path = image_path(pid);
    // Git's `bin\bash.exe` only starts `usr\bin\bash.exe`, which is the shell.
    let is_shell = |process: &Process| {
        own_name.is_some_and(|own| own.2.eq_ignore_ascii_case(&process.2))
            && own_path.is_some()
            && image_path(process.0).is_some_and(|path| Some(path) != own_path)
    };
    let mut names = Vec::new();
    for process in started_by(&all, pid) {
        if is_shell(process) {
            let inside = started_by(&all, process.0).into_iter();
            names.extend(inside.map(|process| process.2.clone()));
        } else {
            names.push(process.2.clone());
        }
    }
    Some(names)
}
/// The programs that `pid` started. The number of an ended program is given to a new one, so a
/// program that is older than `pid` had another parent.
#[cfg(windows)]
fn started_by(all: &[Process], pid: u32) -> Vec<&Process> {
    let start = start_time(pid);
    all.iter()
        .filter(|process| process.1 == pid)
        .filter(|process| match (start, start_time(process.0)) {
            (Some(parent), Some(child)) => child >= parent,
            _ => true,
        })
        .collect()
}
/// Ask about a running program; `None` when Windows does not let us.
#[cfg(windows)]
fn with_process<T>(
    pid: u32,
    ask: impl FnOnce(windows_sys::Win32::Foundation::HANDLE) -> Option<T>,
) -> Option<T> {
    use windows_sys::Win32::{
        Foundation::CloseHandle,
        System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION},
    };
    // SAFETY: plain calls; the handle is open while `ask` runs, and closed after it.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return None;
        }
        let answer = ask(process);
        CloseHandle(process);
        answer
    }
}
/// When a running program started, in a unit of Windows that only grows.
#[cfg(windows)]
fn start_time(pid: u32) -> Option<u64> {
    use windows_sys::Win32::{Foundation::FILETIME, System::Threading::GetProcessTimes};
    with_process(pid, |process| {
        let zero = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let (mut start, mut end, mut kernel, mut user) = (zero, zero, zero, zero);
        // SAFETY: the handle is open, and the four times live until the call returns.
        let known =
            unsafe { GetProcessTimes(process, &mut start, &mut end, &mut kernel, &mut user) };
        let time = u64::from(start.dwHighDateTime) << 32 | u64::from(start.dwLowDateTime);
        (known != 0).then_some(time)
    })
}
/// The file of a running program, in lower case.
#[cfg(windows)]
fn image_path(pid: u32) -> Option<String> {
    use windows_sys::Win32::System::Threading::{QueryFullProcessImageNameW, PROCESS_NAME_WIN32};
    with_process(pid, |process| {
        let mut path = vec![0u16; 32768];
        let mut length = path.len() as u32;
        // SAFETY: the handle is open, and `length` is the size of the buffer.
        let known = unsafe {
            QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, path.as_mut_ptr(), &mut length)
        };
        (known != 0).then(|| String::from_utf16_lossy(&path[..length as usize]).to_lowercase())
    })
}
/// The number, the parent and the name of a program.
#[cfg(windows)]
type Process = (u32, u32, String);
/// Every program that runs. A console host, which Windows adds by itself, does not count.
#[cfg(windows)]
fn processes() -> Option<Vec<Process>> {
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
            return None;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(snapshot, &mut entry) != 0;
        let mut found = Vec::new();
        while more {
            let (own, parent) = (entry.th32ProcessID, entry.th32ParentProcessID);
            let end = entry.szExeFile.iter().position(|c| *c == 0);
            let name = &entry.szExeFile[..end.unwrap_or(entry.szExeFile.len())];
            let name = String::from_utf16_lossy(name);
            // The idle process is its own parent.
            if own != parent && !name.eq_ignore_ascii_case("conhost.exe") {
                found.push((own, parent, name));
            }
            more = Process32NextW(snapshot, &mut entry) != 0;
        }
        CloseHandle(snapshot);
        Some(found)
    }
}
#[cfg(unix)]
fn children(pid: u32) -> Option<Vec<String>> {
    let processes = std::fs::read_dir("/proc").ok()?;
    let child = |process: std::fs::DirEntry| {
        let stat = std::fs::read_to_string(process.path().join("stat")).ok()?;
        // "pid (name) state parent ...", and the name can contain anything.
        let (start, rest) = stat.rsplit_once(')')?;
        let mut fields = rest.split_whitespace();
        let running = fields.next() != Some("Z");
        let parent: u32 = fields.next()?.parse().ok()?;
        let name = start.split_once('(').map_or("", |(_, name)| name);
        (running && parent == pid).then(|| name.to_owned())
    };
    Some(processes.flatten().filter_map(child).collect())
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
        #[cfg(windows)]
        assert_eq!(
            front_program(child.id()).map(|name| name.to_lowercase()),
            Some("ping.exe".into())
        );
        let names = child_programs(std::process::id());
        let expected = if cfg!(windows) { "ping.exe" } else { "sleep" };
        assert!(
            names.iter().any(|n| n.eq_ignore_ascii_case(expected)),
            "{names:?}"
        );
        assert!(!has_children(child.id()));
        child.kill().unwrap();
        child.wait().unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn a_program_older_than_its_parent_is_not_its_child() {
        let mut child = command("ping")
            .args(["-n", "30", "127.0.0.1"])
            .spawn()
            .unwrap();
        // As if this program had the number that the parent of the test program had before.
        let (new, old) = (child.id(), std::process::id());
        let all = [(old, new, "old".into()), (new, old, "new".into())];
        assert!(started_by(&all, new).is_empty());
        assert_eq!(started_by(&all, old), [&all[1]]);
        child.kill().unwrap();
        child.wait().unwrap();
    }

    /// Like Git's `bin\bash.exe`, which starts another `bash.exe`.
    #[cfg(windows)]
    #[test]
    fn a_shell_that_starts_the_real_one_is_idle() {
        use std::{io::Write, os::windows::process::CommandExt, process::Stdio, time::Duration};
        let shell = std::env::var("ComSpec").unwrap();
        let dir = tempfile::tempdir().unwrap();
        let launcher = dir.path().join("cmd.exe");
        std::fs::copy(&shell, &launcher).unwrap();
        let wait = |ready: &dyn Fn() -> bool| {
            for _ in 0..200 {
                if ready() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            panic!("too slow");
        };
        let run = |program: &std::path::Path| {
            command(program)
                .raw_arg(format!("/d /c \"{shell}\" /d /q"))
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .spawn()
                .unwrap()
        };
        let raw = |pid: u32| processes().unwrap().iter().any(|process| process.1 == pid);
        let mut child = run(&launcher);
        let pid = child.id();
        wait(&|| raw(pid));
        assert!(!has_children(pid));
        let mut input = child.stdin.take().unwrap();
        writeln!(input, "ping -n 3 127.0.0.1").unwrap();
        wait(&|| has_children(pid));
        assert_eq!(child_programs(pid)[0].to_lowercase(), "ping.exe");
        drop(input);
        child.wait().unwrap();
        // The same program once more is one that a person started.
        let mut child = run(std::path::Path::new(&shell));
        wait(&|| has_children(child.id()));
        assert_eq!(child_programs(child.id())[0].to_lowercase(), "cmd.exe");
        drop(child.stdin.take());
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
