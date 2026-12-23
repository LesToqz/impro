//! What the updater offers, how often it asks, that nothing runs which is not exactly the release's
//! installer, and that nothing under way keeps a window from closing.
mod common;
use common::*;
use impro_update::{is_intact, Installer, Launch, Remembered, Step};
use serde_json::json;
use std::{
    fs,
    sync::atomic::Ordering::SeqCst,
    time::{Duration, SystemTime},
};

const SETUP: &str = "impro-1.0.1-x64-setup.exe";
const AT_ONCE: Duration = Duration::from_secs(2);

#[test]
fn a_file_is_intact_only_with_the_size_and_the_sha256_of_the_release() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("file");
    fs::write(&file, "abc").unwrap();
    let wanted = Installer {
        version: "1.0.1".into(),
        file_name: SETUP.into(),
        url: FILE.into(),
        size: 3,
        // FIPS 180-2's example.
        sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".into(),
    };
    assert!(is_intact(&file, &wanted));
    for size in [0, 2, 4] {
        // The right SHA-256 alone is not enough.
        let other = Installer {
            size,
            ..wanted.clone()
        };
        assert!(!is_intact(&file, &other), "{size}");
    }
    for text in ["abd", "abcd", ""] {
        fs::write(&file, text).unwrap();
        assert!(!is_intact(&file, &wanted), "{text}");
    }
    fs::write(&file, "abc").unwrap();
    let unknown = Installer {
        sha256: String::new(),
        ..wanted.clone()
    };
    assert!(!is_intact(&file, &unknown));
    fs::remove_file(&file).unwrap();
    assert!(!is_intact(&file, &wanted));
}

#[test]
fn a_newer_version_is_found_once_a_day_kept_between_looks_and_gone_once_it_runs() {
    let mut rig = Rig::new();
    assert_eq!(rig.offered(), "");
    rig.check();
    assert_eq!(rig.offered(), "1.0.1");
    assert_eq!(rig.updater().step(), Step::Idle);
    assert_eq!(rig.network.asked(), [API]); // a look downloads nothing
    assert!(rig.files().is_empty());
    // Not again today, in this session or the next; the version found is still offered.
    rig.pass(23 * HOUR);
    rig.check();
    rig.start("1.0.0");
    assert_eq!(rig.offered(), "1.0.1");
    rig.check();
    assert!(rig.network.asked().is_empty());
    // A day after the last look it asks again: 1.0.1 was withdrawn.
    rig.pass(HOUR);
    rig.network.publish(&release("1.0.0"));
    rig.check();
    assert_eq!(rig.network.asked(), [API]);
    assert_eq!(rig.offered(), "");
    // 1.0.1 is back, and then it is the version that runs.
    rig.pass(25 * HOUR);
    rig.network.publish(&release("1.0.1"));
    rig.check();
    assert_eq!(rig.offered(), "1.0.1");
    rig.start("1.0.1");
    assert_eq!(rig.offered(), "");
    // A clock that was ahead once does not stop the looks.
    rig.network.asked();
    let now = rig.now.load(SeqCst);
    rig.memory.remembered.lock().unwrap().checked = now + 24_000 * HOUR;
    rig.start("1.0.1");
    rig.check();
    assert_eq!(rig.network.asked(), [API]);
    assert_eq!(rig.memory.remembered.lock().unwrap().checked, now);
}

#[test]
fn a_release_candidate_is_offered_the_next_one_and_then_the_release() {
    let mut rig = Rig::running("1.0.0-rc2");
    for (newest, offered) in [
        ("1.0.0-rc2", ""),
        ("1.0.0-rc3", "1.0.0-rc3"),
        ("1.0.0", "1.0.0"),
    ] {
        rig.network.publish(&release(newest));
        rig.check_now();
        assert_eq!(rig.offered(), offered, "{newest}");
    }
    rig.start("1.0.0");
    rig.network.publish(&release("1.0.0-rc3"));
    assert_eq!(rig.check_now(), Step::UpToDate);
}

