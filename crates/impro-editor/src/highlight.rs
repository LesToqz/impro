//! Scope-based syntax classification and cancellable background buffer colouring.
use gtk::prelude::*;
use impro_core::themes::{SyntaxColors, KINDS};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, VecDeque},
    path::Path,
    rc::Rc,
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc, OnceLock,
    },
    time::{Duration, Instant},
};
use syntect::{
    parsing::{ParseState, Scope, ScopeStack, SyntaxReference, SyntaxSet},
    util::LinesWithEndings,
};
pub const MAX_BYTES: usize = 1_500_000;
/// A line with more characters has no colours. Every coloured part of a line has a tag, and GTK lays
/// out all of these parts again whenever the line changes: with 20,000 characters each key took over
/// a second.
pub const MAX_LINE: usize = 2_000;
/// The parser reads a line with up to so many characters, for what it means for the lines after it.
const MAX_PARSED: usize = 20_000;
pub type Run = (usize, usize, &'static str);
static SYNTAXES: OnceLock<SyntaxSet> = OnceLock::new();
/// Cheap language detection: does not load the syntax set or touch the filesystem.
pub fn language_name(path: &str, first_line: &str) -> &'static str {
    let name = Path::new(path)
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase();
    let ext = name.rsplit_once('.').map(|x| x.1).unwrap_or("");
    match name.as_str() {
        "dockerfile" | "containerfile" => return "Dockerfile",
        "makefile" | "gnumakefile" => return "Makefile",
        "cmakelists.txt" => return "CMake",
        ".gitignore" | ".gitattributes" | ".dockerignore" => return "Plain Text",
        ".bashrc" | ".bash_profile" | ".bash_aliases" | ".bash_logout" | ".zshrc" | ".zprofile"
        | ".zshenv" | ".zlogin" | ".profile" | ".env" => return "Shell Script",
        _ => {}
    }
    if name.starts_with(".env.") {
        return "Shell Script";
    }
    if name.starts_with("dockerfile.") {
        return "Dockerfile";
    }
    let lang = match ext {
        "py" | "pyi" | "pyw" => "Python",
        "rs" => "Rust",
        "md" | "markdown" => "Markdown",
        "json" | "jsonc" => "JSON",
        "yaml" | "yml" => "YAML",
        "toml" => "TOML",
        "js" | "mjs" | "cjs" => "JavaScript",
        "ts" => "TypeScript",
        "tsx" => "TypeScript React",
        "jsx" => "JavaScript React",
        "html" | "htm" => "HTML",
        "xml" | "svg" => "XML",
        "css" => "CSS",
        "scss" => "SCSS",
        "sass" => "Sass",
        "sh" | "bash" | "zsh" => "Shell Script",
        "c" | "h" => "C",
        "cpp" | "cc" | "hpp" | "cxx" => "C++",
        "go" => "Go",
        "sql" => "SQL",
        "rb" => "Ruby",
        "pl" | "pm" => "Perl",
        "lua" => "Lua",
        "java" => "Java",
        "php" => "PHP",
        "ini" | "cfg" | "conf" => "INI",
        "cmake" => "CMake",
        "txt" | "log" => return "Plain Text",
        _ => "",
    };
    if !lang.is_empty() {
        return lang;
    }
    // Explicit language aliases also serve diff callers without a filename.
    let direct = match name.as_str() {
        "python" | "python3" => "Python",
        "rust" => "Rust",
        "json" => "JSON",
        "yaml" => "YAML",
        "toml" => "TOML",
        "markdown" => "Markdown",
        "javascript" => "JavaScript",
        "typescript" => "TypeScript",
        "bash" | "shell script" => "Shell Script",
        "html" => "HTML",
        "xml" => "XML",
        "css" => "CSS",
        "scss" => "SCSS",
        "sass" => "Sass",
        "go" => "Go",
        "sql" => "SQL",
        "c" => "C",
        "c++" => "C++",
        "ruby" => "Ruby",
        "perl" => "Perl",
        "lua" => "Lua",
        "ini" => "INI",
        "cmake" => "CMake",
        "typescript react" => "TypeScript React",
        "javascript react" => "JavaScript React",
        _ => "",
    };
    if !direct.is_empty() {
        return direct;
    }
    if let Some(shebang) = first_line.strip_prefix("#!") {
        let mut words = shebang.split_whitespace();
        let mut program = words.next().unwrap_or("").rsplit('/').next().unwrap_or("");
        if program == "env" {
            program = words
                .find(|w| !w.starts_with('-') && !w.contains('='))
                .unwrap_or("");
        }
        let program = program.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
        return match program {
            "python" => "Python",
            "sh" | "bash" | "zsh" | "dash" | "ash" | "ksh" => "Shell Script",
            "node" | "nodejs" | "bun" => "JavaScript",
            "deno" => "TypeScript",
            "ruby" => "Ruby",
            "perl" => "Perl",
            _ => "Plain Text",
        };
    }
    "Plain Text"
}
fn syntaxes() -> &'static SyntaxSet {
    SYNTAXES.get_or_init(|| {
        let mut builder = SyntaxSet::load_defaults_newlines().into_builder();
        for grammar in [
            include_str!("toml.sublime-syntax"),
            include_str!("docker.sublime-syntax"),
        ] {
            if let Ok(syntax) =
                syntect::parsing::SyntaxDefinition::load_from_str(grammar, true, None)
            {
                builder.add(syntax);
            }
        }
        builder.build()
    })
}
/// Pure, thread-safe classification into the 26 theme roles; offsets count characters.
/// This blocking API loads syntax data lazily. UI callers must use a worker.
pub fn tokenize(path_or_language: &str, text: &str) -> Vec<Run> {
    if text.len() > MAX_BYTES {
        return Vec::new();
    }
    let Some((language, syntax)) = resolve(path_or_language, text.lines().next().unwrap_or(""))
    else {
        return Vec::new();
    };
    let mut state = LineState::new(syntax);
    let (mut out, mut offset) = (Vec::new(), 0);
    for line in LinesWithEndings::from(text) {
        for (start, end, kind) in lex_line(language, line, &mut state) {
            push_run(&mut out, offset + start, offset + end, kind);
        }
        offset += line.chars().count();
    }
    out
}
/// Whether `line` has more than `limit` characters. Its line ending does not count.
fn longer_than(limit: usize, line: &str) -> bool {
    line.len() > limit && line.trim_end_matches(['\r', '\n']).chars().count() > limit
}

/// Parser state at the start of a line, including an open Markdown code fence.
#[derive(Clone, PartialEq)]
struct LineState {
    parser: ParseState,
    stack: ScopeStack,
    fence: Option<(ParseState, ScopeStack)>,
}
impl LineState {
    fn new(syntax: &SyntaxReference) -> Self {
        Self {
            parser: ParseState::new(syntax),
            stack: ScopeStack::new(),
            fence: None,
        }
    }
}

/// The language and syntax for a path or language name, or `None` for plain text.
fn resolve(path: &str, first_line: &str) -> Option<(&'static str, &'static SyntaxReference)> {
    let language = language_name(path, first_line);
    if language == "Plain Text" {
        return None;
    }
    let set = syntaxes();
    let syntax_name = match language {
        "Shell Script" => "Bourne Again Shell (bash)",
        "TypeScript" | "TypeScript React" | "JavaScript React" => "JavaScript",
        "INI" => "YAML",
        "SCSS" | "Sass" => "CSS",
        _ => language,
    };
    let syntax = set
        .find_syntax_by_name(syntax_name)
        .or_else(|| set.find_syntax_by_extension(Path::new(path).extension()?.to_str()?))
        .unwrap_or_else(|| set.find_syntax_plain_text());
    Some((language, syntax))
}

/// Classifies one line, given with its line ending, and advances `state` past it. Runs are
/// character offsets within the line.
fn lex_line(language: &str, line: &str, state: &mut LineState) -> Vec<Run> {
    if longer_than(MAX_PARSED, line) {
        return Vec::new();
    }
    let mut runs = parse_line(language, line, state);
    if longer_than(MAX_LINE, line) {
        runs.clear();
    }
    runs
}
fn parse_line(language: &str, line: &str, state: &mut LineState) -> Vec<Run> {
    let set = syntaxes();
    let mut out = Vec::new();
    if language == "Markdown" && line.trim_start().starts_with("```") {
        push_run(
            &mut out,
            0,
            line.trim_end_matches('\n').chars().count(),
            "string",
        );
        if state.fence.take().is_none() {
            let alias = line.trim().trim_start_matches('`').trim();
            let syntax = set
                .find_syntax_by_name(language_name(alias, ""))
                .unwrap_or_else(|| set.find_syntax_plain_text());
            state.fence = Some((ParseState::new(syntax), ScopeStack::new()));
        }
        return out;
    }
    let (parser, stack) = match state.fence.as_mut() {
        Some((parser, stack)) => (parser, stack),
        None => (&mut state.parser, &mut state.stack),
    };
    let ops = parser.parse_line(line, set).unwrap_or_default();
    let (mut byte, mut ch) = (0, 0);
    for (end, op) in ops {
        if end > byte {
            classify_span(&mut out, language, line, byte, end, ch, stack);
            ch += line[byte..end].chars().count();
        }
        let _ = stack.apply(&op);
        byte = end;
    }
    if byte < line.len() {
        classify_span(&mut out, language, line, byte, line.len(), ch, stack);
    }
    out
}

