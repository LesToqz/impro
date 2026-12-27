//! Blocking file helpers. Panel operations call these on workers.
use impro_core::textfile::{self, Encoding};
#[cfg(unix)]
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
    time::SystemTime,
};
pub const MAX_FILE_SIZE: usize = 5 * 1024 * 1024;
#[derive(Clone, Debug)]
pub struct Document {
    pub text: String,
    /// `LF`, `CRLF` or, if the file has both, `Mixed`.
    pub ending: &'static str,
    pub encoding: Encoding,
    /// Which line ends are CRLF, one entry for each, in a file that has both kinds.
    pub line_ends: Option<Arc<Vec<bool>>>,
    pub mtime: SystemTime,
    pub resolved_path: PathBuf,
}
/// How a file stores its text: what a tab has to remember to save it the same way.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Format {
    pub ending: &'static str,
    pub encoding: Encoding,
    pub line_ends: Option<Arc<Vec<bool>>>,
}
impl Document {
    pub(crate) fn format(&self) -> Format {
        Format {
            ending: self.ending,
            encoding: self.encoding,
            line_ends: self.line_ends.clone(),
        }
    }
}
fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}
pub fn detect_line_ending(text: &str) -> &'static str {
    if text.contains("\r\n") {
        "CRLF"
    } else {
        "LF"
    }
}
pub fn read_file(path: impl AsRef<Path>) -> io::Result<Document> {
    let path = path.as_ref();
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    options.custom_flags(libc::O_NONBLOCK);
    let stream = options.open(path)?;
    let meta = stream.metadata()?;
    if !meta.is_file() {
        return Err(invalid("it is not a regular file"));
    }
    if meta.len() > MAX_FILE_SIZE as u64 {
        return Err(invalid("it is larger than 5 MB"));
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    stream
        .take(MAX_FILE_SIZE as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_FILE_SIZE {
        return Err(invalid("it is larger than 5 MB"));
    }
    let (text, encoding) =
        textfile::decode(bytes).ok_or_else(|| invalid("it is not a text file"))?;
    let line_ends = textfile::mixed_line_ends(&text).map(Arc::new);
    Ok(Document {
        ending: if line_ends.is_some() {
            "Mixed"
        } else {
            detect_line_ending(&text)
        },
        encoding,
        line_ends,
        text: text.replace("\r\n", "\n"),
        mtime: meta.modified()?,
        resolved_path: impro_core::platform::canonicalize(path).unwrap_or_else(|_| absolute(path)),
    })
}
/// Write `text` as UTF-8 with the line ends `ending` (`LF` or `CRLF`).
pub fn atomic_write(path: impl AsRef<Path>, text: &str, ending: &str) -> io::Result<SystemTime> {
    if ending == "CRLF" {
        replace(path.as_ref(), text.replace('\n', "\r\n").as_bytes())
    } else {
        replace(path.as_ref(), text.as_bytes())
    }
}
/// Write `text` the way the file was before, when its text was `saved` (needed for a file with
/// mixed line ends only). Lines that did not change keep their line end.
pub(crate) fn save(
    path: &Path,
    text: &str,
    saved: Option<&str>,
    format: &Format,
) -> io::Result<(SystemTime, Format)> {
    let mut format = format.clone();
    let mut kept = None;
    if let (Some(ends), Some(saved)) = (&format.line_ends, saved) {
        let ends = textfile::keep_line_ends(saved, ends, text);
        kept = Some(textfile::with_line_ends(text, &ends));
        // The last line of one kind may be gone.
        (format.ending, format.line_ends) = match (ends.contains(&true), ends.contains(&false)) {
            (true, true) => ("Mixed", Some(Arc::new(ends))),
            (true, false) => ("CRLF", None),
            _ => ("LF", None),
        };
    } else if format.ending == "CRLF" {
        kept = Some(text.replace('\n', "\r\n"));
    }
    let text = kept.as_deref().unwrap_or(text);
    Ok((replace(path, &format.encoding.encode(text))?, format))
}
/// Follow symlinks, preserve mode, sync and replace in the destination directory.
fn replace(path: &Path, bytes: &[u8]) -> io::Result<SystemTime> {
    let target = resolve_target(path)?;
    let parent = target.parent().unwrap_or_else(|| Path::new("."));
    #[cfg(unix)]
    let mode = match target.metadata() {
        Ok(m) => m.permissions().mode(),
        Err(e) if e.kind() == io::ErrorKind::NotFound => 0o644,
        Err(e) => return Err(e),
    };
    #[cfg(windows)]
    let permissions = match target.metadata() {
        Ok(meta) => Some(meta.permissions()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error),
    };
    // MoveFileExW cannot replace a read-only destination. Leave it untouched,
    // rather than clearing the user's read-only attribute to force a save.
    #[cfg(windows)]
    if permissions.as_ref().is_some_and(fs::Permissions::readonly) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "File is read-only",
        ));
    }
    let mut temp = tempfile::Builder::new()
        .prefix(".impro-")
        .tempfile_in(parent)?;
    temp.write_all(bytes)?;
    #[cfg(unix)]
    temp.as_file()
        .set_permissions(fs::Permissions::from_mode(mode))?;
    temp.as_file().sync_all()?;
    let _saved = temp.persist(&target).map_err(|e| e.error)?;
    // tempfile clears FILE_ATTRIBUTE_TEMPORARY while persisting on Windows;
    // apply the preserved permissions afterwards so they are not overwritten.
    #[cfg(windows)]
    if let Some(permissions) = permissions {
        _saved.set_permissions(permissions)?;
    }
    // Opening directories as files for fsync is a Unix operation. persist uses
    // MoveFileExW(REPLACE_EXISTING) on Windows and replaces an existing file.
    #[cfg(unix)]
    fs::File::open(parent)?.sync_all()?;
    target.metadata()?.modified()
}
fn resolve_target(path: &Path) -> io::Result<PathBuf> {
    // canonicalize alone cannot resolve a dangling symlink to a new file.
    let mut target = absolute(path);
    for _ in 0..40 {
        match fs::read_link(&target) {
            Ok(link) => {
                target = if link.is_absolute() {
                    link
                } else {
                    target.parent().unwrap_or(Path::new("/")).join(link)
                }
            }
            Err(e)
                if e.kind() == io::ErrorKind::InvalidInput
                    || e.kind() == io::ErrorKind::NotFound
                    // Windows read_link reports ERROR_NOT_A_REPARSE_POINT for
                    // ordinary files, rather than Unix's InvalidInput.
                    || (cfg!(windows) && e.raw_os_error() == Some(4390)) =>
            {
                let parent = target.parent().unwrap_or(Path::new("/"));
                return Ok(impro_core::platform::canonicalize(parent)?
                    .join(target.file_name().unwrap_or_default()));
            }
            Err(e) => return Err(e),
        }
    }
    Err(invalid("Too many symbolic links"))
}
pub(crate) fn absolute(path: &Path) -> PathBuf {
    let source = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| "/".into())
            .join(path)
    };
    let mut result = PathBuf::new();
    for part in source.components() {
        match part {
            std::path::Component::ParentDir => {
                result.pop();
            }
            std::path::Component::CurDir => {}
            _ => result.push(part),
        }
    }
    result
}
/// Lossless local path representation for GObject string signals, including non-UTF-8 names.
pub(crate) fn path_signal(path: &Path) -> String {
    glib::filename_to_uri(path, None)
        .map(|s| s.to_string())
        .unwrap_or_else(|_| path.to_string_lossy().into_owned())
}
pub fn leading_whitespace(line: &str) -> &str {
    &line[..line
        .bytes()
        .take_while(|c| *c == b' ' || *c == b'\t')
        .count()]
}
pub fn unindent(line: &str, width: usize) -> &str {
    if let Some(rest) = line.strip_prefix('\t') {
        rest
    } else {
        line.get(line.bytes().take_while(|c| *c == b' ').count().min(width)..)
            .unwrap_or(line)
    }
}
/// One more indent for a line; an empty line stays empty.
pub fn indent(line: &str, unit: &str) -> String {
    if line.is_empty() {
        String::new()
    } else {
        format!("{unit}{line}")
    }
}
/// Where the character offset `mark` of `old` belongs once its lines are those of `new`, which
/// differ at their starts, and by `tail` characters more (or fewer) at their ends: with the text
/// it stood at, or still at the start of its line.
pub fn follow_lines(old: &str, new: &str, mark: usize, tail: isize) -> usize {
    let (mut before, mut after) = (0, 0);
    for (old, new) in old.split('\n').zip(new.split('\n')) {
        let (was, is) = (old.chars().count(), new.chars().count());
        if mark <= before + was {
            let column = mark - before;
            // Without what was added or removed behind the text of the line.
            let tail = if old == new { 0 } else { tail };
            let was = was.saturating_sub(tail.min(0).unsigned_abs());
            let is = is.saturating_sub(tail.max(0).unsigned_abs());
            return after
                + if column == 0 {
                    0
                } else {
                    (column + is).saturating_sub(was).min(is)
                };
        }
        before += was + 1;
        after += is + 1;
    }
    mark - before + after
}
/// Where two texts differ: the start and end of that part in `old`, in characters, and what
/// stands there in `new`.
pub fn difference<'a>(old: &str, new: &'a str) -> (usize, usize, &'a str) {
    let same = |(a, b): &(char, char)| a == b;
    let bytes = |(c, _): (char, char)| c.len_utf8();
    let head: usize = old
        .chars()
        .zip(new.chars())
        .take_while(same)
        .map(bytes)
        .sum();
    let tail: usize = old[head..]
        .chars()
        .rev()
        .zip(new[head..].chars().rev())
        .take_while(same)
        .map(bytes)
        .sum();
    let start = old[..head].chars().count();
    let length = old[head..old.len() - tail].chars().count();
    (start, start + length, &new[head..new.len() - tail])
}
#[cfg(test)]
mod line_tests {
    use super::{difference, follow_lines, indent, unindent};
    #[test]
    fn difference_is_the_smallest_replaced_part() {
        for (old, new, expected) in [
            ("same", "same", (4, 4, "")),
            ("", "new", (0, 0, "new")),
            ("old", "", (0, 3, "")),
            ("one two three", "one 2 three", (4, 7, "2")),
            ("aa", "aaa", (2, 2, "a")),
            ("aaa", "aa", (2, 3, "")),
            ("\u{e9}\u{1f600}x", "\u{e9}\u{1f601}x", (1, 2, "\u{1f601}")),
        ] {
            assert_eq!(difference(old, new), expected, "{old} -> {new}");
        }
    }
    #[test]
    fn indent_and_unindent_are_opposites_and_leave_empty_lines_alone() {
        for unit in ["    ", "\t"] {
            for line in ["", "x", "  x", "\tx"] {
                assert_eq!(unindent(&indent(line, unit), 4), line);
            }
        }
        assert_eq!(indent("", "    "), "");
    }
    #[test]
    fn marks_follow_their_text_when_line_starts_change() {
        let (old, new) = ("one\n\n  tw\u{f6}\n", "    one\n\n      tw\u{f6}\n");
        // Line starts stay line starts; everything else moves with its character.
        for (mark, moved) in [(0, 0), (1, 5), (3, 7), (4, 8), (5, 9), (7, 15), (10, 18)] {
            assert_eq!(follow_lines(old, new, mark, 0), moved, "{mark}");
        }
        for (mark, moved) in [(0, 0), (5, 1), (7, 3), (8, 4), (9, 5), (15, 7), (18, 10)] {
            assert_eq!(follow_lines(new, old, mark, 0), moved, "{mark}");
        }
        // A mark behind the changed lines keeps its distance to them.
        assert_eq!(follow_lines("a", "  a", 2, 0), 4);
        assert_eq!(follow_lines("a\nb", "# a\n# b", 3, 0), 7);
        // Text behind the lines: a mark at the end of a line stays in front of it.
        let (old, new) = ("a\n\nbc", "<!-- a -->\n\n<!-- bc -->");
        for (mark, moved) in [(0, 0), (1, 6), (2, 11), (3, 12), (4, 18), (5, 19)] {
            assert_eq!(follow_lines(old, new, mark, 4), moved, "{mark}");
        }
        for (mark, moved) in [(0, 0), (6, 1), (10, 1), (11, 2), (12, 3), (18, 4), (23, 5)] {
            assert_eq!(follow_lines(new, old, mark, -4), moved, "{mark}");
        }
    }
}

