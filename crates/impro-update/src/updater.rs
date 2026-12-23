//! Looking for a newer release, downloading its installer and starting it, on a thread of its own.
//!
//! Nothing is downloaded or started until the person says so, and nothing is started that is not
//! exactly the file of the release. Everything the updater needs from outside (the network, the
//! clock, Windows, the state file) comes with its [`Setup`], so tests run it with stand-ins.
use crate::release::{
    installer_version, is_newer, read_answer, Answer, Installer, Release, LATEST_RELEASE,
};
use std::{
    cell::RefCell,
    fs,
    io::{self, Read, Seek, Write},
    ops::Range,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Mutex, MutexGuard,
    },
    thread::JoinHandle,
    time::Duration,
};

const HOUR: i64 = 60 * 60 * 1000;
const DAY: i64 = 24 * HOUR;
/// GitHub's answer has a few kilobytes.
const LARGEST_ANSWER: usize = 1 << 20;
const MOST_REDIRECTS: usize = 5;
/// The end of a download's name until all of it is here and checked.
const PART: &str = ".part";

/// Set when the job that got it should end.
pub type Stop = AtomicBool;
/// Takes the bytes of an answer as they come; `false` ends the transfer.
pub type Sink<'a> = &'a mut dyn FnMut(&[u8]) -> bool;

/// How a request was answered.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reply {
    /// The HTTP status.
    pub status: u32,
    /// Where a redirect leads.
    pub location: String,
}

/// HTTPS, as the updater needs it.
pub trait Network: Send + Sync {
    /// One request, which blocks. Redirects are not followed; the body of a 200 reply goes to
    /// `sink`. `None` when the server was not reached.
    fn get(&self, url: &str, stop: &Stop, sink: Sink<'_>) -> Option<Reply>;
    /// Called from another thread after `stop` was set: a request under way returns at once.
    fn cancel(&self);
}

/// What outlives a session. Several windows, each a process of its own, share it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Remembered {
    /// When the daily look last happened, in milliseconds since 1970; 0 for never.
    pub checked: i64,
    /// The newest version found so far, so that the icon stays lit between looks; empty for none.
    pub found: String,
}

/// Where [`Remembered`] is kept, and the setting for the daily look. Only the updater's thread calls
/// it, each time anew: another window may have changed either.
pub trait Memory: Send + Sync {
    fn load(&self) -> Remembered;
    fn save(&self, remembered: &Remembered);
    /// Whether the person wants the daily look.
    fn daily(&self) -> bool;
}

/// How the installer ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Launch {
    /// It has done its work.
    Done,
    /// It was closed before that, or not allowed to change the computer.
    Closed,
    /// It could not be started.
    Failed,
}

/// Starts an installer in front of a window (its native handle, 0 for none), calls `opened`, and
/// returns when the installer has ended or `Stop` is set.
pub type Launcher = Box<dyn Fn(&Path, isize, &Stop, &dyn Fn()) -> Launch + Send + Sync>;

/// What an [`Updater`] needs from outside.
pub struct Setup {
    pub network: Box<dyn Network>,
    /// `None` where releases have no installer: a newer version is found, but not downloaded.
    pub launch: Option<Launcher>,
    /// Milliseconds since 1970.
    pub now: Box<dyn Fn() -> i64 + Send + Sync>,
    /// The downloads. Only the updater writes here.
    pub folder: PathBuf,
    /// The running version.
    pub version: String,
    pub memory: Box<dyn Memory>,
    /// What `memory` holds as the updater starts.
    pub remembered: Remembered,
    /// Something [`Updater::step`] or [`Updater::offered`] says has changed; called on any thread.
    pub changed: Box<dyn Fn() + Send + Sync>,
}

/// Where the updater is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Step {
    /// Nothing is under way: there is a newer version to offer, or none is known.
    #[default]
    Idle,
    /// GitHub is being asked, because the person wants to know.
    Checking,
    /// The person asked, and there is nothing newer.
    UpToDate,
    /// The person asked, and there was no answer; why.
    CheckFailed(String),
    /// `done` of `size` bytes are here; while `size` is 0, GitHub is being asked.
    Downloading {
        version: String,
        done: u64,
        size: u64,
    },
    /// Downloaded and checked. `closed`: the installer was open and closed too early.
    Ready { version: String, closed: bool },
    /// The installer is checked once more and started.
    Starting { version: String },
    /// The installer is open.
    Started { version: String },
    /// The installer has done its work: the next session runs the new version.
    Installed { version: String },
    /// There was no update; why.
    Failed(String),
}