/// One coloured stretch of a line: character offsets within the line and an index into `KINDS`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct LineRun {
    start: u32,
    end: u32,
    kind: u8,
}
fn line_runs(runs: Vec<Run>) -> Vec<LineRun> {
    runs.into_iter()
        .filter_map(|(start, end, kind)| {
            Some(LineRun {
                start: start as u32,
                end: end as u32,
                kind: KINDS.iter().position(|k| *k == kind)? as u8,
            })
        })
        .collect()
}
/// The stretch outside of which the runs of two lists are the same.
fn difference(a: &[LineRun], b: &[LineRun]) -> Option<(u32, u32)> {
    let same = |pairs: &mut dyn Iterator<Item = (&LineRun, &LineRun)>| {
        pairs.take_while(|(a, b)| a == b).count()
    };
    let before = same(&mut a.iter().zip(b));
    let (a, b) = (&a[before..], &b[before..]);
    let after = same(&mut a.iter().rev().zip(b.iter().rev()));
    let different = a[..a.len() - after].iter().chain(&b[..b.len() - after]);
    different.fold(None, |stretch, run| {
        let (from, to) = stretch.unwrap_or((run.start, run.end));
        Some((from.min(run.start), to.max(run.end)))
    })
}
/// The tag kinds `runs` use, a bit per `KINDS` index.
fn kinds_of(runs: &[LineRun]) -> u32 {
    runs.iter().fold(0, |kinds, run| kinds | 1 << run.kind)
}
const ALL_KINDS: u32 = (1 << KINDS.len()) - 1;

/// Line numbers before and after `removed` lines at `first` were replaced by `inserted` lines.
#[derive(Clone, Copy, Debug)]
struct Remap {
    first: usize,
    removed: usize,
    inserted: usize,
}
impl Remap {
    /// Where the line at `line` went; a replaced line maps to the first inserted one.
    fn start(&self, line: usize) -> usize {
        if line <= self.first {
            line
        } else if line >= self.first + self.removed {
            line - self.removed + self.inserted
        } else {
            self.first
        }
    }
    /// Where an exclusive end bound went; inside the replaced lines it moves past the inserted.
    fn end(&self, line: usize) -> usize {
        if line <= self.first {
            line
        } else if line >= self.first + self.removed {
            line - self.removed + self.inserted
        } else {
            self.first + self.inserted
        }
    }
    /// Where the line at `line` went, or `None` when it was replaced.
    fn line(&self, line: usize) -> Option<usize> {
        if line < self.first {
            Some(line)
        } else if line < self.first + self.removed {
            None
        } else {
            Some(line - self.removed + self.inserted)
        }
    }
}

// ----------------------------------------------------------------------- the lexing worker

/// Lines between stored parser states. A pass that follows an edit stops at the first stored
/// state it matches beyond the edited lines: every line after it lexes as before.
const CHECKPOINT_EVERY: usize = 8;
/// The most lines and time one worker slice lexes before it reports them and reads new edits.
const SLICE_LINES: usize = 256;
const SLICE_TIME: Duration = Duration::from_millis(8);
/// Lexing time a pass spends at full speed, which covers the view and far beyond. After that it
/// rests one and a half times as long as each slice took, so relexing a whole large file (a
/// block comment opened at its top) takes about 40 % of a core instead of all of it for seconds.
const BURST_TIME: Duration = Duration::from_secs(1);

enum Job {
    Open {
        id: u64,
        language: String,
        lines: Vec<String>,
        active: bool,
        results: glib::Sender<Batch>,
    },
    /// Lines `first..first + removed` were replaced by `lines`.
    Edit {
        id: u64,
        first: usize,
        removed: usize,
        lines: Vec<String>,
    },
    /// The whole text, after the GTK side lost track of an edit.
    Reset {
        id: u64,
        lines: Vec<String>,
    },
    Language {
        id: u64,
        language: String,
    },
    Active {
        id: u64,
        active: bool,
    },
    Close {
        id: u64,
    },
}

/// Results for consecutive lines, as of the document's `revision`.
struct Batch {
    revision: u64,
    first: usize,
    runs: Vec<Vec<LineRun>>,
    /// No more results follow for `revision`.
    done: bool,
    /// The document is over the size limit: it shows no highlighting.
    skipped: bool,
}

/// Sends `job` to the one thread that lexes for every editor tab.
fn submit(job: Job) {
    static WORKER: OnceLock<mpsc::Sender<Job>> = OnceLock::new();
    let worker = WORKER.get_or_init(|| {
        let (sender, receiver) = mpsc::channel();
        std::thread::Builder::new()
            .name("impro-highlight".into())
            .spawn(move || work(&receiver))
            .expect("syntax highlighting thread");
        sender
    });
    let _ = worker.send(job);
}

fn work(jobs: &mpsc::Receiver<Job>) {
    let mut docs: HashMap<u64, Doc> = HashMap::new();
    let mut rest = None;
    loop {
        // Every waiting job first, so that a slice always lexes the latest text.
        let job = if docs.values().any(Doc::runnable) {
            match rest.take() {
                Some(rest) => match jobs.recv_timeout(rest) {
                    Ok(job) => Some(job),
                    Err(mpsc::RecvTimeoutError::Timeout) => None,
                    Err(mpsc::RecvTimeoutError::Disconnected) => return,
                },
                None => match jobs.try_recv() {
                    Ok(job) => Some(job),
                    Err(mpsc::TryRecvError::Empty) => None,
                    Err(mpsc::TryRecvError::Disconnected) => return,
                },
            }
        } else {
            match jobs.recv() {
                Ok(job) => Some(job),
                Err(_) => return,
            }
        };
        let Some(job) = job else {
            if let Some(doc) = docs.values_mut().find(|d| d.runnable()) {
                let started = Instant::now();
                let batch = doc.slice();
                doc.send(batch);
                let took = started.elapsed();
                if let Some(pass) = doc.pass.as_mut() {
                    pass.spent += took;
                    if pass.spent > BURST_TIME {
                        rest = Some(took * 3 / 2);
                    }
                }
            }
            continue;
        };
        let id = match job {
            Job::Open {
                id,
                language,
                lines,
                active,
                results,
            } => {
                let mut doc = Doc::new(&language, lines);
                doc.active = active;
                doc.results = Some(results);
                docs.insert(id, doc);
                id
            }
            Job::Edit {
                id,
                first,
                removed,
                lines,
            } => {
                if let Some(doc) = docs.get_mut(&id) {
                    doc.edit(first, removed, lines);
                }
                id
            }
            Job::Reset { id, lines } => {
                if let Some(doc) = docs.get_mut(&id) {
                    doc.reset(lines);
                }
                id
            }
            Job::Language { id, language } => {
                if let Some(doc) = docs.get_mut(&id) {
                    doc.revision += 1;
                    doc.set_language(&language);
                }
                id
            }
            Job::Active { id, active } => {
                if let Some(doc) = docs.get_mut(&id) {
                    doc.active = active;
                }
                id
            }
            Job::Close { id } => {
                docs.remove(&id);
                id
            }
        };
        if let Some(doc) = docs.get_mut(&id) {
            doc.report_idle();
        }
    }
}

