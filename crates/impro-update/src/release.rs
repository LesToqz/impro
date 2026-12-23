//! What GitHub says about the newest release, and which of two versions is the newer one.
//!
//! The repository's address, the tag `v<version>` and the installer's file name are a contract with
//! every installed copy of impro: change one of them, and the versions out there no longer find
//! updates.
use serde_json::Value;

/// GitHub's description of the newest release that is neither a draft nor a pre-release.
pub const LATEST_RELEASE: &str = "https://api.github.com/repos/LesToqz/impro/releases/latest";
/// The page of that release, for the browser.
pub const RELEASE_PAGE: &str = "https://github.com/LesToqz/impro/releases/latest";
/// Where the files of a release are: `<tag>/<file>` follows.
const DOWNLOADS: &str = "https://github.com/LesToqz/impro/releases/download/";
/// The installer is `impro-<version>-x64-setup.exe`.
const INSTALLER_START: &str = "impro-";
const INSTALLER_END: &str = "-x64-setup.exe";
/// In bytes; the installers have about 20 MB so far.
const LARGEST_INSTALLER: u64 = 1 << 30;

/// The Windows installer of a release, with what its download is checked against.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installer {
    pub version: String,
    pub file_name: String,
    /// This repository's release download, over HTTPS.
    pub url: String,
    /// In bytes.
    pub size: u64,
    /// 64 hexadecimal digits, lower case.
    pub sha256: String,
}

/// A finished release that is newer than the running version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    /// `None` when it has no installer, or one that could not be checked.
    pub installer: Option<Installer>,
}

/// What an answer of [`LATEST_RELEASE`] means to someone who runs a certain version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// Not the description of a release: an error message, a sign-in page, broken JSON.
    Unclear,
    /// The newest release is not newer, or not finished.
    NothingNewer,
    Newer(Release),
}

/// How far a version is; a release follows its candidates.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Stage {
    Alpha(u32),
    Beta(u32),
    Candidate(u32),
    Release,
}

/// A version as something to compare: number by number, then by stage.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Version {
    numbers: [u32; 4],
    stage: Stage,
}

/// One to six digits and nothing else.
fn number(text: &str) -> Option<u32> {
    let digits = (1..=6).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit());
    digits.then(|| text.parse().ok()).flatten()
}

impl Stage {
    /// `rc2` or `rc.2`.
    fn parse(text: &str) -> Option<Self> {
        let (name, rest) = text.split_at(text.find(|c: char| !c.is_ascii_lowercase())?);
        let number = number(rest.strip_prefix('.').unwrap_or(rest))?;
        match name {
            "alpha" => Some(Self::Alpha(number)),
            "beta" => Some(Self::Beta(number)),
            "rc" => Some(Self::Candidate(number)),
            _ => None,
        }
    }
}

impl Version {
    /// `1.10.0` or `1.0.0-rc2`: one to four numbers with dots between them, and maybe a stage.
    fn parse(text: &str) -> Option<Self> {
        let (plain, stage) = match text.split_once('-') {
            None => (text, Stage::Release),
            Some((plain, stage)) => (plain, Stage::parse(stage)?),
        };
        let mut numbers = [0; 4];
        for (index, part) in plain.split('.').enumerate() {
            *numbers.get_mut(index)? = number(part)?;
        }
        Some(Self { numbers, stage })
    }
}

/// Whether `version` comes after `running`. Text that is not a version is never newer, and nothing
/// is newer than such text.
pub fn is_newer(version: &str, running: &str) -> bool {
    match (Version::parse(version), Version::parse(running)) {
        (Some(version), Some(running)) => version > running,
        _ => false,
    }
}

fn installer_name(version: &str) -> String {
    format!("{INSTALLER_START}{version}{INSTALLER_END}")
}

/// The version of an installer, by its file name.
pub(crate) fn installer_version(file_name: &str) -> Option<&str> {
    let version = file_name
        .strip_prefix(INSTALLER_START)?
        .strip_suffix(INSTALLER_END)?;
    Version::parse(version).map(|_| version)
}