impl Step {
    /// Whether the updater has something to finish before it can be asked for something else.
    pub fn is_busy(&self) -> bool {
        matches!(
            self,
            Self::Checking
                | Self::Downloading { .. }
                | Self::Starting { .. }
                | Self::Started { .. }
        )
    }
}

/// What GitHub said when it was asked.
enum Asked {
    NotReached,
    Unclear,
    NothingNewer,
    Newer(Release),
}

impl Asked {
    /// Why nothing is known, to someone who wanted to know.
    fn problem(&self) -> &'static str {
        match self {
            Self::NotReached => {
                "GitHub did not answer. Check the internet connection and try again."
            }
            _ => "GitHub could not say which version is the newest. Try again later.",
        }
    }
}

enum Work {
    CheckIfDue,
    CheckNow,
    Download,
    Start {
        window: isize,
    },
    /// Tests: tells that everything before it is done.
    Finish(mpsc::Sender<()>),
}

struct Job {
    work: Work,
    stop: Arc<Stop>,
}

#[derive(Default)]
struct State {
    step: Step,
    /// Newer than the running version, or empty.
    offered: String,
    /// What [`Step::Ready`] is about.
    ready: Option<Installer>,
    /// When the daily look last happened, as far as this window knows.
    checked: i64,
    /// Without a connection the daily look rests for this long, not for a day.
    rest: Range<i64>,
    /// The job the thread is on.
    running: Option<Arc<Stop>>,
    quit: bool,
}

struct Shared {
    setup: Setup,
    state: Mutex<State>,
}

/// Looks for newer versions of impro. It belongs to the thread that made it and does its work on
/// one of its own, which starts with the first job and ends, with whatever it is doing, when the
/// updater is dropped.
pub struct Updater {
    shared: Arc<Shared>,
    thread: RefCell<Option<(mpsc::Sender<Job>, JoinHandle<()>)>>,
    download: RefCell<Option<Arc<Stop>>>,
}

fn day_passed(since: i64, now: i64) -> bool {
    // Or the clock was set back.
    now - since >= DAY || now < since
}

impl Updater {
    pub fn new(setup: Setup) -> Self {
        let state = State {
            offered: setup.offerable(&setup.remembered.found),
            checked: setup.remembered.checked,
            ..Default::default()
        };
        Self {
            shared: Arc::new(Shared {
                setup,
                state: Mutex::new(state),
            }),
            thread: RefCell::default(),
            download: RefCell::default(),
        }
    }

    /// The running version.
    pub fn version(&self) -> &str {
        &self.shared.setup.version
    }

    /// Whether it can download and start an installer, rather than only find newer versions.
    pub fn installs(&self) -> bool {
        self.shared.setup.launch.is_some()
    }

    /// The newer version to offer, if one is known.
    pub fn offered(&self) -> Option<String> {
        Some(self.shared.lock().offered.clone()).filter(|version| !version.is_empty())
    }

    pub fn step(&self) -> Step {
        self.shared.lock().step.clone()
    }

    /// The daily look for a newer release, if a day has passed since the last one in any window. It
    /// says nothing unless it finds something. Cheap when it is not time yet.
    pub fn check_if_due(&self) {
        let now = (self.shared.setup.now)();
        {
            let mut state = self.shared.lock();
            if !day_passed(state.checked, now) || state.rest.contains(&now) {
                return;
            }
            state.checked = now;
        }
        self.post(Work::CheckIfDue);
    }

    /// Look for a newer release because the person asks, and say how it went.
    pub fn check_now(&self) {
        if !self.step().is_busy() && !matches!(self.step(), Step::Installed { .. }) {
            self.shared.set(Step::Checking);
            self.post(Work::CheckNow);
        }
    }