/// The worker's copy of one buffer: its lines, parser states and pending work.
struct Doc {
    language: &'static str,
    syntax: Option<&'static SyntaxReference>,
    lines: Vec<String>,
    /// Parser states at the start of some lines, kept by the passes that lexed them.
    states: Vec<Option<Box<LineState>>>,
    revision: u64,
    /// The last revision reported complete.
    reported: Option<u64>,
    active: bool,
    bytes: usize,
    skipped: bool,
    dirty: Option<Dirty>,
    pass: Option<Pass>,
    results: Option<glib::Sender<Batch>>,
}
/// Lines to lex again: from `from`, and at least up to `until` (exclusive) before a stored
/// state may end the pass.
struct Dirty {
    from: usize,
    until: usize,
    resume: Option<Box<Pass>>,
}
struct Pass {
    /// The next line to lex, and the state at its start.
    line: usize,
    state: LineState,
    until: usize,
    /// Time this pass spent lexing so far.
    spent: Duration,
    /// A pass that an edit behind it interrupted. Once this pass reaches a state that one
    /// recorded, the lines up to where it stopped are lexed already, so it continues there.
    resume: Option<Box<Pass>>,
}
impl Pass {
    fn remap(&mut self, map: &Remap) {
        self.line = map.start(self.line);
        self.until = map.end(self.until);
        if let Some(resume) = &mut self.resume {
            resume.remap(map);
        }
    }
}
impl Doc {
    fn new(language: &str, lines: Vec<String>) -> Self {
        let mut doc = Self {
            language: "Plain Text",
            syntax: None,
            lines: Vec::new(),
            states: Vec::new(),
            revision: 0,
            reported: None,
            active: false,
            bytes: 0,
            skipped: false,
            dirty: None,
            pass: None,
            results: None,
        };
        doc.replace_lines(lines);
        doc.set_language(language);
        doc
    }
    fn replace_lines(&mut self, lines: Vec<String>) {
        let lines = if lines.is_empty() {
            vec![String::new()]
        } else {
            lines
        };
        self.bytes = lines.iter().map(|l| l.len() + 1).sum();
        self.states = (0..lines.len()).map(|_| None).collect();
        self.lines = lines;
    }
    fn set_language(&mut self, language: &str) {
        let first = self.lines.first().map_or("", String::as_str);
        (self.language, self.syntax) = match resolve(language, first) {
            Some((name, syntax)) => (name, Some(syntax)),
            None => ("Plain Text", None),
        };
        self.relex_all();
    }
    fn reset(&mut self, lines: Vec<String>) {
        self.revision += 1;
        self.replace_lines(lines);
        self.relex_all();
    }
    fn relex_all(&mut self) {
        self.states.iter_mut().for_each(|state| *state = None);
        self.pass = None;
        self.dirty = Some(Dirty {
            from: 0,
            until: self.lines.len(),
            resume: None,
        });
        self.skipped = self.bytes > MAX_BYTES;
    }
    fn lexable(&self) -> bool {
        self.syntax.is_some() && !self.skipped
    }
    fn busy(&self) -> bool {
        self.lexable() && (self.dirty.is_some() || self.pass.is_some())
    }
    fn runnable(&self) -> bool {
        self.active && self.busy()
    }
    fn send(&self, batch: Batch) {
        if let Some(results) = &self.results {
            let _ = results.send(batch);
        }
    }
    /// With nothing left to lex for the current revision, reports it complete once.
    fn report_idle(&mut self) {
        if self.busy() || self.reported == Some(self.revision) {
            return;
        }
        self.reported = Some(self.revision);
        self.send(Batch {
            revision: self.revision,
            first: 0,
            runs: Vec::new(),
            done: true,
            skipped: self.skipped,
        });
    }
    fn edit(&mut self, first: usize, removed: usize, lines: Vec<String>) {
        self.revision += 1;
        let first = first.min(self.lines.len());
        let removed = removed.min(self.lines.len() - first);
        let inserted = lines.len();
        for line in &self.lines[first..first + removed] {
            self.bytes -= line.len() + 1;
        }
        for line in &lines {
            self.bytes += line.len() + 1;
        }
        // The state at the start of the first edited line does not depend on the edit.
        let kept = self.states.get_mut(first).and_then(Option::take);
        self.lines.splice(first..first + removed, lines);
        self.states
            .splice(first..first + removed, (0..inserted).map(|_| None));
        if let (Some(state), true) = (kept, inserted > 0) {
            self.states[first] = Some(state);
        }
        if self.lines.is_empty() {
            self.lines.push(String::new());
            self.states.push(None);
        }
        let skipped = self.bytes > MAX_BYTES;
        if skipped != self.skipped {
            if skipped {
                self.skipped = true;
            } else {
                self.relex_all();
                return;
            }
        }
        if !self.lexable() {
            self.dirty = None;
            self.pass = None;
            return;
        }
        let map = Remap {
            first,
            removed,
            inserted,
        };
        let edited = (first, first + inserted);
        match self.pass.take() {
            // The running pass has not reached the edit: it goes on, and lexes the edited lines
            // whatever states it finds.
            Some(mut pass) if first >= pass.line => {
                pass.remap(&map);
                pass.until = pass.until.max(edited.1);
                self.pass = Some(pass);
            }
            // Behind the running pass: start again at the edit, resuming the pass once in step.
            Some(mut pass) => {
                pass.remap(&map);
                self.dirty = Some(Dirty {
                    from: edited.0,
                    until: edited.1,
                    resume: Some(Box::new(pass)),
                });
            }
            None => {
                let dirty = match self.dirty.take() {
                    Some(mut dirty) => {
                        if let Some(resume) = &mut dirty.resume {
                            resume.remap(&map);
                        }
                        Dirty {
                            from: map.start(dirty.from).min(edited.0),
                            until: map.end(dirty.until).max(edited.1),
                            resume: dirty.resume,
                        }
                    }
                    None => Dirty {
                        from: edited.0,
                        until: edited.1,
                        resume: None,
                    },
                };
                self.dirty = Some(dirty);
            }
        }
    }
    /// A pass from the stored state at or before the first dirty line.
    fn start_pass(&mut self) -> Option<Pass> {
        let Dirty {
            from,
            until,
            resume,
        } = self.dirty.take()?;
        let syntax = self.syntax?;
        let mut line = from.min(self.lines.len());
        while line > 0 && self.states.get(line).is_none_or(Option::is_none) {
            line -= 1;
        }
        let (line, state) = match self.states.get(line).and_then(|s| s.as_deref()) {
            Some(state) => (line, state.clone()),
            None => (0, LineState::new(syntax)),
        };
        Some(Pass {
            line,
            state,
            until,
            spent: Duration::ZERO,
            resume,
        })
    }
    /// Lexes up to `SLICE_LINES` consecutive lines or for `SLICE_TIME`.
    fn slice(&mut self) -> Batch {
        let mut pass = match self.pass.take() {
            Some(pass) => Some(pass),
            None => self.start_pass(),
        };
        let started = Instant::now();
        let (mut first, mut runs) = (None, Vec::new());
        let mut text = String::new();
        while let Some(current) = pass.as_mut() {
            // A resume point this pass went past is obsolete.
            while current
                .resume
                .as_ref()
                .is_some_and(|r| current.line >= r.line)
            {
                let resume = current.resume.take().expect("resume point");
                current.until = current.until.max(resume.until);
                current.resume = resume.resume;
            }
            let line = current.line;
            if line >= self.lines.len() {
                pass = None;
                break;
            }
            let converged = line >= current.until
                && self.states[line]
                    .as_deref()
                    .is_some_and(|state| *state == current.state);
            if converged {
                match current.resume.take() {
                    // In step with the interrupted pass: continue where it stopped. Its lines
                    // follow later, in a batch of their own.
                    Some(resume) => {
                        *current = *resume;
                        if first.is_some() {
                            break;
                        }
                        continue;
                    }
                    None => {
                        pass = None;
                        break;
                    }
                }
            }
            self.states[line] =
                (line % CHECKPOINT_EVERY == 0).then(|| Box::new(current.state.clone()));
            text.clear();
            text.push_str(&self.lines[line]);
            if line + 1 < self.lines.len() {
                text.push('\n');
            }
            first.get_or_insert(line);
            runs.push(line_runs(lex_line(
                self.language,
                &text,
                &mut current.state,
            )));
            current.line += 1;
            if runs.len() >= SLICE_LINES || started.elapsed() >= SLICE_TIME {
                break;
            }
        }
        self.pass = pass;
        let done = !self.busy();
        if done {
            self.reported = Some(self.revision);
        }
        Batch {
            revision: self.revision,
            first: first.unwrap_or(0),
            runs,
            done,
            skipped: self.skipped,
        }
    }
}