/// Read GitHub's description of a release for someone who runs version `running`.
pub fn read_answer(json: &[u8], running: &str) -> Answer {
    let release: Value = serde_json::from_slice(json).unwrap_or_default();
    let Some(tag) = release["tag_name"].as_str().filter(|tag| !tag.is_empty()) else {
        return Answer::Unclear;
    };
    let version = tag.strip_prefix('v').unwrap_or(tag);
    // GitHub never names a draft or a pre-release as the latest; an answer that does not say so is
    // not trusted either.
    let finished = release["draft"] == false && release["prerelease"] == false;
    if !finished || !is_newer(version, running) {
        return Answer::NothingNewer;
    }
    Answer::Newer(Release {
        version: version.to_owned(),
        installer: installer_in(&release["assets"], tag, version),
    })
}

/// The installer among the files of a release: the one with exactly its name and its address in this
/// repository, if GitHub gives a size and a SHA-256 to check it with.
fn installer_in(assets: &Value, tag: &str, version: &str) -> Option<Installer> {
    let file_name = installer_name(version);
    let url = format!("{DOWNLOADS}{tag}/{file_name}");
    let asset = assets
        .as_array()?
        .iter()
        .find(|asset| asset["name"].as_str() == Some(file_name.as_str()))?;
    let sha256 = asset["digest"]
        .as_str()?
        .to_ascii_lowercase()
        .strip_prefix("sha256:")?
        .to_owned();
    let size = asset["size"].as_u64()?;
    let checkable = sha256.len() == 64
        && sha256.bytes().all(|b| b.is_ascii_hexdigit())
        && (1..=LARGEST_INSTALLER).contains(&size);
    (checkable && asset["browser_download_url"].as_str() == Some(url.as_str())).then_some(
        Installer {
            version: version.to_owned(),
            file_name,
            url,
            size,
            sha256,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const HEX: &str = "71bcac8b195b99dbabd11132304d31020b6c56886593bab4abe37bda9f8704f6";

    /// What api.github.com answers, as it did for 1.0.0-rc2 (the parts that matter and some that
    /// do not).
    fn release(version: &str) -> Value {
        let name = format!("impro-{version}-x64-setup.exe");
        json!({
            "url": "https://api.github.com/repos/LesToqz/impro/releases/1",
            "html_url": format!("https://github.com/LesToqz/impro/releases/tag/v{version}"),
            "id": 1,
            "author": {"login": "LesToqz", "type": "User"},
            "tag_name": format!("v{version}"),
            "target_commitish": "main",
            "name": format!("Impro {version} · Windows installer"),
            "draft": false,
            "prerelease": false,
            "published_at": "2026-12-23T08:18:00Z",
            "assets": [
                {
                    "id": 2,
                    "name": name,
                    "label": "",
                    "content_type": "application/x-msdownload",
                    "state": "uploaded",
                    "size": 20654327,
                    "digest": format!("sha256:{HEX}"),
                    "browser_download_url":
                        format!("https://github.com/LesToqz/impro/releases/download/v{version}/{name}"),
                },
                {"id": 3, "name": "SHA256SUMS.txt", "size": 96},
            ],
            "body": "What is new, with \"quotes\" and – other characters",
        })
    }
    fn read(answer: &Value, running: &str) -> Answer {
        read_answer(answer.to_string().as_bytes(), running)
    }
    fn installer(answer: &Value) -> Option<Installer> {
        match read(answer, "1.0.0") {
            Answer::Newer(release) => release.installer,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn versions_compare_number_by_number_and_a_release_follows_its_candidates() {
        for (version, running) in [
            ("1.0.1", "1.0.0"),
            ("1.0.10", "1.0.9"),
            ("1.10.0", "1.9.9"),
            ("2.0", "1.99.99"),
            ("1.0.0", "1.0.0-rc2"),
            ("1.0.0-rc3", "1.0.0-rc2"),
            ("1.0.0-rc10", "1.0.0-rc9"),
            ("1.0.0-rc.2", "1.0.0-rc1"),
            ("1.0.1-rc1", "1.0.0"),
            ("1.0.0-beta1", "1.0.0-alpha9"),
            ("1.0.0-rc1", "1.0.0-beta4"),
        ] {
            assert!(is_newer(version, running), "{version} after {running}");
            assert!(!is_newer(running, version), "{running} before {version}");
        }
        for same in ["1.0.0", "1.0.0-rc2"] {
            assert!(!is_newer(same, same), "{same}");
        }
        assert!(!is_newer("1.1", "1.1.0"));
        assert!(!is_newer("1.0.0-rc.2", "1.0.0-rc2"));
    }

    #[test]
    fn text_that_is_not_a_version_is_never_newer() {
        for text in [
            "",
            "v1.2.0",
            "1..2",
            "1.2.",
            ".1",
            "one",
            "1.2.3.4.5",
            "1.-2",
            "+1.2",
            "9999999.0",
            "1.2 ",
            "1.2.0-",
            "1.2.0-rc",
            "1.2.0-rc1a",
            "1.2.0-rc-1",
            "1.2.0-RC1",
            "1.2.0-nightly",
            "1.2.0-rc1-x64",
            "١.٢",
        ] {
            assert!(!is_newer(text, "0.1"), "{text:?}");
            assert!(!is_newer("99.0", text), "{text:?}");
        }
    }

    #[test]
    fn a_newer_release_is_offered_with_its_installer() {
        let Answer::Newer(found) = read(&release("1.0.0-rc3"), "1.0.0-rc2") else {
            panic!("a newer candidate");
        };
        assert_eq!(found.version, "1.0.0-rc3");
        let installer = found.installer.unwrap();
        assert_eq!(installer.version, "1.0.0-rc3");
        assert_eq!(installer.file_name, "impro-1.0.0-rc3-x64-setup.exe");
        assert_eq!(
            installer.url,
            "https://github.com/LesToqz/impro/releases/download/v1.0.0-rc3/impro-1.0.0-rc3-x64-setup.exe"
        );
        assert_eq!((installer.size, &*installer.sha256), (20654327, HEX));
        assert!(matches!(
            read(&release("1.0.0"), "1.0.0-rc2"),
            Answer::Newer(_)
        ));
        assert!(matches!(
            read(&release("1.10.0"), "1.9.0"),
            Answer::Newer(_)
        ));
    }

    #[test]
    fn the_same_or_an_older_version_is_nothing_new() {
        for running in ["1.0.1", "1.0.2", "1.1.0", "1.1.0-rc1", "2.0.0"] {
            assert_eq!(
                read(&release("1.0.1"), running),
                Answer::NothingNewer,
                "{running}"
            );
        }
    }

    #[test]
    fn a_draft_or_a_pre_release_is_not_offered() {
        for key in ["draft", "prerelease"] {
            for value in [json!(true), Value::Null, json!("false"), json!(0)] {
                let mut answer = release("1.0.1");
                answer[key] = value;
                assert_eq!(read(&answer, "1.0.0"), Answer::NothingNewer, "{key}");
            }
            let mut answer = release("1.0.1");
            answer.as_object_mut().unwrap().remove(key); // not said to be finished
            assert_eq!(read(&answer, "1.0.0"), Answer::NothingNewer, "{key}");
        }
    }

    #[test]
    fn a_release_without_its_installer_says_so() {
        let mut answer = release("1.0.1");
        assert!(installer(&answer).is_some());
        answer["assets"][0]["name"] = json!("impro-1.0.0-x64-setup.exe");
        assert_eq!(installer(&answer), None);
        for assets in [json!([]), Value::Null, json!([1, "two", null]), json!({})] {
            answer["assets"] = assets;
            assert_eq!(installer(&answer), None);
        }
    }

    #[test]
    fn an_installer_that_cannot_be_checked_is_not_offered() {
        for digest in [
            Value::Null,
            json!(""),
            json!("sha256:"),
            json!(HEX),
            json!(format!("md5:{HEX}")),
            json!(format!("sha512:{HEX}")),
            json!(format!("sha256:{}", &HEX[1..])),
            json!(format!("sha256:{HEX}0")),
            json!(format!("sha256:{}g", &HEX[1..])),
            json!(5),
        ] {
            let mut answer = release("1.0.1");
            answer["assets"][0]["digest"] = digest.clone();
            assert_eq!(installer(&answer), None, "{digest}");
        }
        for size in [
            Value::Null,
            json!(0),
            json!(-1),
            json!("100"),
            json!(1.5),
            json!(1_u64 << 40),
        ] {
            let mut answer = release("1.0.1");
            answer["assets"][0]["size"] = size.clone();
            assert_eq!(installer(&answer), None, "{size}");
        }
        // GitHub writes the digits small; large ones mean the same.
        let mut answer = release("1.0.1");
        answer["assets"][0]["digest"] = json!(format!("sha256:{}", HEX.to_uppercase()));
        assert_eq!(installer(&answer).unwrap().sha256, HEX);
    }

    #[test]
    fn an_installer_from_anywhere_else_is_not_offered() {
        for url in [
            "https://example.com/LesToqz/impro/releases/download/v1.0.1/impro-1.0.1-x64-setup.exe",
            "https://github.com.example.com/LesToqz/impro/releases/download/v1.0.1/impro-1.0.1-x64-setup.exe",
            "https://github.com/somebody/impro/releases/download/v1.0.1/impro-1.0.1-x64-setup.exe",
            "https://github.com/LesToqz/impro/releases/download/v1.0.0/impro-1.0.1-x64-setup.exe",
            "https://github.com/LesToqz/impro/releases/download/v1.0.1/../../../../../somebody/x/impro-1.0.1-x64-setup.exe",
            "https://github.com/LesToqz/impro/releases/download/v1.0.1/impro-1.0.1-x64-setup.exe?x",
            "http://github.com/LesToqz/impro/releases/download/v1.0.1/impro-1.0.1-x64-setup.exe",
            "file:///C:/impro-1.0.1-x64-setup.exe",
            "",
        ] {
            let mut answer = release("1.0.1");
            answer["assets"][0]["browser_download_url"] = json!(url);
            assert_eq!(installer(&answer), None, "{url}");
        }
    }

    #[test]
    fn anything_but_a_release_is_unclear() {
        let whole = release("1.0.1").to_string();
        for text in [
            "",
            &whole[..whole.len() / 2],
            "<html>Sign in to this network</html>",
            "null",
            "[]",
            "7",
            "{}",
            r#"{"message":"API rate limit exceeded"}"#,
            r#"{"tag_name":112}"#,
            r#"{"tag_name":""}"#,
        ] {
            assert_eq!(
                read_answer(text.as_bytes(), "1.0.0"),
                Answer::Unclear,
                "{text}"
            );
        }
        assert_eq!(read_answer(b"\xff\xfe{", "1.0.0"), Answer::Unclear);
    }

    #[test]
    fn installers_are_told_by_their_names() {
        assert_eq!(
            installer_version("impro-1.0.0-rc2-x64-setup.exe"),
            Some("1.0.0-rc2")
        );
        assert_eq!(installer_version(&installer_name("1.2.3")), Some("1.2.3"));
        for name in [
            "impro-1.0.0-x64-portable.zip",
            "impro--x64-setup.exe",
            "impro-x64-setup.exe",
            "impro-notes-x64-setup.exe",
            "setup.exe",
            "",
        ] {
            assert_eq!(installer_version(name), None, "{name}");
        }
    }
}
