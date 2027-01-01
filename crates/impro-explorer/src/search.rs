//! Project search core, independent of GTK.
//!
//! Match coordinates are zero-based *character* offsets (what `GtkTextBuffer` counts), not
//! bytes. A match's preview string carries the character offset of its shortened display
//! line. Everything here runs on worker threads; the panel in `searchpanel.rs` only
//! renders what this module streams.
use crate::pool::CancelToken;
pub use impro_core::walk::{is_skip_dir, SKIP_DIRS};
use impro_core::{fsops::absolute, text::casefold, textfile, walk::Rules};
use regex::{Regex, RegexBuilder};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, AtomicUsize, Ordering},
    mpsc, Arc, Mutex, OnceLock,
};

/// Larger files are not searched; the editor does not open them either.
pub const MAX_FILE_SIZE: usize = 5 * 1024 * 1024;
/// Longest preview line shown for a match, in characters.
pub const MAX_PREVIEW: usize = 200;

/// [`SKIP_DIRS`] in alphabetical order (the settings page lists them that way).
pub fn skip_dirs_sorted() -> Vec<&'static str> {
    let mut names = SKIP_DIRS.to_vec();
    names.sort_unstable();
    names
}

/// A query the user can correct.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchError(pub String);

impl std::fmt::Display for SearchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for SearchError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Match {
    pub line: usize,
    pub column: usize,
    pub length: usize,
    pub line_text: String,
    /// Character offset of `line_text` within the original line.
    pub preview_offset: usize,
}

/// Content hits for one absolute path, in source order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileGroup {
    pub path: PathBuf,
    pub relative_path: String,
    pub matches: Vec<Match>,
    pub is_current: bool,
}

/// Content groups followed by separate absolute basename hits.
///
/// Totals describe retained content matches only. Cancelled scans return their partial
/// results; `truncated` indicates an actual match omitted by a limit.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchResults {
    pub groups: Vec<FileGroup>,
    pub file_names: Vec<PathBuf>,
    pub truncated: bool,
    pub total_matches: usize,
    pub total_files: usize,
    /// Text files that are larger than [`MAX_FILE_SIZE`], whose contents were not searched.
    pub too_large: usize,
}

#[derive(Clone, Debug)]
pub struct SearchOptions {
    pub case_sensitive: bool,
    pub regex: bool,
    pub current_path: Option<PathBuf>,
    pub max_per_file: usize,
    pub max_total: usize,
}

impl Default for SearchOptions {
    fn default() -> Self {
        Self {
            case_sensitive: false,
            regex: false,
            current_path: None,
            max_per_file: 200,
            max_total: 1000,
        }
    }
}

/// Live text for paths: `Some` overrides the disk (unsaved editor buffers).
pub type TextProvider<'a> = &'a dyn Fn(&Path) -> Option<String>;

/// Live-text lookup for a list of paths: one main-thread round trip per call.
pub type Overlay<'a> = &'a mut dyn FnMut(&[PathBuf]) -> Vec<Option<String>>;

/// Read a file as search text: regular, at most [`MAX_FILE_SIZE`], and in an encoding the editor
/// opens. A NUL behind the first 8 KiB does not matter.
pub fn read_text(path: &Path) -> Option<String> {
    let regular = std::fs::symlink_metadata(path).is_ok_and(|meta| meta.is_file());
    match regular.then(|| read_file(path))? {
        Contents::Text(text) => Some(text),
        Contents::TooLarge | Contents::Other => None,
    }
}

enum Contents {
    Text(String),
    /// Text, but more than [`MAX_FILE_SIZE`].
    TooLarge,
    Other,
}