#[test]
fn windows_share_the_days_look_and_what_it_found() {
    let here = Rig::new();
    let mut there = Rig::new();
    there.memory = here.memory.clone();
    there.now = here.now.clone();
    there.start("1.0.0"); // open before the look
    here.check();
    there.check();
    assert_eq!(there.offered(), "1.0.1");
    assert!(there.network.asked().is_empty());
}

#[test]
fn looks_are_cheap_until_a_day_has_passed() {
    let rig = Rig::new();
    rig.check();
    let changes = rig.changes.load(SeqCst);
    for _ in 0..100 {
        rig.updater().check_if_due(); // as often as the window gets the focus
    }
    rig.updater().finish();
    assert_eq!(rig.changes.load(SeqCst), changes);
    assert_eq!(rig.network.asked(), [API]);
}

#[test]
fn whoever_asks_is_told_what_there_is_and_the_daily_look_goes_on_as_before() {
    let mut rig = Rig::running("1.0.1");
    rig.check();
    assert_eq!(rig.updater().step(), Step::Idle); // the daily look says nothing
    let checked = rig.memory.remembered.lock().unwrap().checked;
    // Minutes after it, and as often as the person likes.
    rig.pass(5 * 60 * 1000);
    for _ in 0..2 {
        rig.network.asked();
        assert_eq!(rig.check_now(), Step::UpToDate);
        assert_eq!(rig.offered(), "");
        assert_eq!(rig.network.asked(), [API]);
    }
    assert_eq!(rig.memory.remembered.lock().unwrap().checked, checked);
    // A newer one came out: offered from then on, also in the next session.
    rig.network.publish(&release("1.0.2"));
    assert_eq!(rig.check_now(), Step::Idle);
    assert_eq!(rig.offered(), "1.0.2");
    assert_eq!(rig.launches(), 0);
    assert!(rig.files().is_empty());
    rig.start("1.0.1");
    assert_eq!(rig.offered(), "1.0.2");
    // The day's own look still comes a day after the last one.
    rig.network.asked();
    rig.pass(24 * HOUR);
    rig.check();
    assert_eq!(rig.network.asked(), [API]);
}

#[test]
fn only_while_the_answer_is_on_its_way_is_there_nothing_else_to_do() {
    let mut rig = Rig::new();
    rig.network.stall(Some(API));
    rig.updater().check_now();
    rig.network.wait_until_stalled();
    assert_eq!(rig.updater().step(), Step::Checking);
    rig.updater().check_now();
    rig.updater().download();
    assert_eq!(rig.updater().step(), Step::Checking);
    assert_eq!(rig.network.asked(), [API]);
    // The window closes in the middle of it.
    assert!(rig.close() < AT_ONCE);
}

#[test]
fn whoever_asks_hears_when_github_does_not_answer() {
    let rig = Rig::new();
    rig.network.unplug(API);
    failed_with(&rig.check_now(), "internet connection");
    // 403 and 429: asked too often from this address.
    for status in [301, 403, 404, 429, 500] {
        let page = Page::new(status, release("1.0.1").to_string());
        rig.network.page(API, page);
        failed_with(&rig.check_now(), "later");
    }
    rig.network
        .page(API, Page::new(200, "<html>Sign in</html>"));
    failed_with(&rig.check_now(), "later");
    assert_eq!(rig.offered(), "");
    rig.network.publish(&release("1.0.1"));
    assert_eq!(rig.check_now(), Step::Idle);
    assert_eq!(rig.offered(), "1.0.1");
    // What is known stays known.
    rig.network.unplug(API);
    assert!(matches!(rig.check_now(), Step::CheckFailed(_)));
    assert_eq!(rig.offered(), "1.0.1");
}