/// Resolve one syntect scope stack. Public for lexer compatibility diagnostics.
pub fn map_scope(scope: &str) -> Option<&'static str> {
    if scope.contains("invalid") {
        Some("error")
    } else if scope.contains("character.escape") {
        Some("escape")
    } else if scope.contains("comment.block.documentation") {
        Some("doc")
    } else if scope.contains("comment") {
        Some("comment")
    } else if scope.contains("regexp") {
        Some("regex")
    } else if scope.contains("markup.heading") {
        Some("heading")
    } else if scope.contains("markup.bold") {
        Some("strong")
    } else if scope.contains("markup.italic") {
        Some("emphasis")
    } else if scope.contains("markup.underline.link") || scope.contains("markup.link") {
        Some("link")
    } else if scope.contains("markup.raw") {
        Some("string")
    } else if scope.contains("entity.name.tag") {
        Some("tag")
    } else if scope.contains("entity.other.attribute-name") {
        Some("attribute")
    } else if scope.starts_with("string.") {
        Some("string")
    } else if scope.contains("constant.numeric") {
        Some("number")
    } else if scope.contains("constant.language") || scope.contains("constant.character.entity") {
        Some("constant")
    } else if scope.contains("meta.annotation") || scope.contains("entity.name.function.decorator")
    {
        Some("decorator")
    } else if scope.contains("meta.preprocessor") {
        Some("preproc")
    } else if scope.contains("entity.name.function") || scope.contains("support.function") {
        Some("function")
    } else if scope.contains("entity.name.type")
        || scope.contains("support.type")
        || scope.contains("support.class")
    {
        Some("class")
    } else if scope.contains("keyword.operator") {
        Some("operator")
    } else if scope.contains("keyword") || scope.contains("storage") {
        Some("keyword")
    } else if scope.contains("variable") {
        Some("variable")
    } else {
        None
    }
}
fn push_run(out: &mut Vec<Run>, start: usize, end: usize, kind: &'static str) {
    let start = out.last().map(|r| start.max(r.1)).unwrap_or(start);
    if start >= end {
        return;
    }
    if let Some(last) = out.last_mut() {
        if last.2 == kind && last.1 == start {
            last.1 = end;
            return;
        }
    }
    out.push((start, end, kind));
}
struct ScopeInfo {
    language: Option<&'static str>,
    kind: Option<&'static str>,
    all: String,
}
thread_local! {static SCOPE_CACHE:RefCell<HashMap<Vec<Scope>,Rc<ScopeInfo>>>=RefCell::new(HashMap::new());}
fn scope_info(stack: &ScopeStack) -> Rc<ScopeInfo> {
    SCOPE_CACHE.with(|cache| {
        if let Some(info) = cache.borrow().get(stack.as_slice()).cloned() {
            return info;
        }
        let mut scopes: Vec<_> = stack.as_slice().iter().map(ToString::to_string).collect();
        if let Some(last) = scopes.iter().rposition(|s| s.starts_with("source.")) {
            if last > 0 {
                scopes.drain(..last);
            }
        }
        let language = match scopes.first().map(String::as_str) {
            Some(s) if s.starts_with("source.css") => Some("CSS"),
            Some(s) if s == "source.js" || s.starts_with("source.js.") => Some("JavaScript"),
            Some(s) if s.starts_with("source.python") => Some("Python"),
            _ => None,
        };
        let kind = scopes.iter().rev().find_map(|s| map_scope(s));
        let info = Rc::new(ScopeInfo {
            language,
            kind,
            all: scopes.join(" "),
        });
        cache
            .borrow_mut()
            .insert(stack.as_slice().to_vec(), info.clone());
        info
    })
}
fn classify_span(
    out: &mut Vec<Run>,
    lang: &str,
    line: &str,
    begin: usize,
    end: usize,
    offset: usize,
    stack: &ScopeStack,
) {
    let value = &line[begin..end];
    if value.trim().is_empty() {
        return;
    }
    let info = scope_info(stack);
    let lang = info.language.unwrap_or(lang);
    let kind = info.kind;
    let all = info.all.as_str();
    let mut kind = if all.contains("comment") {
        Some("comment")
    } else {
        kind
    };
    if all.contains("meta.interpolation") {
        kind = if all.contains("punctuation.section.interpolation") {
            Some("keyword")
        } else {
            None
        };
    }
    if all.contains("string")
        && !all.contains("escape")
        && !all.contains("interpolation")
        && !all.contains("embedded")
    {
        kind = Some("string");
    }
    if all.contains("comment.block.documentation") {
        kind = if line.matches("\"\"\"").count() >= 2 || line.matches("'''").count() >= 2 {
            Some("doc")
        } else {
            Some("string")
        };
    }
    if all.contains("regexp") {
        kind = Some("regex");
    }
    if all.contains("constant.character.entity") {
        kind = Some("constant");
    }
    if all.contains("meta.preprocessor") && !all.contains("string") {
        kind = Some("preproc");
    }
    if matches!(lang, "Rust" | "Go") && all.contains("storage.type") {
        kind = Some("class");
    }
    if lang == "Shell Script" && all.contains("variable") {
        kind = Some("variable");
    }
    if lang == "TOML" && all.contains("entity.other.attribute-name") {
        kind = Some("property");
    }
    if lang == "TOML" && all.contains("punctuation.definition.string") {
        kind = Some("string");
    }
    if matches!(lang, "TypeScript" | "JavaScript") && value.starts_with('@') {
        let n = line[begin..]
            .chars()
            .take_while(|c| *c == '@' || *c == '.' || *c == '_' || c.is_alphanumeric())
            .count();
        push_run(out, offset, offset + n, "decorator");
        return;
    }
    if (lang == "HTML" || lang == "XML") && all.contains("punctuation.definition.tag") {
        kind = Some("punctuation");
    }
    if lang == "JSON" && all.contains("meta.mapping.key") {
        kind = Some("property");
    }
    if lang == "JSON" && all.contains("meta.structure.dictionary.key") {
        kind = Some("property");
    }
    if lang == "CSS" {
        if all.contains("property-name") {
            kind = Some("property");
        } else if all.contains("selector") {
            kind = Some("selector");
        } else if all.contains("property-value") && kind.is_none() {
            kind = Some("string");
        }
        if all.contains("keyword.control.at-rule") {
            kind = Some("control");
        }
    }
    if lang == "CSS" && all.contains("custom-property") {
        kind = Some("variable");
    }
    if lang == "CSS" && all.contains("keyword.other.important") {
        kind = Some("keyword");
    }
    if lang == "Markdown" {
        if all.contains("markup.heading") {
            kind = Some("heading");
        }
        if all.contains("markup.bold") {
            kind = Some("strong");
        }
        if all.contains("markup.italic") {
            kind = Some("emphasis");
        }
        if all.contains("markup.raw") {
            kind = Some("string");
        }
        if all.contains("punctuation.definition.list") {
            kind = Some("keyword");
        }
        if all.contains("meta.link.inline.description") {
            kind = Some("string");
        }
    }
    if lang == "YAML" {
        if all.contains("entity.name.tag") {
            kind = Some("property");
        } else if all.contains("string.unquoted") {
            kind = Some("string");
        }
    }
    if (lang == "CSS" && all.contains("custom-property"))
        || (lang == "CSS" && all.contains("keyword.other.important"))
        || (lang == "Shell Script" && all.contains("variable"))
        || matches!(kind, Some("number" | "constant" | "punctuation"))
        || (kind == Some("keyword") && all.contains("interpolation"))
        || (lang == "Markdown" && all.contains("punctuation.definition.list"))
    {
        push_run(
            out,
            offset,
            offset + value.chars().count(),
            kind.unwrap_or("keyword"),
        );
        return;
    }
    if matches!(
        kind,
        Some(
            "string"
                | "comment"
                | "doc"
                | "regex"
                | "heading"
                | "strong"
                | "emphasis"
                | "link"
                | "escape"
                | "property"
                | "tag"
                | "attribute"
                | "selector"
                | "preproc"
                | "decorator"
        )
    ) {
        push_run(
            out,
            offset,
            offset + value.chars().count(),
            kind.unwrap_or("string"),
        );
        return;
    }
    if lang == "Markdown" && kind.is_none() {
        // Prose is plain text: the word heuristics below are for code.
        return;
    }
    if lang == "Rust" && all.contains("support.macro") && value.ends_with('!') {
        // Pygments lexes `name!` as one function token.
        push_run(out, offset, offset + value.chars().count(), "function");
        return;
    }
    let chars: Vec<_> = value.char_indices().collect();
    let mut i = 0;
    while i < chars.len() {
        let (b, c) = chars[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        let start = i;
        if c.is_alphanumeric() || c == '_' || c == '$' {
            i += 1;
            while i < chars.len() && (chars[i].1.is_alphanumeric() || chars[i].1 == '_') {
                i += 1;
            }
            let word_end = if i < chars.len() {
                chars[i].0
            } else {
                value.len()
            };
            let word = &value[b..word_end];
            let after = &line[begin + word_end..];
            let before = line[..begin + b].trim_end();
            let previous = before
                .rsplit(|c: char| !c.is_alphanumeric() && c != '_')
                .next()
                .unwrap_or("");
            let k = if lang == "Shell Script"
                && matches!(word, "echo" | "cd" | "export" | "printf" | "read")
            {
                "builtin"
            } else if previous == "fn" || previous == "def" || previous == "func" {
                "function"
            } else if matches!(lang, "Rust" | "Go")
                && matches!(
                    word,
                    "let"
                        | "mut"
                        | "type"
                        | "func"
                        | "struct"
                        | "enum"
                        | "fn"
                        | "trait"
                        | "impl"
                        | "const"
                        | "static"
                )
            {
                "keyword"
            } else if kind == Some("class")
                && !matches!(
                    word,
                    "type" | "func" | "struct" | "enum" | "fn" | "trait" | "impl"
                )
            {
                "class"
            } else if c.is_ascii_digit() {
                "number"
            } else if matches!(
                word,
                "true"
                    | "false"
                    | "True"
                    | "False"
                    | "None"
                    | "null"
                    | "nil"
                    | "NULL"
                    | "undefined"
                    | "Ellipsis"
                    | "NotImplemented"
            ) {
                "constant"
            } else if matches!(
                word,
                "if" | "elif"
                    | "else"
                    | "elseif"
                    | "for"
                    | "foreach"
                    | "while"
                    | "do"
                    | "return"
                    | "try"
                    | "except"
                    | "catch"
                    | "finally"
                    | "throw"
                    | "raise"
                    | "yield"
                    | "await"
                    | "break"
                    | "continue"
                    | "pass"
                    | "switch"
                    | "case"
                    | "default"
                    | "goto"
                    | "with"
                    | "assert"
                    | "import"
                    | "from"
                    | "export"
                    | "as"
                    | "match"
                    | "when"
                    | "then"
                    | "fi"
                    | "done"
                    | "esac"
                    | "until"
                    | "unless"
                    | "rescue"
                    | "ensure"
                    | "defer"
                    | "loop"
                    | "select"
                    | "of"
                    | "end"
                    | "begin"
                    | "endif"
                    | "package"
            ) && !matches!(lang, "SQL" | "Dockerfile" | "Makefile" | "INI")
            {
                "control"
            } else if matches!(
                word,
                "class"
                    | "def"
                    | "fn"
                    | "func"
                    | "function"
                    | "struct"
                    | "enum"
                    | "trait"
                    | "impl"
                    | "interface"
                    | "extends"
                    | "new"
                    | "implements"
                    | "type"
                    | "let"
                    | "pub"
                    | "static"
                    | "const"
                    | "var"
                    | "mut"
                    | "use"
                    | "mod"
                    | "in"
                    | "and"
                    | "or"
                    | "not"
                    | "is"
                    | "async"
                    | "lambda"
                    | "del"
                    | "global"
                    | "nonlocal"
                    | "package"
            ) || matches!(kind, Some("keyword" | "operator"))
            {
                "keyword"
            } else if matches!(
                previous,
                "class"
                    | "extends"
                    | "new"
                    | "implements"
                    | "struct"
                    | "enum"
                    | "interface"
                    | "trait"
                    | "impl"
                    | "instanceof"
                    | "union"
                    | "namespace"
                    | "type"
            ) {
                "class"
            } else if after.starts_with('(')
                || after.starts_with("!(")
                || matches!(kind, Some("function"))
            {
                if lang == "Python"
                    && matches!(
                        word,
                        "print"
                            | "len"
                            | "range"
                            | "enumerate"
                            | "zip"
                            | "open"
                            | "sum"
                            | "min"
                            | "max"
                            | "isinstance"
                    )
                {
                    "builtin"
                } else {
                    "function"
                }
            } else if matches!(kind, Some("class"))
                || matches!(
                    word,
                    "int"
                        | "str"
                        | "float"
                        | "bool"
                        | "bytes"
                        | "bytearray"
                        | "list"
                        | "dict"
                        | "set"
                        | "tuple"
                        | "object"
                        | "type"
                        | "complex"
                        | "memoryview"
                        | "slice"
                        | "string"
                        | "number"
                )
                || (c.is_uppercase()
                    && word.chars().any(char::is_lowercase)
                    && !before.ends_with('.'))
            {
                "class"
            } else if matches!(lang, "JavaScript" | "TypeScript")
                && after.starts_with(':')
                && (before.ends_with('{') || before.ends_with(','))
            {
                "property"
            } else if lang == "Shell Script"
                && matches!(word, "echo" | "cd" | "export" | "printf" | "read")
            {
                "builtin"
            } else {
                kind.unwrap_or("variable")
            };
            push_run(out, offset + start, offset + i, k);
        } else {
            i += 1;
            let k = if matches!(
                c,
                '=' | '+' | '-' | '*' | '/' | '%' | '<' | '>' | '!' | '&' | '|' | '~' | '^'
            ) {
                Some("operator")
            } else if lang == "HTML" || lang == "XML" {
                Some("punctuation")
            } else {
                None
            };
            if let Some(k) = k {
                push_run(out, offset + start, offset + i, k);
            }
        }
    }
}

// ------------------------------------------------------------------------- the GTK side

/// Time one tag-application slice may take, and the pause between slices that only reach
/// lines out of view: tagging the rest of a large file in the background then takes a fraction
/// of a core, while visible lines are always tagged first.
const APPLY_BUDGET: Duration = Duration::from_millis(3);
const BACKGROUND_GAP: Duration = Duration::from_millis(8);
/// Lines above and below the view that are tagged together with the visible ones.
const VISIBLE_MARGIN: usize = 20;

/// What the GTK side knows about one buffer line.
#[derive(Clone)]
struct Slot {
    /// The latest lexing result for the line's current text.
    runs: Option<Rc<[LineRun]>>,
    /// The runs whose tags the line carries, when known exactly.
    applied: Option<Rc<[LineRun]>>,
    /// The tag kinds the line may carry, a bit per `KINDS` index.
    kinds: u32,
    /// `runs` are not applied yet.
    queued: bool,
}
/// An edit the worker may not have seen yet, to map older results to current lines.
struct Delta {
    revision: u64,
    map: Remap,
}

/// Colours a text buffer from a lexing thread. Edits reach the thread as replaced lines, so
/// nothing copies the buffer; after an edit only lines whose parser state changed are lexed
/// again, and tags change only on lines whose runs changed, visible lines first.
#[derive(Clone)]
pub struct Highlighter(Rc<Inner>);
struct Inner {
    id: u64,
    buffer: glib::WeakRef<gtk::TextBuffer>,
    view: glib::WeakRef<gtk::TextView>,
    language: RefCell<String>,
    tags: Vec<gtk::TextTag>,
    lines: RefCell<Vec<Slot>>,
    queued: Cell<usize>,
    /// Where background application continues.
    cursor: Cell<usize>,
    revision: Cell<u64>,
    /// Results from before this revision predate a language change or a reset.
    epoch: Cell<u64>,
    /// The latest revision the worker finished.
    done: Cell<Option<u64>>,
    log: RefCell<VecDeque<Delta>>,
    /// Edits announced by the buffer's handlers that run before the change: first line, lines.
    edits: RefCell<Vec<(usize, usize)>>,
    handlers: RefCell<Vec<glib::SignalHandlerId>>,
    adjustment: RefCell<Option<(gtk::Adjustment, glib::SignalHandlerId)>>,
    receiver: RefCell<Option<glib::SourceId>>,
    /// The scheduled application slice, and whether it runs at once.
    apply: RefCell<Option<(glib::SourceId, bool)>>,
    pending: Cell<bool>,
    skipped: Cell<bool>,
    destroyed: Cell<bool>,
    active: Cell<bool>,
    painted: Cell<bool>,
    max_batch: Cell<Duration>,
    empty: Rc<[LineRun]>,
}
impl Highlighter {
    pub fn new(view: &gtk::TextView, styles: &SyntaxColors, language: &str) -> Self {
        static NEXT_ID: AtomicU64 = AtomicU64::new(1);
        let buffer = view.buffer().expect("text view buffer");
        let table = buffer.tag_table().expect("buffer tag table");
        let tags = KINDS
            .iter()
            .map(|kind| {
                let name = format!("hl-{kind}");
                table.lookup(&name).unwrap_or_else(|| {
                    let tag = gtk::TextTag::new(Some(&name));
                    table.add(&tag);
                    tag
                })
            })
            .collect();
        let lines = buffer_lines(&buffer, 0, buffer.line_count().max(1) as usize);
        let empty: Rc<[LineRun]> = Rc::from(Vec::new());
        let slot = Slot {
            runs: None,
            applied: Some(empty.clone()),
            kinds: 0,
            queued: false,
        };
        #[allow(deprecated)]
        let (sender, receiver) = glib::MainContext::channel(glib::Priority::HIGH_IDLE);
        let this = Self(Rc::new(Inner {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            buffer: buffer.downgrade(),
            view: view.downgrade(),
            language: RefCell::new(language.into()),
            tags,
            lines: RefCell::new(vec![slot; lines.len()]),
            queued: Cell::new(0),
            cursor: Cell::new(0),
            revision: Cell::new(0),
            epoch: Cell::new(0),
            done: Cell::new(None),
            log: RefCell::new(VecDeque::new()),
            edits: RefCell::new(Vec::new()),
            handlers: RefCell::new(Vec::new()),
            adjustment: RefCell::new(None),
            receiver: RefCell::new(None),
            apply: RefCell::new(None),
            pending: Cell::new(false),
            skipped: Cell::new(false),
            destroyed: Cell::new(false),
            active: Cell::new(true),
            painted: Cell::new(false),
            max_batch: Cell::new(Duration::ZERO),
            empty,
        }));
        this.set_style(styles);
        submit(Job::Open {
            id: this.0.id,
            language: language.into(),
            lines,
            active: true,
            results: sender,
        });
        let weak = Rc::downgrade(&this.0);
        let source = receiver.attach(None, move |batch| match weak.upgrade() {
            Some(inner) => {
                Self(inner).receive(batch);
                glib::ControlFlow::Continue
            }
            None => glib::ControlFlow::Break,
        });
        this.0.receiver.replace(Some(source));
        this.connect_buffer(&buffer);
        let weak = Rc::downgrade(&this.0);
        view.connect_draw(move |view, _| {
            if let Some(inner) = weak.upgrade() {
                if !inner.painted.replace(true) && !inner.destroyed.get() {
                    let h = Self(inner);
                    h.track_scrolling(view);
                    h.schedule_apply(true);
                }
            }
            glib::Propagation::Proceed
        });
        this.update_pending();
        this
    }
    pub fn pending(&self) -> bool {
        self.0.pending.get()
    }
    pub fn skipped(&self) -> bool {
        self.0.skipped.get()
    }
    pub fn max_batch(&self) -> Duration {
        self.0.max_batch.get()
    }
    pub fn set_style(&self, styles: &SyntaxColors) {
        for (tag, kind) in self.0.tags.iter().zip(KINDS) {
            let style = styles.get(kind);
            let color = style.and_then(|s| gdk::RGBA::parse(&s.foreground).ok());
            tag.set_foreground_rgba(color.as_ref());
            tag.set_foreground_set(color.is_some());
            tag.set_weight(if style.is_some_and(|s| s.bold) {
                700
            } else {
                400
            });
            tag.set_weight_set(style.is_some_and(|s| s.bold));
            tag.set_style(if style.is_some_and(|s| s.italic) {
                pango::Style::Italic
            } else {
                pango::Style::Normal
            });
            tag.set_style_set(style.is_some_and(|s| s.italic));
            tag.set_underline(if style.is_some_and(|s| s.underline) {
                pango::Underline::Single
            } else {
                pango::Underline::None
            });
            tag.set_underline_set(style.is_some_and(|s| s.underline));
        }
    }
    pub fn set_language(&self, language: &str) {
        if self.0.destroyed.get() {
            return;
        }
        self.0.language.replace(language.into());
        let revision = self.0.revision.get() + 1;
        self.0.revision.set(revision);
        self.0.epoch.set(revision);
        self.0.log.borrow_mut().clear();
        for slot in self.0.lines.borrow_mut().iter_mut() {
            slot.runs = None;
            slot.queued = false;
        }
        self.0.queued.set(0);
        if language == "Plain Text" {
            self.clear_tags();
        }
        submit(Job::Language {
            id: self.0.id,
            language: language.into(),
        });
        self.update_pending();
    }
    /// An inactive highlighter (a tab in the background) neither lexes nor tags; switching back
    /// to an unchanged tab finds nothing to do.
    pub fn set_active(&self, active: bool) {
        if self.0.active.replace(active) == active || self.0.destroyed.get() {
            return;
        }
        submit(Job::Active {
            id: self.0.id,
            active,
        });
        if active {
            self.schedule_apply(true);
        } else if let Some((source, _)) = self.0.apply.take() {
            source.remove();
        }
        self.update_pending();
    }
    pub fn destroy(&self) {
        if self.0.destroyed.replace(true) {
            return;
        }
        self.0.shutdown();
        self.0.pending.set(false);
    }

    fn connect_buffer(&self, buffer: &gtk::TextBuffer) {
        let mut ids = Vec::new();
        let weak = Rc::downgrade(&self.0);
        ids.push(buffer.connect_insert_text(move |_, at, _| {
            if let Some(inner) = weak.upgrade() {
                inner.edits.borrow_mut().push((at.line() as usize, 1));
            }
        }));
        let weak = Rc::downgrade(&self.0);
        ids.push(buffer.connect_local("insert-text", true, move |values| {
            let inner = weak.upgrade()?;
            let buffer = values[0].get::<gtk::TextBuffer>().ok()?;
            let end = values[1].get::<gtk::TextIter>().ok()?;
            Self(inner).edited(&buffer, end.line() as usize);
            None
        }));
        let weak = Rc::downgrade(&self.0);
        ids.push(buffer.connect_delete_range(move |_, start, end| {
            if let Some(inner) = weak.upgrade() {
                let lines = (end.line() - start.line()).unsigned_abs() as usize + 1;
                let first = start.line().min(end.line()) as usize;
                inner.edits.borrow_mut().push((first, lines));
            }
        }));
        let weak = Rc::downgrade(&self.0);
        ids.push(buffer.connect_local("delete-range", true, move |values| {
            let inner = weak.upgrade()?;
            let buffer = values[0].get::<gtk::TextBuffer>().ok()?;
            let start = values[1].get::<gtk::TextIter>().ok()?;
            Self(inner).edited(&buffer, start.line() as usize);
            None
        }));
        self.0.handlers.replace(ids);
    }
    /// The buffer finished an insertion or deletion announced before it: its lines up to `last`
    /// replace the announced ones.
    fn edited(&self, buffer: &gtk::TextBuffer, last: usize) {
        if self.0.destroyed.get() {
            return;
        }
        let Some((first, removed)) = self.0.edits.borrow_mut().pop() else {
            return self.resync(buffer);
        };
        let lines = buffer_lines(buffer, first, last.max(first) + 1 - first);
        let inserted = lines.len();
        let revision = self.0.revision.get() + 1;
        self.0.revision.set(revision);
        {
            let mut slots = self.0.lines.borrow_mut();
            let end = (first + removed).min(slots.len());
            let start = first.min(end);
            let (mut kinds, mut queued) = (0, 0);
            for slot in &slots[start..end] {
                kinds |= slot.kinds;
                queued += usize::from(slot.queued);
            }
            self.0.queued.set(self.0.queued.get() - queued);
            // Tags move with the text, so the new lines may carry any kind the old ones had.
            let slot = Slot {
                runs: None,
                applied: (kinds == 0).then(|| self.0.empty.clone()),
                kinds,
                queued: false,
            };
            slots.splice(start..end, std::iter::repeat_n(slot, inserted));
            if slots.len() != buffer.line_count() as usize {
                drop(slots);
                return self.resync(buffer);
            }
        }
        self.0.log.borrow_mut().push_back(Delta {
            revision,
            map: Remap {
                first,
                removed,
                inserted,
            },
        });
        submit(Job::Edit {
            id: self.0.id,
            first,
            removed,
            lines,
        });
        self.update_pending();
    }
    /// Starts over from the buffer's text, after an edit that could not be followed.
    fn resync(&self, buffer: &gtk::TextBuffer) {
        self.0.edits.borrow_mut().clear();
        let lines = buffer_lines(buffer, 0, buffer.line_count().max(1) as usize);
        let revision = self.0.revision.get() + 1;
        self.0.revision.set(revision);
        self.0.epoch.set(revision);
        self.0.log.borrow_mut().clear();
        let slot = Slot {
            runs: None,
            applied: None,
            kinds: ALL_KINDS,
            queued: false,
        };
        *self.0.lines.borrow_mut() = vec![slot; lines.len()];
        self.0.queued.set(0);
        submit(Job::Reset {
            id: self.0.id,
            lines,
        });
        self.update_pending();
    }
    fn receive(&self, batch: Batch) {
        let inner = &self.0;
        if inner.destroyed.get() || batch.revision < inner.epoch.get() {
            return;
        }
        let mut log = inner.log.borrow_mut();
        while log.front().is_some_and(|d| d.revision <= batch.revision) {
            log.pop_front();
        }
        if batch.skipped {
            drop(log);
            if !inner.skipped.replace(true) {
                self.clear_tags();
            }
        } else {
            inner.skipped.set(false);
            let mut slots = inner.lines.borrow_mut();
            let mut queued = inner.queued.get();
            for (offset, runs) in batch.runs.into_iter().enumerate() {
                let line = log
                    .iter()
                    .try_fold(batch.first + offset, |line, delta| delta.map.line(line));
                let Some(slot) = line.and_then(|line| slots.get_mut(line)) else {
                    continue;
                };
                let runs: Rc<[LineRun]> = if runs.is_empty() {
                    inner.empty.clone()
                } else {
                    runs.into()
                };
                let applied = slot.applied.as_ref().is_some_and(|a| **a == *runs)
                    || (slot.kinds == 0 && runs.is_empty());
                if slot.queued == applied {
                    slot.queued = !applied;
                    if applied {
                        queued -= 1;
                    } else {
                        queued += 1;
                    }
                }
                slot.runs = Some(runs);
            }
            inner.queued.set(queued);
        }
        if batch.done && batch.revision == inner.revision.get() {
            inner.done.set(Some(batch.revision));
        }
        self.schedule_apply(true);
        self.update_pending();
    }
    /// Removes every syntax tag, for plain text and files over the size limit.
    fn clear_tags(&self) {
        if let Some(buffer) = self.0.buffer.upgrade() {
            let (start, end) = buffer.bounds();
            for tag in &self.0.tags {
                buffer.remove_tag(tag, &start, &end);
            }
        }
        for slot in self.0.lines.borrow_mut().iter_mut() {
            slot.runs = Some(self.0.empty.clone());
            slot.applied = Some(self.0.empty.clone());
            slot.kinds = 0;
            slot.queued = false;
        }
        self.0.queued.set(0);
    }
    fn update_pending(&self) {
        let inner = &self.0;
        let plain = inner.language.borrow().as_str() == "Plain Text";
        inner.pending.set(
            !inner.destroyed.get()
                && inner.active.get()
                && !plain
                && (inner.done.get() != Some(inner.revision.get()) || inner.queued.get() > 0),
        );
    }

    fn schedule_apply(&self, now: bool) {
        let inner = &self.0;
        if inner.destroyed.get()
            || !inner.active.get()
            || !inner.painted.get()
            || inner.queued.get() == 0
        {
            return;
        }
        let mut apply = inner.apply.borrow_mut();
        match &*apply {
            Some((_, true)) => return,
            Some((_, false)) if !now => return,
            _ => {}
        }
        if let Some((source, _)) = apply.take() {
            source.remove();
        }
        let weak = Rc::downgrade(&self.0);
        let run = move || {
            if let Some(inner) = weak.upgrade() {
                inner.apply.borrow_mut().take();
                Self(inner).apply_slice(now);
            }
            glib::ControlFlow::Break
        };
        // Visible lines go ahead of GTK's text validation and redraw: a large file validates
        // its layout for seconds after loading, and they should be coloured in the next frame.
        // The rest follows in slices of `APPLY_BUDGET`, `BACKGROUND_GAP` apart.
        let source = if now {
            glib::idle_add_local_full(glib::Priority::HIGH_IDLE, run)
        } else {
            glib::timeout_add_local(BACKGROUND_GAP, run)
        };
        *apply = Some((source, now));
    }
    /// Tags the visible lines that wait and, unless `visible_only`, others for the rest of
    /// `APPLY_BUDGET`.
    fn apply_slice(&self, visible_only: bool) {
        let Some(buffer) = self.0.buffer.upgrade() else {
            return;
        };
        if self.0.destroyed.get() || !self.0.active.get() {
            return;
        }
        let started = Instant::now();
        self.apply_visible(&buffer);
        while !visible_only && self.0.queued.get() > 0 && started.elapsed() < APPLY_BUDGET {
            let Some(line) = self.next_queued() else {
                break;
            };
            self.apply_line(&buffer, line);
        }
        self.0
            .max_batch
            .set(self.0.max_batch.get().max(started.elapsed()));
        if self.0.queued.get() > 0 {
            self.schedule_apply(false);
        }
        self.update_pending();
    }
    fn visible_lines(&self) -> Option<(usize, usize)> {
        let view = self.0.view.upgrade()?;
        let rect = view.visible_rect();
        if rect.height() <= 0 {
            return None;
        }
        let (top, _) = view.line_at_y(rect.y());
        let (bottom, _) = view.line_at_y(rect.y() + rect.height());
        let count = self.0.lines.borrow().len();
        Some((
            (top.line().max(0) as usize).saturating_sub(VISIBLE_MARGIN),
            (bottom.line().max(0) as usize + VISIBLE_MARGIN + 1).min(count),
        ))
    }
    fn apply_visible(&self, buffer: &gtk::TextBuffer) {
        let Some((top, bottom)) = self.visible_lines() else {
            return;
        };
        for line in top..bottom {
            if self.0.lines.borrow().get(line).is_some_and(|s| s.queued) {
                self.apply_line(buffer, line);
            }
        }
    }
    fn next_queued(&self) -> Option<usize> {
        let slots = self.0.lines.borrow();
        let from = self.0.cursor.get().min(slots.len());
        let line = (from..slots.len())
            .chain(0..from)
            .find(|&line| slots[line].queued)?;
        self.0.cursor.set(line + 1);
        Some(line)
    }
    /// The runs whose tags the text from `start` to `end` carries, of the kinds that it may carry.
    fn carried(&self, start: &gtk::TextIter, end: &gtk::TextIter, kinds: u32) -> Vec<LineRun> {
        let (first, length) = (start.offset(), (end.offset() - start.offset()) as u32);
        let mut found = Vec::new();
        for (index, tag) in self.0.tags.iter().enumerate() {
            if kinds & (1 << index) == 0 {
                continue;
            }
            let mut from = start.has_tag(tag).then_some(0);
            let mut at = *start;
            while at.forward_to_tag_toggle(Some(tag)) && at < *end {
                let here = (at.offset() - first) as u32;
                from = match from {
                    Some(start) => {
                        found.push(LineRun {
                            start,
                            end: here,
                            kind: index as u8,
                        });
                        None
                    }
                    None => Some(here),
                };
            }
            if let Some(start) = from.filter(|start| *start < length) {
                found.push(LineRun {
                    start,
                    end: length,
                    kind: index as u8,
                });
            }
        }
        found.sort_by_key(|run| run.start);
        found
    }
    /// Gives `line` the tags of its runs. After most keys it has them already, because tags move with
    /// the text: GTK lays out the line again after each change of a tag, and paints it again.
    fn apply_line(&self, buffer: &gtk::TextBuffer, line: usize) {
        let (runs, kinds) = match self.0.lines.borrow().get(line) {
            Some(Slot {
                runs: Some(runs),
                kinds,
                queued: true,
                ..
            }) => (runs.clone(), *kinds),
            _ => return,
        };
        if line >= buffer.line_count() as usize {
            return;
        }
        let start = buffer.iter_at_line(line as i32);
        let mut end = start;
        if !end.forward_line() {
            end = buffer.end_iter();
        }
        let length = (end.offset() - start.offset()) as u32;
        let wanted: Vec<LineRun> = runs
            .iter()
            .map(|run| LineRun {
                end: run.end.min(length),
                ..*run
            })
            .filter(|run| run.start < run.end)
            .collect();
        if let Some((from, to)) = difference(&self.carried(&start, &end, kinds), &wanted) {
            let at = |offset: u32| buffer.iter_at_offset(start.offset() + offset as i32);
            let (first, last) = (at(from), at(to));
            for (index, tag) in self.0.tags.iter().enumerate() {
                if kinds & (1 << index) != 0 {
                    buffer.remove_tag(tag, &first, &last);
                }
            }
            for run in wanted.iter().filter(|run| run.start < to && run.end > from) {
                let (first, last) = (at(run.start.max(from)), at(run.end.min(to)));
                buffer.apply_tag(&self.0.tags[usize::from(run.kind)], &first, &last);
            }
        }
        let mut slots = self.0.lines.borrow_mut();
        if let Some(slot) = slots.get_mut(line) {
            slot.kinds = kinds_of(&runs);
            slot.applied = Some(runs);
            if std::mem::take(&mut slot.queued) {
                self.0.queued.set(self.0.queued.get() - 1);
            }
        }
    }
    /// Tags lines scrolled into view at once, before they are drawn.
    fn track_scrolling(&self, view: &gtk::TextView) {
        let Some(adjustment) = view.vadjustment() else {
            return;
        };
        let weak = Rc::downgrade(&self.0);
        let id = adjustment.connect_value_changed(move |_| {
            let Some(inner) = weak.upgrade() else {
                return;
            };
            if inner.destroyed.get() || !inner.active.get() || inner.queued.get() == 0 {
                return;
            }
            if let Some(buffer) = inner.buffer.upgrade() {
                Self(inner).apply_visible(&buffer);
            }
        });
        self.0.adjustment.replace(Some((adjustment, id)));
    }
}
impl Inner {
    fn shutdown(&self) {
        submit(Job::Close { id: self.id });
        if let Some((source, _)) = self.apply.take() {
            source.remove();
        }
        if let Some(source) = self.receiver.take() {
            source.remove();
        }
        if let Some(buffer) = self.buffer.upgrade() {
            for id in self.handlers.take() {
                buffer.disconnect(id);
            }
        }
        if let Some((adjustment, id)) = self.adjustment.take() {
            adjustment.disconnect(id);
        }
    }
}
impl Drop for Inner {
    fn drop(&mut self) {
        if !self.destroyed.get() {
            self.shutdown();
        }
    }
}
/// The text of `count` buffer lines from `first`, without line endings.
fn buffer_lines(buffer: &gtk::TextBuffer, first: usize, count: usize) -> Vec<String> {
    let mut start = buffer.iter_at_line(first as i32);
    (0..count)
        .map(|_| {
            let mut end = start;
            if !end.ends_line() {
                end.forward_to_line_end();
            }
            let text = buffer
                .text(&start, &end, true)
                .unwrap_or_default()
                .to_string();
            start.forward_line();
            text
        })
        .collect()
}

#[cfg(test)]
mod worker_tests {
    use super::*;

    fn lines(text: &str) -> Vec<String> {
        text.split('\n').map(str::to_owned).collect()
    }
    type Results = Vec<Option<Vec<LineRun>>>;
    /// Keeps the lines of `batch` as the GTK side does.
    fn keep(batch: Batch, out: &mut Results) {
        for (offset, runs) in batch.runs.into_iter().enumerate() {
            out[batch.first + offset] = Some(runs);
        }
    }
    fn finish(doc: &mut Doc, out: &mut Results) {
        doc.active = true;
        while doc.busy() {
            keep(doc.slice(), out);
        }
    }
    fn edit(doc: &mut Doc, out: &mut Results, first: usize, removed: usize, new: &str) {
        let new = lines(new);
        out.splice(first..first + removed, vec![None; new.len()]);
        doc.edit(first, removed, new);
    }
    fn fresh(language: &str, text: &str) -> Vec<Vec<LineRun>> {
        let mut doc = Doc::new(language, lines(text));
        let mut out = vec![None; doc.lines.len()];
        finish(&mut doc, &mut out);
        out.into_iter()
            .map(|runs| runs.expect("every line lexed"))
            .collect()
    }
    fn check(doc: &Doc, out: &Results, language: &str) {
        let current: Vec<_> = out
            .iter()
            .map(|runs| runs.clone().expect("every line lexed"))
            .collect();
        assert_eq!(current, fresh(language, &doc.lines.join("\n")));
    }

    #[test]
    fn edits_relex_until_the_parser_state_converges() {
        let text = "value = compute(123, \"😀\")  # comment\n".repeat(200);
        let mut doc = Doc::new("Python", lines(&text));
        let mut out = vec![None; doc.lines.len()];
        finish(&mut doc, &mut out);
        for (first, removed, new) in [
            (0, 1, "# new\nvalue = 1"),
            (100, 1, "value = other(1)"),
            (5, 1, "\"\"\"open"),
            (5, 1, "closed = 1"),
            (50, 3, "x = 'a\nb'"),
            (150, 2, "s = \"hello\nworld\""),
        ] {
            edit(&mut doc, &mut out, first, removed, new);
            finish(&mut doc, &mut out);
            check(&doc, &out, "Python");
        }
    }
    #[test]
    fn an_edit_behind_a_running_pass_resumes_it() {
        let text = "def f(a):\n    return a + 1  # c\n".repeat(1500);
        let mut doc = Doc::new("Python", lines(&text));
        let mut out = vec![None; doc.lines.len()];
        finish(&mut doc, &mut out);
        // Open a string at the top: every line after it changes. Interrupt that pass twice.
        edit(&mut doc, &mut out, 0, 1, "\"\"\"\ndef f(a):");
        keep(doc.slice(), &mut out);
        edit(&mut doc, &mut out, 0, 1, "\"\"\" x");
        keep(doc.slice(), &mut out);
        keep(doc.slice(), &mut out);
        edit(&mut doc, &mut out, 2, 1, "    return 2");
        finish(&mut doc, &mut out);
        check(&doc, &out, "Python");
        // Close it again while the pass back is under way.
        edit(&mut doc, &mut out, 0, 1, "x = 1");
        keep(doc.slice(), &mut out);
        edit(&mut doc, &mut out, 1, 1, "def g(a):");
        finish(&mut doc, &mut out);
        check(&doc, &out, "Python");
    }
    #[test]
    fn line_results_match_whole_text_tokens() {
        let python = "value = compute(123, \"😀\")  # comment\n".repeat(20);
        let markdown = format!("# Heading\n```python\n{}\n```\nEnd\n", "x = 1\n".repeat(30));
        for (language, text) in [
            ("Python", python.as_str()),
            ("Markdown", markdown.as_str()),
            ("Rust", "fn main() {\n    let s = \"a\";\n}\n"),
        ] {
            let mut merged = Vec::new();
            let mut offset = 0;
            for (line, runs) in text.split('\n').zip(fresh(language, text)) {
                for run in runs {
                    push_run(
                        &mut merged,
                        offset + run.start as usize,
                        offset + run.end as usize,
                        KINDS[usize::from(run.kind)],
                    );
                }
                offset += line.chars().count() + 1;
            }
            assert_eq!(merged, tokenize(language, text), "{language}");
        }
    }
    #[test]
    fn the_size_limit_skips_and_resumes() {
        let mut doc = Doc::new("Python", lines("x = 1"));
        let mut out = vec![None; 1];
        finish(&mut doc, &mut out);
        doc.edit(0, 1, vec![format!("y = \"{}\"", "a".repeat(MAX_BYTES))]);
        assert!(doc.skipped && !doc.busy());
        doc.edit(0, 1, vec!["def g(): pass".into()]);
        assert!(!doc.skipped && doc.busy());
        out[0] = None;
        finish(&mut doc, &mut out);
        check(&doc, &out, "Python");
    }
    #[test]
    fn only_what_is_different_is_tagged_again() {
        let run = |start, end, kind| LineRun { start, end, kind };
        let old = [run(0, 3, 1), run(4, 9, 2), run(12, 20, 1)];
        assert_eq!(difference(&old, &old), None);
        assert_eq!(difference(&old, &[]), Some((0, 20)));
        assert_eq!(difference(&[], &old), Some((0, 20)));
        let longer = [run(0, 3, 1), run(4, 10, 2), run(12, 20, 1)];
        assert_eq!(difference(&old, &longer), Some((4, 10)));
        let one_more = [run(0, 3, 1), run(4, 9, 2), run(10, 11, 3), run(12, 20, 1)];
        assert_eq!(difference(&old, &one_more), Some((10, 11)));
        assert_eq!(difference(&one_more, &old), Some((10, 11)));
        let other_kind = [run(0, 3, 1), run(4, 9, 3), run(12, 20, 1)];
        assert_eq!(difference(&old, &other_kind), Some((4, 9)));
    }
    /// A long line has no colours, but the lines after it do. They know what it opened, unless it is
    /// extremely long.
    #[test]
    fn a_long_line_has_no_colours() {
        let long = |n: usize| format!("/* {}\nlet a = 1;\n*/ let b = 2;", "x".repeat(n - 3));
        let kinds = |text: &str| -> Vec<u32> {
            let runs = fresh("Rust", text);
            runs.iter().map(|runs| kinds_of(runs)).collect()
        };
        let comment = 1 << KINDS.iter().position(|k| *k == "comment").unwrap();
        let short = kinds(&long(MAX_LINE));
        assert_eq!(short[..2], [comment, comment]);
        assert_eq!(kinds(&long(MAX_LINE + 1)), [0, short[1], short[2]]);
        let unread = kinds(&long(MAX_PARSED + 1));
        assert_eq!(unread[0], 0);
        assert_eq!(unread[1] & comment, 0);
        for n in [MAX_LINE, MAX_LINE + 1, MAX_PARSED + 1] {
            let mut doc = Doc::new("Rust", lines(&long(n)));
            let mut out = vec![None; doc.lines.len()];
            finish(&mut doc, &mut out);
            assert!(!doc.skipped);
            check(&doc, &out, "Rust");
        }
    }
    #[test]
    fn remap_follows_replaced_lines() {
        let map = Remap {
            first: 3,
            removed: 2,
            inserted: 4,
        };
        assert_eq!(map.line(2), Some(2));
        assert_eq!(map.line(3), None);
        assert_eq!(map.line(4), None);
        assert_eq!(map.line(5), Some(7));
        assert_eq!((map.start(3), map.start(4), map.start(6)), (3, 3, 8));
        assert_eq!((map.end(3), map.end(4), map.end(5)), (3, 7, 7));
    }
}