/// What is in a regular file. It is opened once: the first time, a virus scanner reads it as well,
/// and that takes far longer than all the rest.
fn read_file(path: &Path) -> Contents {
    fn read(path: &Path) -> Option<Contents> {
        use std::io::Read;
        let mut file = std::fs::File::open(path).ok()?;
        let size = file.metadata().ok().filter(|meta| meta.is_file())?.len();
        // Binary files are rejected after their first block instead of being read whole.
        let mut data = vec![0u8; size.min(8192) as usize];
        file.read_exact(&mut data).ok()?;
        let large = size > MAX_FILE_SIZE as u64;
        let wide = data.starts_with(b"\xff\xfe") || data.starts_with(b"\xfe\xff");
        if data.contains(&0) && (large || !wide) {
            return None;
        }
        if large {
            return Some(Contents::TooLarge);
        }
        data.reserve((size as usize).saturating_sub(data.len()) + 1);
        file.take(MAX_FILE_SIZE as u64 + 1 - data.len() as u64)
            .read_to_end(&mut data)
            .ok()?;
        if data.len() > MAX_FILE_SIZE {
            return Some(Contents::TooLarge);
        }
        let text = match String::from_utf8(data) {
            Ok(text) => text,
            Err(error) => textfile::decode(error.into_bytes())?.0,
        };
        // The editor hides a byte order mark, and results count from the same place.
        Some(Contents::Text(match text.strip_prefix('\u{feff}') {
            Some(rest) => rest.to_owned(),
            None => text,
        }))
    }
    read(path).unwrap_or(Contents::Other)
}

type WalkHook = Arc<dyn Fn(&CancelToken) + Send + Sync>;

fn walk_hooks() -> &'static Mutex<HashMap<PathBuf, WalkHook>> {
    static HOOKS: OnceLock<Mutex<HashMap<PathBuf, WalkHook>>> = OnceLock::new();
    HOOKS.get_or_init(Default::default)
}

/// Test seam: run `hook` whenever a search enumerates `root` (e.g. to make a scan slow).
#[doc(hidden)]
pub fn set_walk_hook(root: &Path, hook: Option<WalkHook>) {
    let mut hooks = walk_hooks().lock().unwrap_or_else(|e| e.into_inner());
    match hook {
        Some(hook) => hooks.insert(root.to_path_buf(), hook),
        None => hooks.remove(root),
    };
}

pub(crate) fn fold(text: &str) -> String {
    if text.is_ascii() {
        text.to_ascii_lowercase()
    } else {
        casefold(text)
    }
}

/// Path of `path` relative to `root`, with `..` components when it lies outside.
pub fn relative_to(path: &Path, root: &Path) -> String {
    if let Ok(rest) = path.strip_prefix(root) {
        return rest.to_string_lossy().into_owned();
    }
    let a: Vec<_> = path.components().collect();
    let b: Vec<_> = root.components().collect();
    let common = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let mut out = PathBuf::new();
    for _ in common..b.len() {
        out.push("..");
    }
    for part in &a[common..] {
        out.push(part.as_os_str());
    }
    if out.as_os_str().is_empty() {
        ".".into()
    } else {
        out.to_string_lossy().into_owned()
    }
}

/// Every regular, non-symlink file below `root` that Git does not ignore, outside [`SKIP_DIRS`], by
/// case-folded relative path. Files are not opened here.
pub fn project_files(root: &Path, cancel: Option<&CancelToken>) -> Vec<PathBuf> {
    let root = absolute(root);
    if let Some(hook) = walk_hooks()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&root)
        .cloned()
    {
        hook(cancel.unwrap_or(&CancelToken::new()));
    }
    let mut paths = Vec::new();
    let mut stack = vec![(root.clone(), Rules::above(&root))];
    while let Some((directory, rules)) = stack.pop() {
        if cancel.is_some_and(CancelToken::is_cancelled) {
            return Vec::new();
        }
        let Ok(listing) = std::fs::read_dir(&directory) else {
            continue;
        };
        let listing: Vec<_> = listing.flatten().collect();
        let rules = rules.enter_listed(&directory, &listing);
        for entry in listing {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            if kind.is_dir() {
                if !is_skip_dir(&entry.file_name().to_string_lossy()) && !rules.skip(&path, true) {
                    stack.push((path, rules.clone()));
                }
            } else if kind.is_file() && !rules.skip(&path, false) {
                paths.push(path);
            }
        }
    }
    if cancel.is_some_and(CancelToken::is_cancelled) {
        return Vec::new();
    }
    paths.sort_by_cached_key(|path| {
        let relative = relative_to(path, &root);
        (fold(&relative), relative)
    });
    paths
}

/// Eligible absolute text-file paths in stable relative-path order.
pub fn iter_project_files(root: &Path) -> impl Iterator<Item = PathBuf> {
    project_files(root, None)
        .into_iter()
        .filter(|path| read_text(path).is_some())
}

