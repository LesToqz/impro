//! The files Git leaves out of a project: build output, caches and the like. Search in Files and the
//! Quick Switcher leave them out too. Only the rules are read; no `git` program is started.
use ignore::gitignore::{Gitignore, GitignoreBuilder};
use ignore::Match;
use std::path::Path;
use std::sync::Arc;

/// The rules that hold in one folder. Without a repository there are none.
#[derive(Clone, Default)]
pub(crate) struct Rules(Option<Arc<Level>>);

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