#[test]
fn the_daily_look_replaces_what_a_look_before_it_said() {
    let rig = Rig::new();
    rig.network.unplug(API);
    assert!(matches!(rig.check_now(), Step::CheckFailed(_)));
    rig.network.publish(&release("1.0.1"));
    rig.check();
    assert_eq!(rig.updater().step(), Step::Idle);
    assert_eq!(rig.offered(), "1.0.1");
}

#[test]
fn switched_off_nothing_is_asked_unless_the_person_asks() {
    let rig = Rig::new();
    rig.memory.off.store(true, SeqCst); // in another window: this one still has it on
    rig.check();
    assert!(rig.network.asked().is_empty());
    assert_eq!(rig.check_now(), Step::Idle);
    assert_eq!(rig.offered(), "1.0.1"); // the one who asked gets the offer
    rig.pass(48 * HOUR);
    rig.check();
    assert_eq!(rig.network.asked(), [API]);
    // Switched on again, the day's look comes at once.
    rig.memory.off.store(false, SeqCst);
    rig.check();
    assert_eq!(rig.network.asked(), [API]);
}

#[test]
fn an_error_from_github_leaves_everything_as_it_was() {
    let rig = Rig::new();
    rig.check();
    for page in [
        Page::new(301, release("9.9.9").to_string()),
        Page::new(304, ""),
        Page::new(403, release("9.9.9").to_string()),
        Page::new(404, release("9.9.9").to_string()),
        Page::new(503, release("9.9.9").to_string()),
        Page::new(200, "<html>Sign in</html>"),
        Page::new(
            200,
            " ".repeat(2 << 20) + &release("9.9.9").to_string(), // more than an answer can be
        ),
    ] {
        rig.pass(24 * HOUR);
        rig.network.page(API, page);
        rig.network.asked();
        rig.check();
        rig.check(); // an error counts as the day's look
        assert_eq!(rig.network.asked(), [API]);
        assert_eq!(rig.offered(), "1.0.1");
        assert_eq!(rig.updater().step(), Step::Idle);
    }
}

#[test]
fn without_a_connection_the_days_look_is_made_up_for_later() {
    let mut rig = Rig::new();
    rig.network.unplug(API);
    rig.check();
    assert_eq!(rig.updater().step(), Step::Idle);
    assert_eq!(
        *rig.memory.remembered.lock().unwrap(),
        Remembered::default()
    );
    rig.pass(HOUR - 1);
    rig.check(); // not at every chance
    assert_eq!(rig.network.asked(), [API]);
    rig.pass(1);
    rig.network.publish(&release("1.0.1"));
    rig.check();
    assert_eq!(rig.offered(), "1.0.1");
    assert_eq!(rig.network.asked(), [API]);
    // What was known before stays known, in the next session too.
    rig.pass(24 * HOUR);
    rig.network.unplug(API);
    rig.check();
    assert_eq!(rig.offered(), "1.0.1");
    rig.start("1.0.0");
    assert_eq!(rig.offered(), "1.0.1");
}

#[test]
fn a_look_that_a_closing_window_cut_short_is_not_the_days_look() {
    let mut rig = Rig::new();
    rig.network.stall(Some(API));
    rig.updater().check_if_due();
    rig.network.wait_until_stalled();
    assert!(rig.close() < AT_ONCE);
    assert_eq!(
        *rig.memory.remembered.lock().unwrap(),
        Remembered::default()
    );
    rig.network.stall(None);
    rig.start("1.0.0");
    rig.check();
    assert_eq!(rig.offered(), "1.0.1");
}