/// Files for the quick switcher: [`SKIP_DIRS`], what Git ignores and (unless `show_hidden`)
/// dot-entries are left out; directories are visited depth-first in name order, at most `limit` files.
pub fn list_project_files(root: &Path, show_hidden: bool, limit: usize) -> Vec<PathBuf> {
    fn visit(dir: &Path, rules: &Rules, show_hidden: bool, limit: usize, out: &mut Vec<PathBuf>) {
        if out.len() >= limit {
            return;
        }
        let Ok(listing) = std::fs::read_dir(dir) else {
            return;
        };
        let listing: Vec<_> = listing.flatten().collect();
        let rules = rules.enter_listed(dir, &listing);
        let (mut dirs, mut files) = (Vec::new(), Vec::new());
        for entry in listing {
            let name = entry.file_name().to_string_lossy().into_owned();
            let is_dir = entry
                .file_type()
                .map(|kind| kind.is_dir() || (kind.is_symlink() && entry.path().is_dir()))
                .unwrap_or(false);
            let symlink = entry.file_type().is_ok_and(|kind| kind.is_symlink());
            if rules.skip(&entry.path(), is_dir) {
                continue;
            }
            if is_dir {
                if !is_skip_dir(&name) && (show_hidden || !name.starts_with('.')) && !symlink {
                    dirs.push((name, entry.path()));
                }
            } else if show_hidden || !name.starts_with('.') {
                files.push((name, entry.path()));
            }
        }
        files.sort();
        dirs.sort();
        for (_, path) in files {
            out.push(path);
            if out.len() >= limit {
                return;
            }
        }
        for (_, path) in dirs {
            visit(&path, &rules, show_hidden, limit, out);
            if out.len() >= limit {
                return;
            }
        }
    }
    let mut out = Vec::new();
    let root = absolute(root);
    visit(&root, &Rules::above(&root), show_hidden, limit, &mut out);
    out
}

fn describe(error: &regex::Error) -> String {
    match error {
        regex::Error::Syntax(message) => message
            .lines()
            .rev()
            .find_map(|line| line.strip_prefix("error: "))
            .unwrap_or(message)
            .to_owned(),
        regex::Error::CompiledTooBig(_) => "pattern too large".to_owned(),
        other => other.to_string(),
    }
}

fn pattern(query: &str, case_sensitive: bool, regex: bool) -> Result<Regex, SearchError> {
    let source = if regex {
        query.to_owned()
    } else {
        regex::escape(query)
    };
    RegexBuilder::new(&source)
        .case_insensitive(!case_sensitive)
        .build()
        .map_err(|error| SearchError(format!("Invalid regular expression: {}", describe(&error))))
}