    /// Download the installer of the newest release, also when a newer one came out meanwhile.
    pub fn download(&self) {
        if self.installs() && !self.step().is_busy() {
            self.shared.set(Step::Downloading {
                version: self.offered().unwrap_or_default(),
                done: 0,
                size: 0,
            });
            let stop = self.post(Work::Download);
            *self.download.borrow_mut() = Some(stop);
        }
    }

    pub fn cancel_download(&self) {
        if let (Step::Downloading { .. }, Some(stop)) = (self.step(), &*self.download.borrow()) {
            stop.store(true, Ordering::SeqCst);
            self.shared.setup.network.cancel();
        }
    }

    /// Start the installer that is ready, in front of the window with this native handle.
    pub fn start_installer(&self, window: isize) {
        if let Step::Ready { version, .. } = self.step() {
            self.shared.set(Step::Starting { version });
            self.post(Work::Start { window });
        }
    }

    /// Wait until the thread has nothing left to do. For tests.
    #[doc(hidden)]
    pub fn finish(&self) {
        let (done, wait) = mpsc::channel();
        self.post(Work::Finish(done));
        let _ = wait.recv();
    }

    fn post(&self, work: Work) -> Arc<Stop> {
        let stop = Arc::new(Stop::new(false));
        let job = Job {
            work,
            stop: stop.clone(),
        };
        let mut thread = self.thread.borrow_mut();
        if thread.is_none() {
            let (jobs, queue) = mpsc::channel();
            let shared = self.shared.clone();
            let spawned = std::thread::Builder::new()
                .name("impro-updates".into())
                .spawn(move || shared.work(&queue));
            match spawned {
                Ok(handle) => *thread = Some((jobs, handle)),
                Err(error) => {
                    let problem = format!("impro could not look for updates: {error}.");
                    self.shared.set(Step::CheckFailed(problem));
                }
            }
        }
        if let Some((jobs, _)) = &*thread {
            let _ = jobs.send(job);
        }
        stop
    }
}

impl Drop for Updater {
    fn drop(&mut self) {
        let Some((jobs, handle)) = self.thread.get_mut().take() else {
            return;
        };
        {
            let mut state = self.shared.lock();
            state.quit = true;
            if let Some(stop) = &state.running {
                stop.store(true, Ordering::SeqCst);
            }
        }
        self.shared.setup.network.cancel();
        drop(jobs);
        let _ = handle.join();
    }
}

impl Setup {
    /// `version` if it is newer than the running one, else nothing.
    fn offerable(&self, version: &str) -> String {
        if is_newer(version, &self.version) {
            version.to_owned()
        } else {
            String::new()
        }
    }
}

