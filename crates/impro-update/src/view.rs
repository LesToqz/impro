//! What the popup says at each step, and what its main button does then.
use crate::updater::Step;

/// What the main button does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Nothing at the moment.
    Wait,
    /// Look for a newer version.
    Check,
    Download,
    Cancel,
    StartInstaller,
    /// Open the release's page in the browser.
    OpenPage,
    /// Close the popup.
    Close,
}

/// The popup's content.
#[derive(Clone, Debug, PartialEq)]
pub struct View {
    pub heading: String,
    pub text: String,
    /// `text` says what went wrong.
    pub problem: bool,
    /// The running version, where that is the point; else empty.
    pub version: String,
    /// How much of a download is here, from 0 to 1.
    pub progress: Option<f64>,
    pub button: &'static str,
    pub action: Action,
}

fn megabytes(bytes: u64) -> String {
    format!("{:.1}", bytes as f64 / f64::from(1 << 20))
}

/// The popup at `step`, for someone who runs version `running` and is offered `offered`; `installs`
/// as in [`crate::Updater::installs`]. `None` when there is nothing to say.
pub fn describe(step: &Step, offered: Option<&str>, running: &str, installs: bool) -> Option<View> {
    let asking = "Asking GitHub for the newest version…";
    let mut view = View {
        heading: String::new(),
        text: String::new(),
        problem: false,
        version: String::new(),
        progress: None,
        button: "Try again",
        action: Action::Check,
    };
    match step {
        Step::Idle => {
            view.heading = format!("impro {} is available", offered?);
            (view.text, view.button, view.action) = if installs {
                (
                    format!("You have {running}. The installer is downloaded and checked first, and starts when you say so."),
                    "Update now",
                    Action::Download,
                )
            } else {
                (
                    format!("You have {running}. The release page on GitHub says what is new and how to get it."),
                    "Open release page",
                    Action::OpenPage,
                )
            };
        }
        Step::Checking => {
            view.heading = "Checking for updates".into();
            view.text = asking.into();
            view.action = Action::Wait;
        }
        Step::UpToDate => {
            view.heading = "You're up to date".into();
            view.text = "No new updates found.".into();
            view.version = format!("Version {running}");
        }
        Step::CheckFailed(why) => {
            view.heading = "Could not check for updates".into();
            view.text = why.clone();
            view.problem = true;
        }
        Step::Downloading {
            version,
            done,
            size,
        } => {
            view.heading = format!("Downloading impro {version}");
            view.text = if *size > 0 {
                format!("{} of {} MB", megabytes(*done), megabytes(*size))
            } else {
                asking.into()
            };
            view.progress = Some(*done as f64 / (*size).max(1) as f64);
            view.button = "Cancel";
            view.action = Action::Cancel;
        }
        Step::Ready { version, closed } => {
            view.heading = format!("impro {version} is ready to install");
            view.text = if *closed {
                "The installer was closed before it was done. You can start it again."
            } else {
                "Save your files first. When the installer is open, close impro, then go on in the installer."
            }
            .into();
            view.problem = *closed;
            view.button = "Start installer";
            view.action = Action::StartInstaller;
        }
        Step::Starting { .. } => {
            view.heading = "Starting the installer".into();
            view.text = "It is checked once more first.".into();
            view.button = "Start installer";
            view.action = Action::Wait;
        }
        Step::Started { version } => {
            view.heading = "The installer is open".into();
            view.text = format!("Close impro, then go on in the installer. impro {version} is there when you open it again.");
            view.button = "Start installer";
            view.action = Action::Wait;
        }
        Step::Installed { version } => {
            view.heading = format!("impro {version} is installed");
            view.text = "Close impro and open it again to use it.".into();
            view.button = "Close";
            view.action = Action::Close;
        }
        Step::Failed(why) => {
            view.heading = "impro was not updated".into();
            view.text = why.clone();
            view.problem = true;
            // Without an offer the release was taken back meanwhile.
            if offered.is_some() {
                view.action = Action::Download;
            }
        }
    }
    Some(view)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(step: Step, offered: Option<&str>) -> View {
        describe(&step, offered, "1.0.0-rc2", true).unwrap()
    }
    fn version() -> String {
        "1.0.0".into()
    }

    #[test]
    fn someone_up_to_date_sees_the_version_they_have() {
        let view = at(Step::UpToDate, None);
        assert_eq!(view.heading, "You're up to date");
        assert_eq!(view.text, "No new updates found.");
        assert_eq!(view.version, "Version 1.0.0-rc2");
        assert_eq!((view.button, view.action), ("Try again", Action::Check));
        assert!(!view.problem);
    }

    #[test]
    fn a_newer_version_is_offered_by_name() {
        let view = at(Step::Idle, Some("1.0.0"));
        assert_eq!(view.heading, "impro 1.0.0 is available");
        assert!(view.text.starts_with("You have 1.0.0-rc2."));
        assert_eq!((view.button, view.action), ("Update now", Action::Download));
        assert_eq!(view.version, "");
        // Without an installer the way there is the release's page.
        let view = describe(&Step::Idle, Some("1.0.0"), "1.0.0-rc2", false).unwrap();
        assert_eq!(view.action, Action::OpenPage);
        assert!(!view.text.contains("installer"));
        // Nothing under way and nothing to offer: nothing to say.
        assert_eq!(describe(&Step::Idle, None, "1.0.0-rc2", true), None);
    }

    #[test]
    fn the_button_waits_while_there_is_nothing_to_decide() {
        for step in [
            Step::Checking,
            Step::Starting { version: version() },
            Step::Started { version: version() },
        ] {
            assert_eq!(at(step.clone(), None).action, Action::Wait, "{step:?}");
        }
    }

    #[test]
    fn a_download_shows_how_far_it_is_and_can_be_cancelled() {
        let part = |done, size| {
            at(
                Step::Downloading {
                    version: version(),
                    done,
                    size,
                },
                Some("1.0.0"),
            )
        };
        let view = part(5 << 20, 20 << 20);
        assert_eq!(view.heading, "Downloading impro 1.0.0");
        assert_eq!(view.text, "5.0 of 20.0 MB");
        assert_eq!(view.progress, Some(0.25));
        assert_eq!((view.button, view.action), ("Cancel", Action::Cancel));
        let view = part(0, 0);
        assert!(view.text.contains("Asking GitHub"));
        assert_eq!(view.progress, Some(0.0));
        assert_eq!(at(Step::UpToDate, None).progress, None);
    }

    #[test]
    fn an_installer_that_was_closed_too_early_can_be_started_again() {
        for closed in [false, true] {
            let view = at(
                Step::Ready {
                    version: version(),
                    closed,
                },
                Some("1.0.0"),
            );
            assert_eq!(view.heading, "impro 1.0.0 is ready to install");
            assert_eq!(view.action, Action::StartInstaller);
            assert_eq!(view.problem, closed);
            assert_eq!(view.text.contains("Save your files"), !closed);
        }
        let view = at(Step::Installed { version: version() }, Some("1.0.0"));
        assert_eq!((view.button, view.action), ("Close", Action::Close));
    }

    #[test]
    fn a_problem_is_told_with_the_way_to_try_again() {
        let view = at(Step::CheckFailed("No answer.".into()), None);
        assert_eq!(view.heading, "Could not check for updates");
        assert_eq!((&*view.text, view.problem), ("No answer.", true));
        assert_eq!((view.button, view.action), ("Try again", Action::Check));
        let view = at(Step::Failed("Cut off.".into()), Some("1.0.0"));
        assert_eq!(view.heading, "impro was not updated");
        assert_eq!((&*view.text, view.problem), ("Cut off.", true));
        assert_eq!((view.button, view.action), ("Try again", Action::Download));
        // The release was taken back: there is nothing to download any more.
        let view = at(Step::Failed("No newer version.".into()), None);
        assert_eq!(view.action, Action::Check);
    }
}