/// `str.isspace()` of the original implementation (adds the ASCII separators U+001C..1F).
fn is_space(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

/// Lines split at every Unicode line boundary; a trailing separator adds no empty line.
pub fn splitlines(text: &str) -> impl Iterator<Item = &str> {
    let bytes = text.as_bytes();
    let (mut start, mut scan) = (0usize, 0usize);
    std::iter::from_fn(move || {
        if start >= bytes.len() {
            return None;
        }
        while scan < bytes.len() {
            // Separators start on a character boundary: ASCII, U+0085 or U+2028/2029.
            let width = match bytes[scan] {
                b'\n' | 0x0b | 0x0c | 0x1c | 0x1d | 0x1e => 1,
                b'\r' if bytes.get(scan + 1) == Some(&b'\n') => 2,
                b'\r' => 1,
                0xc2 if bytes.get(scan + 1) == Some(&0x85) => 2,
                0xe2 if bytes.get(scan + 1) == Some(&0x80)
                    && matches!(bytes.get(scan + 2), Some(0xa8 | 0xa9)) =>
                {
                    3
                }
                _ => 0,
            };
            if width > 0 {
                let line = &text[start..scan];
                scan += width;
                start = scan;
                return Some(line);
            }
            scan += 1;
        }
        let line = &text[start..];
        start = bytes.len();
        Some(line)
    })
}

/// Call `accept` for every non-empty match, line by line; stop when it returns `false`.
fn scan_text(text: &str, pattern: &Regex, mut accept: impl FnMut(Match) -> bool) {
    for (line_no, line) in splitlines(text).enumerate() {
        let (mut byte_pos, mut char_pos) = (0usize, 0usize);
        for found in pattern.find_iter(line) {
            if found.is_empty() {
                continue;
            }
            char_pos += line[byte_pos..found.start()].chars().count();
            byte_pos = found.start();
            let length = line[found.range()].chars().count();
            if !accept(preview(
                line_no,
                line,
                char_pos,
                found.start(),
                found.end(),
                length,
            )) {
                return;
            }
        }
    }
}

/// Shorten a long line around the match, keeping a little leading context.
fn preview(
    line_no: usize,
    line: &str,
    start_c: usize,
    start_b: usize,
    end_b: usize,
    length: usize,
) -> Match {
    // Retain whitespace that is itself part of the match.
    let stripped = line.trim_end_matches(is_space).len();
    let display = &line[..stripped.max(end_b)];
    // Leave room for the highlighted match in a narrow sidebar. Only the characters just
    // before the match matter, so long lines stay linear.
    let indent = display
        .chars()
        .take(start_c)
        .take_while(|c| is_space(*c))
        .count();
    let mut offset_c = (indent.min(start_c) as isize).max(start_c as isize - 4) as usize;
    let back = start_c - offset_c;
    let mut offset_b = if back == 0 {
        start_b
    } else {
        line[..start_b]
            .char_indices()
            .rev()
            .nth(back - 1)
            .map_or(0, |(i, _)| i)
    };
    for c in line[offset_b..start_b].chars() {
        if is_space(c) {
            offset_c += 1;
            offset_b += c.len_utf8();
        } else {
            break;
        }
    }
    let tail = &display[offset_b..];
    let cut = tail
        .char_indices()
        .nth(MAX_PREVIEW)
        .map_or(tail.len(), |(i, _)| i);
    Match {
        line: line_no,
        column: start_c,
        length,
        line_text: tail[..cut].to_owned(),
        preview_offset: offset_c,
    }
}

/// All matches of `query` in `text`; `preview_offset` locates the shortened line text.
pub fn find_in_text(
    text: &str,
    query: &str,
    case_sensitive: bool,
    regex: bool,
) -> Result<Vec<Match>, SearchError> {
    if query.is_empty() {
        return Ok(Vec::new());
    }
    let pattern = pattern(query, case_sensitive, regex)?;
    let mut found = Vec::new();
    scan_text(text, &pattern, |m| {
        found.push(m);
        true
    });
    Ok(found)
}

/// What a file has for a search.
#[derive(Default)]
struct Found {
    matches: Vec<Match>,
    /// There were more than may be shown.
    more: bool,
    too_large: bool,
}

/// How many threads read files for one search. One processor stays free for the window.
fn readers() -> usize {
    std::thread::available_parallelism().map_or(2, |n| n.get().saturating_sub(1).clamp(2, 8))
}

/// Search streaming: the current file first, then sorted project contents and basenames.
///
/// `progress` runs after the current file and after every project file with the results so
/// far (cheap to ignore, or to flush on a timer). Cancelling returns the partial results.
/// Totals count displayed content matches; `truncated` means at least one actual content
/// match was omitted. Once it is clear that there are more than `max_total`, no further file is
/// read.
pub fn search_stream(
    root: &Path,
    query: &str,
    options: &SearchOptions,
    mut overlay: Option<Overlay<'_>>,
    cancel: &CancelToken,
    progress: &mut dyn FnMut(&SearchResults),
) -> Result<SearchResults, SearchError> {
    let mut result = SearchResults::default();
    if query.is_empty() {
        progress(&result);
        return Ok(result);
    }
    let pattern = pattern(query, options.case_sensitive, options.regex)?;
    let root = if root.as_os_str().is_empty() {
        PathBuf::new()
    } else {
        absolute(root)
    };
    let current = options.current_path.as_deref().map(absolute);
    let max_total = options.max_total;
    let most = options.max_per_file.min(max_total);
    // A literal query that is absent from the whole text cannot match on any line.
    let prefilter = !options.regex;

    let scan = |pattern: &Regex, text: &str| {
        let mut found = Found::default();
        if prefilter && !pattern.is_match(text) {
            return found;
        }
        scan_text(text, pattern, |m| {
            found.more = found.matches.len() >= most;
            if !found.more {
                found.matches.push(m);
            }
            !found.more
        });
        found
    };
    let add = |result: &mut SearchResults, path: &Path, mut found: Found| {
        let room = max_total - result.total_matches;
        result.truncated |= found.more || found.matches.len() > room;
        result.too_large += usize::from(found.too_large);
        found.matches.truncate(room);
        if found.matches.is_empty() {
            return;
        }
        result.total_matches += found.matches.len();
        result.total_files += 1;
        result.groups.push(FileGroup {
            path: path.to_path_buf(),
            relative_path: if root.as_os_str().is_empty() {
                path.to_string_lossy().into_owned()
            } else {
                relative_to(path, &root)
            },
            matches: found.matches,
            is_current: current.as_deref() == Some(path),
        });
    };

    if let Some(current) = current.as_deref().filter(|_| !cancel.is_cancelled()) {
        let live = overlay.as_mut().and_then(|overlay| {
            overlay(&[current.to_path_buf()])
                .into_iter()
                .next()
                .flatten()
        });
        if let Some(text) = live.or_else(|| read_text(current)) {
            add(&mut result, current, scan(&pattern, &text));
        }
    }
    // The first update precedes even enumerating the project.
    progress(&result);
    if root.as_os_str().is_empty() {
        return Ok(result);
    }
    let paths = project_files(&root, Some(cancel));
    let needle = fold(query);
    // One round trip for every path: the provider only looks open buffers up, and a single
    // snapshot keeps the scan consistent (and fast while the main thread repaints).
    let live = overlay
        .as_mut()
        .map(|overlay| overlay(&paths))
        .unwrap_or_default();
    if cancel.is_cancelled() {
        return Ok(result);
    }
    // Every file can be found by its name, a picture as well.
    let named = |path: &&PathBuf| {
        let name = path.file_name().map(|name| name.to_string_lossy());
        name.is_some_and(|name| fold(&name).contains(&needle))
    };
    result.file_names = paths.iter().filter(named).cloned().collect();

    let look = |pattern: &Regex, index: usize| {
        let path = &paths[index];
        // Eligibility comes from the disk, as for the quick listing of text files.
        match read_file(path) {
            Contents::Text(_) if current.as_deref() == Some(path) => Found::default(),
            Contents::Text(disk) => {
                let live = live.get(index).and_then(|text| text.as_deref());
                scan(pattern, live.unwrap_or(&disk))
            }
            Contents::TooLarge => Found {
                too_large: true,
                ..Found::default()
            },
            Contents::Other => Found::default(),
        }
    };
    let next = AtomicUsize::new(0);
    let enough = AtomicBool::new(false);
    let (sender, receiver) = mpsc::channel();
    std::thread::scope(|scope| {
        for _ in 0..readers().min(paths.len()) {
            // A shared pattern would make the threads wait for each other.
            let (sender, pattern) = (sender.clone(), pattern.clone());
            let (next, enough, look, count) = (&next, &enough, &look, paths.len());
            scope.spawn(move || loop {
                let index = next.fetch_add(1, Ordering::Relaxed);
                if index >= count || enough.load(Ordering::Relaxed) || cancel.is_cancelled() {
                    break;
                }
                if sender.send((index, look(&pattern, index))).is_err() {
                    break;
                }
            });
        }
        drop(sender);
        // They come in any order, and go into the results in that of the list.
        let mut waiting = BTreeMap::new();
        let mut index = 0;
        for (at, found) in receiver {
            waiting.insert(at, found);
            while let Some(found) = waiting.remove(&index) {
                if cancel.is_cancelled() {
                    return;
                }
                add(&mut result, &paths[index], found);
                progress(&result);
                index += 1;
                if result.truncated && result.total_matches >= max_total {
                    enough.store(true, Ordering::Relaxed);
                    return;
                }
            }
        }
    });
    Ok(result)
}

/// Blocking search with an optional per-path live-text provider (any thread).
pub fn search(
    root: &Path,
    query: &str,
    options: &SearchOptions,
    provider: Option<TextProvider<'_>>,
    cancel: Option<&CancelToken>,
) -> Result<SearchResults, SearchError> {
    let mut chunked = |paths: &[PathBuf]| -> Vec<Option<String>> {
        paths
            .iter()
            .map(|path| provider.and_then(|provider| provider(path)))
            .collect()
    };
    let overlay: Option<Overlay<'_>> = provider.map(|_| &mut chunked as Overlay<'_>);
    let none = CancelToken::new();
    search_stream(
        root,
        query,
        options,
        overlay,
        cancel.unwrap_or(&none),
        &mut |_| {},
    )
}