#[test]
fn the_installer_is_downloaded_checked_and_started_only_when_asked() {
    let mut rig = Rig::new();
    rig.check();
    assert_eq!(rig.download(), ready("1.0.1", false));
    assert_eq!(rig.network.asked(), [API, API, FILE, STORE]);
    assert_eq!(rig.files(), [SETUP]);
    let file = rig.downloads().join(SETUP);
    assert_eq!(fs::read(&file).unwrap(), installer());
    assert_eq!(rig.launches(), 0);
    // While it is open nobody can swap the file, which may start itself a second time.
    rig.installer.stays.store(true, SeqCst);
    rig.updater().start_installer(7);
    wait_for(rig.updater(), |step| matches!(step, Step::Started { .. }));
    if cfg!(windows) {
        assert!(fs::write(&file, "something else").is_err());
        assert!(fs::remove_file(&file).is_err());
        assert!(fs::rename(&file, rig.downloads().join("elsewhere.exe")).is_err());
    }
    rig.updater().start_installer(7); // it is open already
    rig.updater().download();
    rig.updater().check_now();
    assert!(matches!(rig.updater().step(), Step::Started { .. }));
    // Closed too early: it can be started again.
    *rig.installer.ends.lock().unwrap() = Launch::Closed;
    rig.installer.stays.store(false, SeqCst);
    rig.updater().finish();
    assert_eq!(rig.updater().step(), ready("1.0.1", true));
    assert_eq!(*rig.installer.launched.lock().unwrap(), [(file.clone(), 7)]);
    *rig.installer.ends.lock().unwrap() = Launch::Done;
    assert_eq!(rig.install(), installed("1.0.1"));
    assert_eq!(rig.launches(), 2);
    assert_eq!(rig.offered(), "1.0.1"); // until it runs
                                        // Windows cannot start it at all.
    assert_eq!(rig.download(), ready("1.0.1", false));
    *rig.installer.ends.lock().unwrap() = Launch::Failed;
    failed_with(&rig.install(), "could not start");
    // The next session has it already: nothing is downloaded twice.
    rig.network.asked();
    rig.start("1.0.0");
    assert_eq!(rig.download(), ready("1.0.1", false));
    assert_eq!(rig.network.asked(), [API]);
}

#[test]
fn installers_that_have_done_their_work_are_cleared_away() {
    let mut rig = Rig::new();
    assert_eq!(rig.download(), ready("1.0.1", false));
    let write = |name: &str| fs::write(rig.downloads().join(name), "x").unwrap();
    for name in [
        "impro-1.0.0-rc2-x64-setup.exe",
        "impro-1.0.2-x64-setup.exe",
        "impro-1.0.2-x64-setup.exe.new.part",
        "impro-1.0.2-x64-setup.exe.old.part",
        "something else.txt",
    ] {
        write(name);
    }
    let old = rig.downloads().join("impro-1.0.2-x64-setup.exe.old.part");
    let old = fs::File::options().write(true).open(old).unwrap();
    old.set_modified(SystemTime::now() - Duration::from_secs(25 * 60 * 60))
        .unwrap();
    drop(old);
    rig.start("1.0.1");
    rig.check();
    assert_eq!(
        rig.files(),
        [
            "impro-1.0.2-x64-setup.exe",
            "impro-1.0.2-x64-setup.exe.new.part", // another window may be on it
            "something else.txt",
        ]
    );
}

#[test]
fn the_newest_release_is_downloaded_also_when_it_came_out_after_the_look() {
    let rig = Rig::new();
    rig.check();
    rig.network.publish(&release("1.1.0"));
    rig.network.page(
        "https://github.com/LesToqz/impro/releases/download/v1.1.0/impro-1.1.0-x64-setup.exe",
        Page::new(200, installer()),
    );
    assert_eq!(rig.download(), ready("1.1.0", false));
    assert_eq!(rig.offered(), "1.1.0");
}

