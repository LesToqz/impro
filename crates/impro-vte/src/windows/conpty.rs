//! ConPTY ownership and blocking I/O. No Win32 call here executes on GTK's thread.
use crate::{
    diag::{escape, Diag},
    emu::quoting::command_line,
    input::{self, InputSender},
    lifecycle::{Action, CprScanner, ExitProbe, Lifecycle, Phase, Timing, CPR_REPLY, STILL_ACTIVE},
};
use std::{
    collections::{BTreeMap, HashMap},
    ffi::{c_void, OsStr},
    fs::File,
    io::{self, Read},
    mem,
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::PathBuf,
    ptr,
    sync::{
        atomic::{AtomicBool, AtomicI32, AtomicUsize, Ordering},
        mpsc, Arc, Condvar, Mutex, OnceLock, Weak,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use windows_sys::{
    core::HRESULT,
    Win32::{
        Foundation::{
            DuplicateHandle, DUPLICATE_SAME_ACCESS, HANDLE, INVALID_HANDLE_VALUE, WAIT_FAILED,
            WAIT_OBJECT_0,
        },
        System::{
            Console::{COORD, HPCON},
            LibraryLoader::{GetModuleHandleW, GetProcAddress},
            Pipes::CreatePipe,
            Threading::*,
            IO::CancelSynchronousIo,
        },
    },
};

/// Startup information that attaches the child to the pseudo console and nothing else.
///
/// Without explicit standard handles the child inherits the parent's redirected stdio: runner
/// evidence showed `cmd /c echo impro-ok` writing to the test process's stdout pipe instead of the
/// console host, and an interactive `cmd.exe` reading EOF from the parent's stdin and exiting 0.
/// Marking all three handles invalid (as portable-pty does) leaves the pseudo console as the only
/// stdio the child can use.
fn startup_info_for_pseudoconsole(attribute_list: LPPROC_THREAD_ATTRIBUTE_LIST) -> STARTUPINFOEXW {
    let mut info: STARTUPINFOEXW = unsafe { mem::zeroed() };
    info.StartupInfo.cb = mem::size_of::<STARTUPINFOEXW>() as u32;
    info.StartupInfo.dwFlags |= STARTF_USESTDHANDLES;
    info.StartupInfo.hStdInput = INVALID_HANDLE_VALUE;
    info.StartupInfo.hStdOutput = INVALID_HANDLE_VALUE;
    info.StartupInfo.hStdError = INVALID_HANDLE_VALUE;
    info.lpAttributeList = attribute_list;
    info
}

type Create = unsafe extern "system" fn(COORD, HANDLE, HANDLE, u32, *mut HPCON) -> HRESULT;
type Resize = unsafe extern "system" fn(HPCON, COORD) -> HRESULT;
type Close = unsafe extern "system" fn(HPCON);
#[derive(Clone, Copy)]
struct Api {
    create: Create,
    resize: Resize,
    close: Close,
}
impl Api {
    fn load() -> io::Result<Self> {
        unsafe {
            let module = GetModuleHandleW(wide(OsStr::new("kernel32.dll")).as_ptr());
            let create = GetProcAddress(module, c"CreatePseudoConsole".as_ptr().cast());
            let resize = GetProcAddress(module, c"ResizePseudoConsole".as_ptr().cast());
            let close = GetProcAddress(module, c"ClosePseudoConsole".as_ptr().cast());
            match (create, resize, close) {
                (Some(a), Some(b), Some(c)) => Ok(Self {
                    create: mem::transmute::<unsafe extern "system" fn() -> isize, Create>(a),
                    resize: mem::transmute::<unsafe extern "system" fn() -> isize, Resize>(b),
                    close: mem::transmute::<unsafe extern "system" fn() -> isize, Close>(c),
                }),
                _ => Err(io::Error::new(
                    io::ErrorKind::Unsupported,
                    "ConPTY requires Windows 10 version 1809 or newer",
                )),
            }
        }
    }
}
struct Console {
    handle: HPCON,
    api: Api,
}
impl Drop for Console {
    fn drop(&mut self) {
        unsafe {
            (self.api.close)(self.handle);
        }
    }
}
struct Attributes {
    initialized: bool,
    storage: Vec<usize>,
}
impl Attributes {
    fn new(console: HPCON) -> io::Result<Self> {
        unsafe {
            let mut bytes = 0;
            InitializeProcThreadAttributeList(ptr::null_mut(), 1, 0, &mut bytes);
            let mut value = Self {
                initialized: false,
                storage: vec![0; bytes.div_ceil(mem::size_of::<usize>())],
            };
            if InitializeProcThreadAttributeList(value.pointer(), 1, 0, &mut bytes) == 0 {
                return Err(io::Error::last_os_error());
            }
            value.initialized = true;
            if UpdateProcThreadAttribute(
                value.pointer(),
                0,
                PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
                console as *const c_void,
                mem::size_of::<HPCON>(),
                ptr::null_mut(),
                ptr::null(),
            ) == 0
            {
                return Err(io::Error::last_os_error());
            }
            Ok(value)
        }
    }
    fn pointer(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        self.storage.as_mut_ptr().cast()
    }
}
impl Drop for Attributes {
    fn drop(&mut self) {
        unsafe {
            if self.initialized {
                DeleteProcThreadAttributeList(self.pointer());
            }
        }
    }
}

fn wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(Some(0)).collect()
}
fn pipe() -> io::Result<(OwnedHandle, OwnedHandle)> {
    let (mut read, mut write) = (ptr::null_mut(), ptr::null_mut());
    if unsafe { CreatePipe(&mut read, &mut write, ptr::null(), 0) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: CreatePipe produced two new, independently owned handles.
    Ok(unsafe {
        (
            OwnedHandle::from_raw_handle(read),
            OwnedHandle::from_raw_handle(write),
        )
    })
}
fn duplicate(handle: HANDLE) -> io::Result<OwnedHandle> {
    let mut copy = ptr::null_mut();
    if unsafe {
        DuplicateHandle(
            GetCurrentProcess(),
            handle,
            GetCurrentProcess(),
            &mut copy,
            0,
            0,
            DUPLICATE_SAME_ACCESS,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { OwnedHandle::from_raw_handle(copy) })
}

/// `WaitForSingleObject` result in words; `os_error` is `GetLastError` taken right after the call.
fn wait_result(result: u32, os_error: i32) -> String {
    match result {
        WAIT_OBJECT_0 => "WAIT_OBJECT_0".to_owned(),
        WAIT_FAILED => format!("WAIT_FAILED(os error {os_error})"),
        other => format!("0x{other:x}"),
    }
}

/// How many output chunks per session are described in the timeline.
const LOGGED_CHUNKS: usize = 24;
/// Largest single read from the pseudo console's output pipe.
const READ_SIZE: usize = 64 * 1024;
/// The reader waits while this much output is still waiting for the GTK thread.
const INBOX_LIMIT: usize = 256 * 1024;

/// Output read from the pseudo console that the GTK thread has not taken yet.
#[derive(Debug, Default)]
struct Inbox {
    bytes: Mutex<Vec<u8>>,
    /// Signalled whenever the GTK thread takes output, which makes room for the reader.
    taken: Condvar,
}

pub enum Output {
    Aborted(gio::IOErrorEnum),
    Ready(Result<Arc<Session>, String>),
    /// Output arrived while none was waiting: take it with `Session::take_output`.
    Data(Arc<Session>),
    Exited(i32),
}
enum Control {
    Resize,
    Stop,
    /// The process wait fired; carries what the waiter found out about the process.
    ChildExit(ExitProbe),
    /// The reader obtained or delivered output (extends the quiet period after the exit).
    Output,
    ReaderEof,
    CloseReturned,
}
#[derive(Debug)]
pub struct Session {
    pub process: OwnedHandle,
    pub pid: u32,
    pub diag: Diag,
    /// Output read from the pipe and not parsed yet: the inbox plus what the widget took.
    pub unread: AtomicUsize,
    inbox: Inbox,
    pub columns: AtomicI32,
    pub rows: AtomicI32,
    requested_columns: AtomicI32,
    requested_rows: AtomicI32,
    stopping: AtomicBool,
    input: InputSender,
    control: mpsc::Sender<Control>,
}
impl Drop for Session {
    fn drop(&mut self) {
        self.diag.log(format_args!(
            "session handle released (the input queue is closed by the controller, not by this)"
        ));
    }
}
static SESSIONS: OnceLock<Mutex<HashMap<u32, Weak<Session>>>> = OnceLock::new();
fn sessions() -> &'static Mutex<HashMap<u32, Weak<Session>>> {
    SESSIONS.get_or_init(Default::default)
}
pub fn pid_number(pid: glib::Pid) -> i32 {
    (unsafe { GetProcessId(pid.0) }) as i32
}
pub fn hangup_pid(pid: i32) {
    let session = sessions()
        .lock()
        .unwrap()
        .get(&(pid as u32))
        .and_then(Weak::upgrade);
    if let Some(session) = session {
        session.stop();
    }
}
impl Session {
    #[track_caller]
    pub fn stop(&self) {
        if !self.stopping.swap(true, Ordering::AcqRel) {
            let caller = std::panic::Location::caller();
            self.diag.log(format_args!(
                "stop called from {}:{}",
                caller.file(),
                caller.line()
            ));
            let _ = self.control.send(Control::Stop);
        }
    }
    /// Swaps the waiting output into `into`, which must be empty. False when none was waiting.
    pub fn take_output(&self, into: &mut Vec<u8>) -> bool {
        let mut bytes = self.inbox.bytes.lock().unwrap();
        if bytes.is_empty() {
            return false;
        }
        mem::swap(&mut *bytes, into);
        drop(bytes);
        self.inbox.taken.notify_one();
        true
    }
    /// Records that the widget parsed or dropped `bytes` it had taken.
    pub fn consumed(&self, bytes: usize) {
        self.unread.fetch_sub(bytes, Ordering::AcqRel);
    }
    /// Drops the waiting output; nothing will parse it.
    pub fn discard_output(&self) {
        let mut bytes = self.inbox.bytes.lock().unwrap();
        self.consumed(bytes.len());
        bytes.clear();
        drop(bytes);
        self.inbox.taken.notify_one();
    }
    pub fn write(&self, bytes: &[u8]) {
        // The worker owns the pipe; enqueueing never waits for the child to read.
        let _ = self.input.send(Some(bytes.to_vec()));
    }
    pub fn resize(&self, columns: i32, rows: i32) {
        self.requested_columns.store(columns, Ordering::Release);
        self.requested_rows.store(rows, Ordering::Release);
        let _ = self.control.send(Control::Resize);
    }
}

pub struct Request {
    pub cwd: Option<PathBuf>,
    pub argv: Vec<String>,
    pub env: Vec<String>,
    pub columns: i32,
    pub rows: i32,
    pub timeout: i32,
    pub cancellable: Option<gio::Cancellable>,
    pub flags: glib::SpawnFlags,
}

/// Ask the process handle itself (zero-timeout wait plus exit code) whether the process is gone.
fn probe(process: HANDLE) -> ExitProbe {
    let signalled = unsafe { WaitForSingleObject(process, 0) } == WAIT_OBJECT_0;
    let mut code = STILL_ACTIVE;
    if unsafe { GetExitCodeProcess(process, &mut code) } == 0 {
        // Unknown code: an exited process reports a generic failure, a running one stays active.
        code = if signalled { 1 } else { STILL_ACTIVE };
    }
    ExitProbe { signalled, code }
}
fn exit_code(process: HANDLE) -> u32 {
    probe(process).code
}
/// `ClosePseudoConsole` may block until the output buffered in the pipe was read and conhost's
/// shutdown requests were answered, so it only ever runs on a thread that is not the reader.
fn close_console(console: Console, diag: &Diag) {
    diag.log(format_args!("ClosePseudoConsole called"));
    let started = Instant::now();
    drop(console);
    diag.log(format_args!(
        "ClosePseudoConsole returned after {} ms",
        started.elapsed().as_millis()
    ));
}
/// Failed start: close the console off-thread while the reader keeps draining, give up on a stuck
/// reader after the lifecycle timeouts, and never block the caller indefinitely.
fn abort_start(
    console: Console,
    reader: JoinHandle<()>,
    drain: &AtomicBool,
    closing: &AtomicBool,
    diag: &Diag,
) {
    let timing = Timing::default();
    drain.store(true, Ordering::Release);
    closing.store(true, Ordering::Release);
    let task = diag.clone();
    let closer = thread::spawn(move || close_console(console, &task));
    let started = Instant::now();
    while !reader.is_finished() {
        let waited = started.elapsed();
        if waited >= timing.close_timeout + timing.abandon {
            diag.log(format_args!("reader abandoned after failed start"));
            return;
        }
        if waited >= timing.close_timeout {
            unsafe {
                CancelSynchronousIo(reader.as_raw_handle());
            }
        }
        thread::sleep(Duration::from_millis(10));
    }
    let _ = reader.join();
    if closer.is_finished() {
        let _ = closer.join();
    }
}

#[allow(deprecated)]
pub fn spawn(request: Request, output: glib::Sender<Output>) -> io::Result<Arc<Session>> {
    let diag = Diag::new();
    diag.log(format_args!(
        "spawn requested argv={:?} size={}x{}",
        request.argv, request.columns, request.rows
    ));
    let result = start(request, output, &diag);
    if let Err(error) = &result {
        diag.log(format_args!("spawn failed: {error}"));
    }
    result
}

#[allow(deprecated)]
fn start(request: Request, output: glib::Sender<Output>, diag: &Diag) -> io::Result<Arc<Session>> {
    use gio::prelude::*;
    let start = Instant::now();
    let cancelled = || {
        request
            .cancellable
            .as_ref()
            .is_some_and(|c| c.is_cancelled())
            || (request.timeout >= 0
                && start.elapsed() >= Duration::from_millis(request.timeout as u64))
    };
    if cancelled() {
        return Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "Terminal spawn cancelled or timed out",
        ));
    }
    let api = Api::load()?;
    let (input_read, input_write) = pipe()?;
    let (output_read, output_write) = pipe()?;
    let mut hpc = 0;
    // No PSEUDOCONSOLE_* flags: PSEUDOCONSOLE_INHERIT_CURSOR would make conhost wait for a
    // cursor-position reply at startup.
    let result = unsafe {
        (api.create)(
            COORD {
                X: request.columns as i16,
                Y: request.rows as i16,
            },
            input_read.as_raw_handle(),
            output_write.as_raw_handle(),
            0,
            &mut hpc,
        )
    };
    if result < 0 {
        return Err(io::Error::other(format!(
            "CreatePseudoConsole failed (0x{:08x}); Windows 10 version 1809 or newer is required",
            result as u32
        )));
    }
    let console = Console { handle: hpc, api };
    diag.log(format_args!(
        "pseudo console created ({}x{})",
        request.columns, request.rows
    ));
    let (control_tx, control_rx) = mpsc::channel::<Control>();
    let (input_tx, input_rx) = mpsc::channel::<input::Message>();
    // Start draining before CreateProcess/ClosePseudoConsole: closing can itself
    // write a final frame, even on the process-creation failure path.
    let drain = Arc::new(AtomicBool::new(false));
    // Set once the console is being closed: the reader then answers conhost's shutdown
    // cursor-position request itself, independent of the main thread and the widget.
    let closing = Arc::new(AtomicBool::new(false));
    let (attach_tx, attach_rx) = mpsc::channel::<Weak<Session>>();
    let reader = {
        let (drain, closing, diag) = (drain.clone(), closing.clone(), diag.clone());
        let (control, input, output) = (control_tx.clone(), input_tx.clone(), output.clone());
        thread::spawn(move || {
            let mut reader = File::from(output_read);
            let mut buffer = vec![0u8; READ_SIZE];
            let mut cpr = CprScanner::default();
            let mut total = 0usize;
            let mut chunks = 0usize;
            // Attached lazily so the pipe is drained while the process is still being created.
            let mut attached: Option<Option<Weak<Session>>> = None;
            let end = loop {
                let n = match reader.read(&mut buffer) {
                    Ok(0) => break "end of file".to_owned(),
                    Err(error) => break format!("read failed: {error}"),
                    Ok(n) => n,
                };
                if total == 0 {
                    diag.log(format_args!("first output byte ({n} bytes)"));
                }
                chunks += 1;
                if chunks <= LOGGED_CHUNKS {
                    diag.log(format_args!(
                        "output chunk #{chunks}: {n} bytes [{}]",
                        escape(&buffer[..n], 160)
                    ));
                }
                total += n;
                let _ = control.send(Control::Output);
                if cpr.scan(&buffer[..n]) > 0 && closing.load(Ordering::Acquire) {
                    diag.log(format_args!(
                        "cursor-position request answered by the reader"
                    ));
                    let _ = input.send(Some(CPR_REPLY.to_vec()));
                }
                let session = attached
                    .get_or_insert_with(|| attach_rx.recv().ok())
                    .as_ref()
                    .and_then(Weak::upgrade);
                if drain.load(Ordering::Acquire)
                    || session
                        .as_ref()
                        .is_none_or(|s| s.stopping.load(Ordering::Acquire))
                {
                    continue;
                }
                let session = session.unwrap();
                // Wait while the GTK thread is behind, rechecking for a stop now and then.
                let mut inbox = session.inbox.bytes.lock().unwrap();
                let stopped =
                    || drain.load(Ordering::Acquire) || session.stopping.load(Ordering::Acquire);
                while inbox.len() >= INBOX_LIMIT && !stopped() {
                    inbox = session
                        .inbox
                        .taken
                        .wait_timeout(inbox, Duration::from_millis(50))
                        .unwrap()
                        .0;
                }
                if stopped() {
                    continue;
                }
                // Wake the GTK thread only when the inbox was empty: until it has taken
                // everything, it keeps parsing on its own.
                let wake = inbox.is_empty();
                inbox.extend_from_slice(&buffer[..n]);
                session.unread.fetch_add(n, Ordering::AcqRel);
                drop(inbox);
                if wake {
                    let _ = output.send(Output::Data(session.clone()));
                }
            };
            diag.log(format_args!("reader EOF ({end}; {total} bytes read)"));
            let _ = control.send(Control::ReaderEof);
        })
    };
    let created = (|| {
        let mut attributes = Attributes::new(hpc)?;
        let info = startup_info_for_pseudoconsole(attributes.pointer());
        diag.log(format_args!(
            "child stdio: explicit invalid handles (pseudo console only)"
        ));
        let mut process: PROCESS_INFORMATION = unsafe { mem::zeroed() };
        let argv = if request.flags.contains(glib::SpawnFlags::FILE_AND_ARGV_ZERO)
            && request.argv.len() > 1
        {
            &request.argv[1..]
        } else {
            &request.argv[..]
        };
        let mut command = wide(OsStr::new(&command_line(argv)));
        let executable = wide(OsStr::new(&request.argv[0]));
        let cwd = request.cwd.as_ref().map(|p| wide(p.as_os_str()));
        let mut env = BTreeMap::new();
        for (k, v) in std::env::vars_os() {
            env.insert(k.to_string_lossy().to_uppercase(), (k, v));
        }
        for pair in &request.env {
            if let Some((k, v)) = pair.split_once('=') {
                env.insert(k.to_uppercase(), (k.into(), v.into()));
            }
        }
        for (k, v) in [("TERM_PROGRAM", "impro"), ("COLORTERM", "truecolor")] {
            env.insert(k.into(), (k.into(), v.into()));
        }
        let mut environment = Vec::new();
        for (_, (k, v)) in env {
            environment.extend(k.encode_wide());
            environment.push('=' as u16);
            environment.extend(wide(&v));
        }
        environment.push(0);
        if cancelled() {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "Terminal spawn cancelled or timed out",
            ));
        }
        // No handles are inherited: ConPTY is passed only through the attribute list, and the
        // standard handles are explicitly invalid (see `startup_info_for_pseudoconsole`).
        let application = if request.flags.contains(glib::SpawnFlags::FILE_AND_ARGV_ZERO) {
            executable.as_ptr()
        } else {
            ptr::null()
        };
        if unsafe {
            CreateProcessW(
                application,
                command.as_mut_ptr(),
                ptr::null(),
                ptr::null(),
                0,
                EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT,
                environment.as_ptr().cast(),
                cwd.as_ref().map_or(ptr::null(), |s| s.as_ptr()),
                &info.StartupInfo,
                &mut process,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        let thread = unsafe { OwnedHandle::from_raw_handle(process.hThread) };
        drop(thread);
        Ok((
            unsafe { OwnedHandle::from_raw_handle(process.hProcess) },
            process.dwProcessId,
        ))
    })();
    // Release the ConPTY pipe ends after process creation, as the API requires.
    drop(input_read);
    drop(output_write);
    let (process, pid) = match created {
        Ok(value) => value,
        Err(error) => {
            drop(attach_tx);
            abort_start(console, reader, &drain, &closing, diag);
            return Err(error);
        }
    };
    diag.set_pid(pid);
    diag.log(format_args!("process created"));
    let duplicates = duplicate(process.as_raw_handle())
        .and_then(|monitor| Ok((duplicate(monitor.as_raw_handle())?, monitor)));
    let (wait_handle, monitor_process) = match duplicates {
        Ok(handles) => handles,
        Err(error) => {
            // The child exists but nothing will supervise it: do not leave it running.
            unsafe {
                TerminateProcess(process.as_raw_handle(), 1);
            }
            drop(attach_tx);
            abort_start(console, reader, &drain, &closing, diag);
            return Err(error);
        }
    };
    let session = Arc::new(Session {
        process,
        pid,
        diag: diag.clone(),
        unread: AtomicUsize::new(0),
        inbox: Inbox::default(),
        columns: AtomicI32::new(request.columns),
        rows: AtomicI32::new(request.rows),
        requested_columns: AtomicI32::new(request.columns),
        requested_rows: AtomicI32::new(request.rows),
        stopping: AtomicBool::new(false),
        input: input_tx.clone(),
        control: control_tx.clone(),
    });
    sessions()
        .lock()
        .unwrap()
        .insert(pid, Arc::downgrade(&session));
    // The write end of the input pipe lives exactly as long as this thread, which ends only when
    // the controller releases the session (closing marker) or every sender is gone. A failing write
    // never closes it: the console host reads end-of-input as the user leaving and the shell exits.
    let writer = {
        let diag = diag.clone();
        thread::spawn(move || {
            let mut pipe = File::from(input_write);
            let end = input::pump(&input_rx, &mut pipe, &mut |line| {
                diag.log(format_args!("{line}"))
            });
            diag.log(format_args!("writer thread exit ({})", end.reason()));
            drop(pipe);
            diag.log(format_args!(
                "input pipe write end closed ({})",
                end.reason()
            ));
        })
    };
    let state = Arc::downgrade(&session);
    // A dedicated waiter wakes the controller on child exit; idle terminals poll nothing.
    let waiter_diag = diag.clone();
    thread::spawn(move || {
        let mut ignored = 0u32;
        loop {
            let result = unsafe { WaitForSingleObject(wait_handle.as_raw_handle(), INFINITE) };
            let os_error = io::Error::last_os_error().raw_os_error().unwrap_or(0);
            let found = probe(wait_handle.as_raw_handle());
            if found.is_exit() {
                waiter_diag.log(format_args!(
                    "process wait signalled (WaitForSingleObject={}, handle=process duplicate, \
                     GetExitCodeProcess={}, still_active=false)",
                    wait_result(result, os_error),
                    found.code
                ));
                let _ = control_tx.send(Control::ChildExit(found));
                break;
            }
            // A wait that returns while the process runs is not an exit: never report one.
            ignored += 1;
            if ignored <= 3 {
                waiter_diag.log(format_args!(
                    "process wait returned {} but the process is still active (GetExitCodeProcess={}); \
                     exit event ignored",
                    wait_result(result, os_error),
                    found.code
                ));
            }
            thread::sleep(Duration::from_millis(50));
        }
    });
    let (activate_tx, activate_rx) = mpsc::channel();
    let controller_output = output.clone();
    let controller_diag = diag.clone();
    let controller_session = session.control.clone();
    thread::spawn(move || {
        let diag = controller_diag;
        let advertised = activate_rx.recv().unwrap_or(false);
        let mut console = Some(console);
        let mut closer: Option<JoinHandle<()>> = None;
        let mut life = Lifecycle::new(Timing::default());
        loop {
            let event = match life.next_deadline() {
                Some(deadline) => {
                    control_rx.recv_timeout(deadline.saturating_duration_since(Instant::now()))
                }
                None => control_rx
                    .recv()
                    .map_err(|_| mpsc::RecvTimeoutError::Disconnected),
            };
            let now = Instant::now();
            let actions = match event {
                Ok(Control::Resize) => {
                    if let (Some(s), Some(c)) = (state.upgrade(), console.as_ref()) {
                        let columns = s.requested_columns.load(Ordering::Acquire);
                        let rows = s.requested_rows.load(Ordering::Acquire);
                        if (columns, rows)
                            != (
                                s.columns.load(Ordering::Acquire),
                                s.rows.load(Ordering::Acquire),
                            )
                        {
                            let result = unsafe {
                                (api.resize)(
                                    c.handle,
                                    COORD {
                                        X: columns as i16,
                                        Y: rows as i16,
                                    },
                                )
                            };
                            diag.log(format_args!(
                                "ResizePseudoConsole({columns}x{rows}) returned 0x{:08x}",
                                result as u32
                            ));
                            if result >= 0 {
                                s.columns.store(columns, Ordering::Release);
                                s.rows.store(rows, Ordering::Release);
                            }
                        }
                    }
                    Vec::new()
                }
                Ok(Control::Stop) => {
                    diag.log(format_args!("stop requested (widget closed or hang-up)"));
                    drain.store(true, Ordering::Release);
                    life.stop(now)
                }
                Ok(Control::ChildExit(found)) => {
                    let actions = life.process_probed(now, found);
                    if found.is_exit() {
                        diag.log(format_args!(
                            "process exit observed (exit code {})",
                            found.code
                        ));
                    } else {
                        diag.log(format_args!(
                            "exit event ignored: the process is still active"
                        ));
                    }
                    actions
                }
                Ok(Control::Output) => {
                    life.output(now);
                    Vec::new()
                }
                Ok(Control::ReaderEof) => life.reader_eof(now),
                Ok(Control::CloseReturned) => life.close_returned_at(now),
                Err(mpsc::RecvTimeoutError::Timeout) => life.poll(now),
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            };
            for action in actions {
                match action {
                    Action::StartClose => {
                        diag.log(format_args!("drain started; closing the pseudo console"));
                        closing.store(true, Ordering::Release);
                        if let Some(console) = console.take() {
                            let (task, done) = (diag.clone(), controller_session.clone());
                            closer = Some(thread::spawn(move || {
                                close_console(console, &task);
                                let _ = done.send(Control::CloseReturned);
                            }));
                        }
                    }
                    Action::Terminate => {
                        diag.log(format_args!("grace period over; terminating the child"));
                        unsafe {
                            TerminateProcess(monitor_process.as_raw_handle(), 1);
                        }
                    }
                    Action::CancelRead => {
                        diag.log(format_args!(
                            "reader did not reach EOF; cancelling its read"
                        ));
                        drain.store(true, Ordering::Release);
                        unsafe {
                            CancelSynchronousIo(reader.as_raw_handle());
                        }
                    }
                    Action::Emit { forced } => {
                        let status = exit_code(monitor_process.as_raw_handle());
                        sessions().lock().unwrap().remove(&pid);
                        diag.log(format_args!(
                            "child-exited posted (status {status}{})",
                            if forced { ", reader abandoned" } else { "" }
                        ));
                        if advertised {
                            let _ = controller_output.send(Output::Exited(status as i32));
                        }
                    }
                }
            }
            if life.phase() == Phase::Done {
                break;
            }
        }
        // Release: disconnect input even if external Pty references outlive the widget. The
        // writer may be idle in recv, so its queue also receives a closing marker.
        sessions().lock().unwrap().remove(&pid);
        let _ = input_tx.send(None);
        let waited = Instant::now();
        while !writer.is_finished() && waited.elapsed() < Duration::from_secs(2) {
            unsafe {
                CancelSynchronousIo(writer.as_raw_handle());
            }
            thread::sleep(Duration::from_millis(10));
        }
        if writer.is_finished() {
            let _ = writer.join();
        }
        let waited = Instant::now();
        while !reader.is_finished() && waited.elapsed() < Duration::from_millis(500) {
            thread::sleep(Duration::from_millis(5));
        }
        let reader_joined = reader.is_finished();
        if reader_joined {
            let _ = reader.join();
        }
        let close_joined = closer.is_some() && life.close_returned();
        if let (Some(closer), true) = (closer, close_joined) {
            let _ = closer.join();
        }
        diag.log(format_args!(
            "resources released (reader joined: {reader_joined}, close returned: {})",
            life.close_returned()
        ));
    });
    if cancelled() {
        session.stop();
        let _ = attach_tx.send(Arc::downgrade(&session));
        let _ = activate_tx.send(false);
        return Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "Terminal spawn cancelled or timed out",
        ));
    }
    if output.send(Output::Ready(Ok(session.clone()))).is_err() {
        session.stop();
    }
    let _ = attach_tx.send(Arc::downgrade(&session));
    let _ = activate_tx.send(true);
    Ok(session)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_info_uses_explicit_invalid_stdio_handles() {
        let list = 0x1000usize as LPPROC_THREAD_ATTRIBUTE_LIST;
        let info = startup_info_for_pseudoconsole(list);
        assert_eq!(
            info.StartupInfo.cb as usize,
            mem::size_of::<STARTUPINFOEXW>()
        );
        assert_ne!(info.StartupInfo.dwFlags & STARTF_USESTDHANDLES, 0);
        assert_eq!(info.StartupInfo.hStdInput, INVALID_HANDLE_VALUE);
        assert_eq!(info.StartupInfo.hStdOutput, INVALID_HANDLE_VALUE);
        assert_eq!(info.StartupInfo.hStdError, INVALID_HANDLE_VALUE);
        assert_eq!(info.lpAttributeList, list);
    }
}
