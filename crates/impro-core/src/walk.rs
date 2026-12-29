//! Which files of a project count: Search in Files, the Quick Switcher and `[[links]]` leave out what
//! Git leaves out (build output, caches and the like) and a few well-known folders. Only the rules are
//! read; no `git` program is started.
use ignore::gitignore::{Gitignore, GitignoreBuilder};
use ignore::Match;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Directories that are never searched or listed.
pub const SKIP_DIRS: [&str; 12] = [
    ".git",
    ".hg",
    ".svn",
    "__pycache__",
    "node_modules",
    ".venv",
    "venv",
    ".mypy_cache",
    ".pytest_cache",
    ".tox",
    ".idea",
    ".ceo",
];

pub fn is_skip_dir(name: &str) -> bool {
    #[cfg(unix)]
    return SKIP_DIRS.contains(&name);
    #[cfg(windows)]
    return SKIP_DIRS.iter().any(|skip| skip.eq_ignore_ascii_case(name));
}

/// The files below `root` with one of these names, whatever their upper and lower case: the one with
/// the shortest path first. Reads the whole project: not for GTK's thread.
pub fn find_named(root: &Path, names: &[String]) -> Vec<PathBuf> {
    let names: Vec<String> = names.iter().map(|name| name.to_lowercase()).collect();
    let mut found = Vec::new();
    let mut open = vec![(root.to_path_buf(), Rules::above(root))];
    while let Some((folder, rules)) = open.pop() {
        let Ok(listing) = std::fs::read_dir(&folder) else {
            continue;
        };
        let listing: Vec<_> = listing.flatten().collect();
        let rules = rules.enter_listed(&folder, &listing);
        for entry in listing {
            let (path, name) = (entry.path(), entry.file_name());
            let name = name.to_string_lossy();
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                if !is_skip_dir(&name) && !rules.skip(&path, true) {
                    open.push((path, rules.clone()));
                }
            } else if names.contains(&name.to_lowercase()) && !rules.skip(&path, false) {
                found.push(path);
            }
        }
    }
    found.sort_by_cached_key(|path| {
        let path = path.to_string_lossy();
        (path.chars().count(), path.to_lowercase(), path.into_owned())
    });
    found
}

/// The rules that hold in one folder. Without a repository there are none.
#[derive(Clone, Default)]
pub struct Rules(Option<Arc<Level>>);

struct Level {
    patterns: Gitignore,
    /// Rules of the folders above; these decide where `patterns` say nothing.
    above: Rules,
}

impl Rules {
    /// The rules that the folders above `root` set for it.
    pub fn above(root: &Path) -> Self {
        let mut folders = Vec::new();
        for folder in root.ancestors().skip(1) {
            folders.push(folder);
            if folder.join(".git").exists() {
                return folders.iter().rev().fold(Self::default(), |rules, folder| {
                    let has = |name: &str| folder.join(name).exists();
                    rules.enter(folder, has(".git"), has(".gitignore"))
                });
            }
        }
        Self::default()
    }

    /// The rules inside `folder`, a repository of its own if it has a `.git`.
    pub fn enter(&self, folder: &Path, has_git: bool, has_gitignore: bool) -> Self {
        let mut rules = self.clone();
        if has_git {
            // From weak to strong: the person's own rules, then those of this copy.
            let mut own = GitignoreBuilder::new(folder);
            own.add(folder.join(".git").join("info").join("exclude"));
            rules = Self::default()
                .with(GitignoreBuilder::new(folder).build_global().0)
                .with(own.build().unwrap_or_else(|_| Gitignore::empty()));
        }
        if has_gitignore && rules.0.is_some() {
            // Lines that make no sense are left out, as Git does.
            rules = rules.with(Gitignore::new(folder.join(".gitignore")).0);
        }
        rules
    }

    fn with(self, patterns: Gitignore) -> Self {
        Self(Some(Arc::new(Level {
            patterns,
            above: self,
        })))
    }

    /// [`Self::enter`] for a folder whose entries are known.
    pub fn enter_listed(&self, folder: &Path, listing: &[std::fs::DirEntry]) -> Self {
        let has = |name: &str| listing.iter().any(|entry| entry.file_name() == name);
        self.enter(folder, has(".git"), has(".gitignore"))
    }

    /// Whether Git leaves out `path`, which lies directly in the folder of these rules.
    pub fn skip(&self, path: &Path, is_dir: bool) -> bool {
        let mut rules = self;
        while let Some(level) = &rules.0 {
            match level.patterns.matched(path, is_dir) {
                Match::Ignore(_) => return true,
                Match::Whitelist(_) => return false,
                Match::None => rules = &level.above,
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_found_by_name_the_nearest_first() {
        let dir = tempfile::tempdir().unwrap();
        let write = |name: &str| {
            let path = dir.path().join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, "").unwrap();
            path
        };
        let deep = write("docs/deep/plan.md");
        let near = write("docs/Plan.md");
        let note = write(".impro/Notes/plan.markdown");
        write("target/plan.md");
        write("node_modules/x/plan.md");
        write("docs/planning.md");
        write(".git/HEAD");
        std::fs::write(dir.path().join(".gitignore"), "target/\n").unwrap();
        let names = ["plan.md".to_owned(), "plan.markdown".to_owned()];
        assert_eq!(find_named(dir.path(), &names), [near, deep, note]);
        assert!(find_named(&dir.path().join("missing"), &names).is_empty());
    }
}