#[test]
fn a_download_that_is_not_the_releases_installer_is_deleted_and_never_run() {
    let rig = Rig::new();
    rig.check();
    let refused = |what: &str| {
        let step = rig.download();
        assert!(matches!(step, Step::Failed(_)), "{what}: {step:?}");
        assert!(rig.files().is_empty(), "{what}");
        assert_eq!(rig.install(), step, "{what}: there is nothing to start");
        assert_eq!(rig.launches(), 0, "{what}");
        assert_eq!(rig.offered(), "1.0.1", "{what}: it can be tried again");
    };
    let whole = installer();
    let mut changed = whole.clone();
    *changed.last_mut().unwrap() ^= 1;
    let longer = [&whole[..], b"x"].concat();
    for (what, page) in [
        ("wrong checksum", Page::new(200, changed)),
        ("cut short", Page::new(200, &whole[..whole.len() - 1])),
        ("too long", Page::new(200, longer)),
        ("empty", Page::new(200, "")),
        ("gone", Page::new(404, "Not Found")),
        ("not quite a success", Page::new(206, whole.clone())),
    ] {
        rig.network.page(STORE, page);
        refused(what);
    }
    rig.network.unplug(STORE);
    refused("connection lost");
    let insecure = STORE.replace("https", "http");
    rig.network.page(&insecure, Page::new(200, whole.clone()));
    rig.network.page(FILE, Page::redirect(&insecure));
    rig.network.asked();
    refused("redirected away from HTTPS");
    assert_eq!(rig.network.asked(), [API, FILE]);
    rig.network.page(FILE, Page::redirect(FILE));
    refused("redirected in circles");
    rig.network.page(FILE, Page::redirect(""));
    refused("redirected nowhere");
    // Right again, it works.
    rig.network.page(FILE, Page::new(200, whole));
    assert_eq!(rig.download(), ready("1.0.1", false));
    assert_eq!(rig.files(), [SETUP]);
}

#[test]
fn a_download_that_does_not_end_is_cut_off_at_the_announced_size() {
    let rig = Rig::new();
    let announced = installer().len();
    rig.network
        .page(STORE, Page::new(200, installer().repeat(20)));
    failed_with(&rig.download(), "did not finish");
    assert!(rig.network.sent() <= announced + 1000, "one read too many");
    assert!(rig.files().is_empty());
}

#[test]
fn a_download_without_a_connection_or_a_newer_release_says_so() {
    let rig = Rig::new();
    rig.check();
    rig.network.unplug(API);
    failed_with(&rig.download(), "internet connection");
    assert_eq!(rig.offered(), "1.0.1");
    rig.network.publish(&release("1.0.0"));
    failed_with(&rig.download(), "no newer version");
    assert_eq!(rig.offered(), ""); // withdrawn
    let mut unchecked = release("1.0.1");
    unchecked["assets"][0]["digest"] = json!(null);
    rig.network.publish(&unchecked);
    failed_with(&rig.download(), "no newer version");
    assert_eq!(rig.offered(), "");
    assert!(!rig.network.asked().contains(&FILE.to_owned()));
}

#[test]
fn an_installer_changed_after_its_check_is_deleted_and_not_run() {
    let rig = Rig::new();
    let file = rig.downloads().join(SETUP);
    let mut other = installer(); // the same size
    other[500] ^= 1;
    for removed in [false, true] {
        assert_eq!(rig.download(), ready("1.0.1", false));
        if removed {
            fs::remove_file(&file).unwrap();
        } else {
            fs::write(&file, &other).unwrap();
        }
        failed_with(&rig.install(), "was not run");
        assert_eq!(rig.launches(), 0);
        assert!(!file.exists());
    }
    // A file found under the installer's name goes the same way, whether or not the download works.
    fs::write(&file, "left here by something else").unwrap();
    rig.network.page(STORE, Page::new(500, ""));
    failed_with(&rig.download(), "did not finish");
    assert!(!file.exists());
    fs::write(&file, "left here by something else").unwrap();
    rig.network.page(STORE, Page::new(200, installer()));
    assert_eq!(rig.download(), ready("1.0.1", false));
    assert_eq!(fs::read(&file).unwrap(), installer());
}