#[cfg(test)]
mod line_ending_tests {
    #[cfg(windows)]
    // The lint targets Unix world-writable files; on Windows this only clears the read-only attribute.
    #[allow(clippy::permissions_set_readonly_false)]
    #[test]
    fn read_only_save_preserves_original_attribute_and_contents() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("read-only.txt");
        std::fs::write(&path, "original").unwrap();
        let mut permissions = path.metadata().unwrap().permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&path, permissions.clone()).unwrap();
        let result = super::atomic_write(&path, "replacement", "LF");
        let still_read_only = path.metadata().unwrap().permissions().readonly();
        permissions.set_readonly(false);
        std::fs::set_permissions(&path, permissions).unwrap();
        assert_eq!(
            result.unwrap_err().kind(),
            std::io::ErrorKind::PermissionDenied
        );
        assert!(still_read_only);
        assert_eq!(std::fs::read_to_string(path).unwrap(), "original");
    }
    #[test]
    fn crlf_is_normalized_for_editing_and_restored_on_atomic_save() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lines.txt");
        std::fs::write(&path, b"first\r\nsecond\r\n").unwrap();
        let doc = super::read_file(&path).unwrap();
        assert_eq!(doc.text, "first\nsecond\n");
        assert_eq!(doc.ending, "CRLF");
        super::atomic_write(&path, &doc.text, doc.ending).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"first\r\nsecond\r\n");
    }
    #[test]
    fn a_file_is_saved_the_way_it_was() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lines.txt");
        // Both kinds of line ends, in Windows-1252.
        std::fs::write(&path, b"caf\xe9\r\ntwo\nthree\r\n").unwrap();
        let doc = super::read_file(&path).unwrap();
        assert_eq!(doc.text, "caf\u{e9}\ntwo\nthree\n");
        assert_eq!(
            (doc.ending, doc.encoding.label()),
            ("Mixed", "Windows-1252")
        );
        let text = "caf\u{e9}\n2\nthree\nfour\n";
        let (_, format) = super::save(&path, text, Some(&doc.text), &doc.format()).unwrap();
        assert_eq!(
            std::fs::read(&path).unwrap(),
            b"caf\xe9\r\n2\nthree\r\nfour\r\n"
        );
        assert_eq!(format.ending, "Mixed");
        // Without the only LF line it is a file with CRLF.
        let next = "caf\u{e9}\nthree\n";
        let (_, format) = super::save(&path, next, Some(text), &format).unwrap();
        assert_eq!((format.ending, format.line_ends), ("CRLF", None));
    }
}
