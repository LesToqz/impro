//! An updater without a network: canned answers of GitHub's "latest release" address, a clock and an
//! installer that are stand-ins, and a downloads folder of the test's own.
#![allow(dead_code)]
pub mod ui;
use impro_update::{Launch, Memory, Network, Remembered, Reply, Setup, Sink, Step, Stop, Updater};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering::SeqCst},
        Arc, Condvar, Mutex,
    },
    time::{Duration, Instant},
};

pub const API: &str = "https://api.github.com/repos/LesToqz/impro/releases/latest";
pub const FILE: &str =
    "https://github.com/LesToqz/impro/releases/download/v1.0.1/impro-1.0.1-x64-setup.exe";
pub const STORE: &str =
    "https://release-assets.githubusercontent.com/github-production-release-asset/1?sp=r&sig=a%2Bb%3D";
/// Then a test fails, and does not hang.
pub const PATIENCE: Duration = Duration::from_secs(10);
pub const HOUR: i64 = 60 * 60 * 1000;

pub fn sha256(bytes: &[u8]) -> String {
    let mut hash = glib::Checksum::new(glib::ChecksumType::Sha256).unwrap();
    hash.update(bytes);
    hash.string().unwrap()
}

/// The installer of the canned release: any bytes will do, more than one read of them.
pub fn installer() -> Vec<u8> {
    let filler = (0..100_000_u32).map(|i| (i * 7) as u8);
    b"MZ".iter().copied().chain(filler).collect()
}

/// What api.github.com answers.
pub fn release(version: &str) -> Value {
    let name = format!("impro-{version}-x64-setup.exe");
    json!({
        "tag_name": format!("v{version}"),
        "draft": false,
        "prerelease": false,
        "assets": [{
            "name": name,
            "size": installer().len(),
            "digest": format!("sha256:{}", sha256(&installer())),
            "browser_download_url":
                format!("https://github.com/LesToqz/impro/releases/download/v{version}/{name}"),
        }],
    })
}

/// What one address answers.
#[derive(Clone, Default)]
pub struct Page {
    pub status: u32,
    pub body: Vec<u8>,
    pub location: String,
}
impl Page {
    pub fn new(status: u32, body: impl Into<Vec<u8>>) -> Self {
        Self {
            status,
            body: body.into(),
            location: String::new(),
        }
    }
    pub fn redirect(location: &str) -> Self {
        Self {
            status: 302,
            location: location.into(),
            ..Default::default()
        }
    }
}

#[derive(Default)]
struct Web {
    pages: HashMap<String, Page>,
    /// So many requests to an address find nobody there first.
    misses: HashMap<String, u32>,
    asked: Vec<String>,
    /// Bytes the last body got rid of before its receiver had enough.
    sent: usize,
    /// This address sends its body and then nothing more, until `cancel`.
    stalls: Option<String>,
    stalled: bool,
    cancelled: bool,
}

/// GitHub, canned. Addresses it does not know behave as if there were no connection.
#[derive(Clone, Default)]
pub struct FakeNetwork(Arc<(Mutex<Web>, Condvar)>);

impl FakeNetwork {
    fn with<T>(&self, f: impl FnOnce(&mut Web) -> T) -> T {
        f(&mut self.0 .0.lock().unwrap())
    }
    pub fn page(&self, url: &str, page: Page) {
        self.with(|web| web.pages.insert(url.into(), page));
    }
    /// GitHub's newest release is now this one.
    pub fn publish(&self, release: &Value) {
        self.page(API, Page::new(200, release.to_string()));
    }
    pub fn unplug(&self, url: &str) {
        self.with(|web| web.pages.remove(url));
    }
    pub fn miss(&self, url: &str, times: u32) {
        self.with(|web| web.misses.insert(url.into(), times));
    }
    pub fn stall(&self, url: Option<&str>) {
        self.with(|web| web.stalls = url.map(str::to_owned));
    }
    /// The addresses asked since the last call.
    pub fn asked(&self) -> Vec<String> {
        self.with(|web| std::mem::take(&mut web.asked))
    }
    pub fn sent(&self) -> usize {
        self.with(|web| web.sent)
    }
    pub fn wait_until_stalled(&self) {
        let (web, changed) = &*self.0;
        let (mut web, wait) = changed
            .wait_timeout_while(web.lock().unwrap(), PATIENCE, |web| !web.stalled)
            .unwrap();
        assert!(!wait.timed_out(), "nothing stalled");
        web.stalled = false; // seen: the next call waits for the next one
    }
}

impl Network for FakeNetwork {
    fn get(&self, url: &str, stop: &Stop, sink: Sink<'_>) -> Option<Reply> {
        let page = self.with(|web| {
            if stop.load(SeqCst) {
                return None;
            }
            web.cancelled = false;
            web.asked.push(url.into());
            if let Some(left) = web.misses.get_mut(url).filter(|left| **left > 0) {
                *left -= 1;
                return None;
            }
            web.pages.get(url).cloned()
        })?;
        self.with(|web| web.sent = 0);
        if page.status == 200 {
            for bytes in page.body.chunks(1000) {
                self.with(|web| web.sent += bytes.len());
                if !sink(bytes) {
                    break;
                }
            }
        }
        if self.with(|web| web.stalls.as_deref() == Some(url)) {
            let (web, changed) = &*self.0;
            let mut web = web.lock().unwrap();
            web.stalled = true;
            changed.notify_all();
            let (_web, wait) = changed
                .wait_timeout_while(web, PATIENCE, |web| !web.cancelled)
                .unwrap();
            assert!(!wait.timed_out(), "a stalled transfer was not cancelled");
        }
        Some(Reply {
            status: page.status,
            location: page.location,
        })
    }
    fn cancel(&self) {
        self.with(|web| web.cancelled = true);
        self.0 .1.notify_all();
    }
}