#[test]
fn a_downloads_folder_that_cannot_be_written_to_is_named() {
    let rig = Rig::new();
    fs::write(rig.downloads(), "a file where the folder should be").unwrap();
    failed_with(&rig.download(), "could not be saved in");
    failed_with(&rig.updater().step(), &rig.downloads().to_string_lossy());
}

#[test]
fn a_download_can_be_cancelled_and_never_holds_up_a_closing_window() {
    let mut rig = Rig::new();
    rig.check();
    rig.network.stall(Some(STORE));
    rig.updater().download();
    rig.network.wait_until_stalled();
    let all = installer().len() as u64;
    assert_eq!(
        rig.updater().step(),
        Step::Downloading {
            version: "1.0.1".into(),
            done: all,
            size: all
        }
    );
    assert_eq!(rig.files().len(), 1);
    rig.updater().cancel_download();
    rig.updater().finish();
    assert_eq!(rig.updater().step(), Step::Idle);
    assert!(rig.files().is_empty());
    // The window closes in the middle of a transfer, with more waiting.
    for address in [STORE, API] {
        rig.start("1.0.0");
        rig.pass(24 * HOUR);
        rig.network.stall(Some(address));
        rig.updater().check_if_due();
        rig.updater().download();
        rig.network.wait_until_stalled();
        assert!(rig.close() < AT_ONCE, "{address}");
        assert!(rig.files().is_empty(), "{address}");
    }
}

#[test]
fn the_window_closes_while_the_installer_is_open_as_it_should() {
    let mut rig = Rig::new();
    assert_eq!(rig.download(), ready("1.0.1", false));
    rig.installer.stays.store(true, SeqCst);
    rig.updater().start_installer(7);
    wait_for(rig.updater(), |step| matches!(step, Step::Started { .. }));
    assert!(rig.close() < AT_ONCE);
    assert_eq!(rig.files(), [SETUP]); // the installer still needs it
    fs::remove_file(rig.downloads().join(SETUP)).unwrap(); // but nobody here holds it any more
}

#[test]
fn a_download_that_finds_nobody_at_one_address_is_tried_once_more() {
    let rig = Rig::new();
    for address in [FILE, STORE] {
        rig.network.miss(address, 1);
        assert_eq!(rig.download(), ready("1.0.1", false), "{address}");
        fs::remove_dir_all(rig.downloads()).unwrap();
        rig.network.miss(address, 2);
        rig.network.asked();
        failed_with(&rig.download(), "did not finish");
        let asked = rig.network.asked();
        assert_eq!(asked.iter().filter(|url| *url == address).count(), 2);
        assert!(rig.files().is_empty());
        rig.network.miss(address, 0);
    }
}

#[test]
fn without_an_installer_for_the_system_a_newer_version_is_only_pointed_out() {
    let rig = Rig::new();
    let mut setup = rig.setup("1.0.0");
    setup.launch = None;
    let updater = impro_update::Updater::new(setup);
    assert!(!updater.installs());
    let mut bare = release("1.0.1");
    bare["assets"] = json!([]); // nothing to install is needed for that
    rig.network.publish(&bare);
    updater.check_now();
    updater.finish();
    assert_eq!(updater.offered().as_deref(), Some("1.0.1"));
    rig.network.asked();
    updater.download();
    updater.start_installer(7);
    updater.finish();
    assert_eq!(updater.step(), Step::Idle);
    assert!(rig.network.asked().is_empty());
    // Where there is one, a release without it is offered to nobody.
    assert!(rig.updater().installs());
    assert_eq!(rig.check_now(), Step::UpToDate);
    assert_eq!(rig.offered(), "");
}

#[test]
fn an_updater_that_was_never_asked_has_no_thread_to_wait_for() {
    let mut rig = Rig::new();
    assert!(rig.close() < AT_ONCE);
    assert_eq!(rig.changes.load(SeqCst), 0);
}