// --- The thread -----------------------------------------------------------------------------

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn set(&self, step: Step) {
        self.lock().step = step;
        (self.setup.changed)();
    }

    fn work(&self, queue: &mpsc::Receiver<Job>) {
        for job in queue {
            {
                let mut state = self.lock();
                if state.quit {
                    return;
                }
                state.running = Some(job.stop.clone());
            }
            match job.work {
                Work::CheckIfDue => self.check_if_due(&job.stop),
                Work::CheckNow => self.check_now(&job.stop),
                Work::Download => self.download(&job.stop),
                Work::Start { window } => self.start(window, &job.stop),
                Work::Finish(done) => drop(done),
            }
            self.lock().running = None;
        }
    }

    /// Ask GitHub for the newest release, and remember it. An error leaves what is known as it is.
    fn ask(&self, stop: &Stop) -> Asked {
        let mut json = Vec::new();
        let reply = self
            .setup
            .network
            .get(LATEST_RELEASE, stop, &mut |bytes: &[u8]| {
                json.extend_from_slice(bytes);
                json.len() <= LARGEST_ANSWER
            });
        let answer = match reply {
            None => return Asked::NotReached,
            Some(_) if stop.load(Ordering::SeqCst) => return Asked::NotReached,
            Some(reply) if reply.status == 200 => read_answer(&json, &self.setup.version),
            Some(_) => Answer::Unclear,
        };
        let asked = match answer {
            Answer::Unclear => return Asked::Unclear,
            // Where impro installs updates itself, a release without an installer is not one yet.
            Answer::Newer(release)
                if release.installer.is_none() && self.setup.launch.is_some() =>
            {
                Asked::NothingNewer
            }
            Answer::NothingNewer => Asked::NothingNewer,
            Answer::Newer(release) => Asked::Newer(release),
        };
        let found = match &asked {
            Asked::Newer(release) => release.version.clone(),
            _ => String::new(),
        };
        let remembered = self.setup.memory.load();
        if remembered.found != found {
            self.setup.memory.save(&Remembered {
                found: found.clone(),
                ..remembered
            });
        }
        self.lock().offered = found;
        asked
    }

    fn check_if_due(&self, stop: &Stop) {
        // Another window may have looked today, or been told not to.
        let before = self.setup.memory.load();
        let now = (self.setup.now)();
        if !day_passed(before.checked, now) || !self.setup.memory.daily() {
            {
                let mut state = self.lock();
                state.checked = before.checked;
                state.offered = self.setup.offerable(&before.found);
            }
            return (self.setup.changed)();
        }
        self.remove_old_downloads();
        // Taken before it is known how it goes, so that no other window looks at the same time.
        self.setup.memory.save(&Remembered {
            checked: now,
            ..before.clone()
        });
        let asked = self.ask(stop);
        if matches!(asked, Asked::NotReached) {
            // Nobody was asked: that was not today's look.
            self.setup.memory.save(&before);
            let mut state = self.lock();
            state.checked = before.checked;
            state.rest = now..now + HOUR;
        }
        self.found();
    }

    fn check_now(&self, stop: &Stop) {
        match self.ask(stop) {
            Asked::Newer(_) => self.set(Step::Idle),
            Asked::NothingNewer => self.set(Step::UpToDate),
            asked => self.set(Step::CheckFailed(asked.problem().into())),
        }
    }

    /// The daily look is done: what a look of the person's own said before may be out of date.
    fn found(&self) {
        {
            let mut state = self.lock();
            if !state.offered.is_empty()
                && matches!(state.step, Step::UpToDate | Step::CheckFailed(_))
            {
                state.step = Step::Idle;
            }
        }
        (self.setup.changed)();
    }

    fn download(&self, stop: &Stop) {
        let end = match self.fetch_installer(stop) {
            _ if stop.load(Ordering::SeqCst) => Step::Idle, // cancelled: back to the offer
            Ok(installer) => {
                let version = installer.version.clone();
                self.lock().ready = Some(installer);
                Step::Ready {
                    version,
                    closed: false,
                }
            }
            Err(problem) => Step::Failed(problem),
        };
        self.set(end);
    }

    /// The newest release's installer, in the downloads folder and checked. The error says why not.
    fn fetch_installer(&self, stop: &Stop) -> Result<Installer, String> {
        let installer = match self.ask(stop) {
            Asked::Newer(Release {
                installer: Some(installer),
                ..
            }) => installer,
            Asked::Newer(_) | Asked::NothingNewer => {
                return Err("There is no newer version to download now.".into())
            }
            asked => return Err(asked.problem().into()),
        };
        self.progress(&installer, 0);
        let folder = &self.setup.folder;
        let file = folder.join(&installer.file_name);
        if is_intact(&file, &installer) {
            return Ok(installer); // downloaded before
        }
        let _ = fs::remove_file(&file); // something else under that name
        let unsaved = |_: io::Error| {
            format!(
                "The download could not be saved in {}.",
                folder.to_string_lossy()
            )
        };
        fs::create_dir_all(folder).map_err(unsaved)?;
        // It removes itself, whatever happens, unless it is kept below.
        let mut part = tempfile::Builder::new()
            .prefix(&format!("{}.", installer.file_name))
            .suffix(PART)
            .tempfile_in(folder)
            .map_err(unsaved)?;
        if !self.fetch(&installer, part.as_file_mut(), stop) {
            return Err("The download did not finish. Try again.".into());
        }
        if !is_intact(part.path(), &installer) {
            return Err(
                "The download is not the file GitHub describes, so it was deleted and nothing was run."
                    .into(),
            );
        }
        part.persist(&file).map_err(|e| unsaved(e.error))?;
        Ok(installer)
    }

    fn progress(&self, installer: &Installer, done: u64) {
        self.set(Step::Downloading {
            version: installer.version.clone(),
            done,
            size: installer.size,
        });
    }

    /// True when exactly the announced number of bytes arrived. GitHub redirects the release's
    /// address to its file store, whose name has changed over the years: any HTTPS address will do
    /// there, because the SHA-256 decides about what came.
    fn fetch(&self, installer: &Installer, file: &mut fs::File, stop: &Stop) -> bool {
        let mut url = installer.url.clone();
        let mut again = true;
        for _ in 0..=MOST_REDIRECTS {
            if !url.starts_with("https://") {
                return false;
            }
            let (mut done, mut saved) = (0, true);
            if file.set_len(0).and_then(|()| file.rewind()).is_err() {
                return false;
            }
            let reply = self.setup.network.get(&url, stop, &mut |bytes: &[u8]| {
                done += bytes.len() as u64;
                saved = done <= installer.size && file.write_all(bytes).is_ok();
                if saved {
                    self.progress(installer, done);
                }
                saved
            });
            if stop.load(Ordering::SeqCst) {
                return false;
            }
            match reply {
                Some(reply) if (300..400).contains(&reply.status) => url = reply.location,
                Some(reply) => {
                    return reply.status == 200
                        && saved
                        && done == installer.size
                        && file.sync_all().is_ok()
                }
                // The file store has several addresses: when one is dead, the next try gets another.
                None if again => again = false,
                None => return false,
            }
        }
        false
    }

    fn start(&self, window: isize, stop: &Stop) {
        let (Some(installer), Some(launch)) = (self.lock().ready.clone(), &self.setup.launch)
        else {
            return;
        };
        let version = installer.version.clone();
        let file = self.setup.folder.join(&installer.file_name);
        // Held until the installer ends, which starts itself a second time when it needs the
        // administrator's rights: what was checked is what runs.
        let held = hold(&file).ok().filter(|held| matches(held, &installer));
        if stop.load(Ordering::SeqCst) {
            return;
        }
        let end = match &held {
            None => {
                let _ = fs::remove_file(&file);
                Step::Failed(
                    "The installer on this computer was changed or removed, so it was not run. Download it again."
                        .into(),
                )
            }
            Some(_) => {
                let opened = || {
                    self.set(Step::Started {
                        version: version.clone(),
                    });
                };
                match launch(&file, window, stop, &opened) {
                    Launch::Done => Step::Installed { version },
                    Launch::Closed => Step::Ready {
                        version,
                        closed: true,
                    },
                    Launch::Failed => Step::Failed("Windows could not start the installer.".into()),
                }
            }
        };
        drop(held);
        // When impro closes, as it should while the installer is open, nobody is left to tell.
        if !stop.load(Ordering::SeqCst) {
            self.set(end);
        }
    }

    /// Delete the installers of versions that are not newer than the running one: they have done
    /// their work. A part file is a download that was cut off, unless another window is on it.
    fn remove_old_downloads(&self) {
        let Ok(entries) = fs::read_dir(&self.setup.folder) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            let old = match installer_version(name) {
                Some(version) => !is_newer(version, &self.setup.version),
                None => name.ends_with(PART) && untouched_for_a_day(&entry),
            };
            if old {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
}

fn untouched_for_a_day(entry: &fs::DirEntry) -> bool {
    entry
        .metadata()
        .and_then(|metadata| metadata.modified())
        .is_ok_and(|modified| {
            modified
                .elapsed()
                .is_ok_and(|age| age >= Duration::from_millis(DAY as u64))
        })
}

/// Open a file for reading so that on Windows nobody can write to it, replace it or delete it.
fn hold(path: &Path) -> io::Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ);
    }
    options.open(path)
}

/// Whether the file at `path` has the size and the SHA-256 of the release.
pub fn is_intact(path: &Path, installer: &Installer) -> bool {
    fs::File::open(path).is_ok_and(|file| matches(&file, installer))
}

fn matches(mut file: &fs::File, installer: &Installer) -> bool {
    if installer.size == 0 || file.metadata().map(|m| m.len()).ok() != Some(installer.size) {
        return false;
    }
    let Some(mut hash) = glib::Checksum::new(glib::ChecksumType::Sha256) else {
        return false;
    };
    let mut buffer = vec![0; 1 << 16];
    loop {
        match file.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => hash.update(&buffer[..read]),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => return false,
        }
    }
    hash.string().is_some_and(|hex| hex == installer.sha256)
}