/// `state.json` and the setting, which every window shares.
#[derive(Clone, Default)]
pub struct SharedMemory {
    pub remembered: Arc<Mutex<Remembered>>,
    pub off: Arc<AtomicBool>,
}
impl Memory for SharedMemory {
    fn load(&self) -> Remembered {
        self.remembered.lock().unwrap().clone()
    }
    fn save(&self, remembered: &Remembered) {
        *self.remembered.lock().unwrap() = remembered.clone();
    }
    fn daily(&self) -> bool {
        !self.off.load(SeqCst)
    }
}

type Hook = Box<dyn Fn() + Send>;

/// The installer: it opens, stays open while `stays` is true, and then ends as `ends` says.
pub struct FakeInstaller {
    pub launched: Mutex<Vec<(PathBuf, isize)>>,
    pub before_it_opens: Mutex<Option<Hook>>,
    pub stays: AtomicBool,
    pub ends: Mutex<Launch>,
}

pub struct Rig {
    pub folder: tempfile::TempDir,
    pub network: FakeNetwork,
    pub memory: SharedMemory,
    pub now: Arc<AtomicI64>,
    pub installer: Arc<FakeInstaller>,
    pub changes: Arc<AtomicUsize>,
    updater: Option<Updater>,
}

impl Rig {
    /// Someone runs 1.0.0, and 1.0.1 is the newest release.
    pub fn new() -> Self {
        Self::running("1.0.0")
    }
    pub fn running(version: &str) -> Self {
        let mut rig = Self {
            folder: tempfile::tempdir().unwrap(),
            network: FakeNetwork::default(),
            memory: SharedMemory::default(),
            now: Arc::new(AtomicI64::new(1_800_000_000_000)),
            installer: Arc::new(FakeInstaller {
                launched: Mutex::default(),
                before_it_opens: Mutex::default(),
                stays: AtomicBool::new(false),
                ends: Mutex::new(Launch::Done),
            }),
            changes: Arc::default(),
            updater: None,
        };
        rig.network.publish(&release("1.0.1"));
        rig.network.page(FILE, Page::redirect(STORE));
        rig.network.page(STORE, Page::new(200, installer()));
        rig.start(version);
        rig
    }
    pub fn downloads(&self) -> PathBuf {
        self.folder.path().join("updates")
    }
    pub fn setup(&self, version: &str) -> Setup {
        let (now, installer, changes) = (
            self.now.clone(),
            self.installer.clone(),
            self.changes.clone(),
        );
        Setup {
            network: Box::new(self.network.clone()),
            launch: Some(Box::new(move |file, window, stop, opened| {
                let ends = *installer.ends.lock().unwrap();
                let launched = (file.to_path_buf(), window);
                installer.launched.lock().unwrap().push(launched);
                if let Some(hook) = &*installer.before_it_opens.lock().unwrap() {
                    hook();
                }
                if ends == Launch::Failed {
                    return ends;
                }
                opened();
                while installer.stays.load(SeqCst) && !stop.load(SeqCst) {
                    std::thread::sleep(Duration::from_millis(1));
                }
                let ends = *installer.ends.lock().unwrap();
                ends
            })),
            now: Box::new(move || now.load(SeqCst)),
            folder: self.downloads(),
            version: version.into(),
            memory: Box::new(self.memory.clone()),
            remembered: self.memory.load(),
            changed: Box::new(move || {
                changes.fetch_add(1, SeqCst);
            }),
        }
    }
    /// As a new session: another updater, the same state file and downloads.
    pub fn start(&mut self, version: &str) {
        self.updater = None;
        self.updater = Some(Updater::new(self.setup(version)));
    }
    /// The window closes. How long that took.
    pub fn close(&mut self) -> Duration {
        let before = Instant::now();
        self.updater = None;
        before.elapsed()
    }
    pub fn updater(&self) -> &Updater {
        self.updater.as_ref().expect("a running session")
    }
    pub fn pass(&self, milliseconds: i64) {
        self.now.fetch_add(milliseconds, SeqCst);
    }
    pub fn check(&self) {
        self.updater().check_if_due();
        self.updater().finish();
    }
    pub fn check_now(&self) -> Step {
        self.updater().check_now();
        self.updater().finish();
        self.updater().step()
    }
    pub fn download(&self) -> Step {
        self.updater().download();
        self.updater().finish();
        self.updater().step()
    }
    pub fn install(&self) -> Step {
        self.updater().start_installer(7);
        self.updater().finish();
        self.updater().step()
    }
    pub fn offered(&self) -> String {
        self.updater().offered().unwrap_or_default()
    }
    pub fn launches(&self) -> usize {
        self.installer.launched.lock().unwrap().len()
    }
    pub fn files(&self) -> Vec<String> {
        let mut names: Vec<_> = std::fs::read_dir(self.downloads())
            .into_iter()
            .flatten()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }
}

pub fn ready(version: &str, closed: bool) -> Step {
    Step::Ready {
        version: version.into(),
        closed,
    }
}
pub fn installed(version: &str) -> Step {
    Step::Installed {
        version: version.into(),
    }
}
pub fn failed_with(step: &Step, words: &str) {
    match step {
        Step::Failed(why) | Step::CheckFailed(why) => assert!(why.contains(words), "{why}"),
        other => panic!("{other:?}, not a failure with {words:?}"),
    }
}
/// Wait until the updater's thread has come this far.
pub fn wait_for(updater: &Updater, reached: impl Fn(&Step) -> bool) {
    let until = Instant::now() + PATIENCE;
    while !reached(&updater.step()) {
        assert!(Instant::now() < until, "still {:?}", updater.step());
        std::thread::sleep(Duration::from_millis(1));
    }
}
