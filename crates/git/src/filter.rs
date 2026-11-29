//! Which filesystem events can change what `git status` says.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::Checkout;

/// Files in a git dir whose change matters: the branch, the index, refs,
/// and the markers of an operation in progress. Not objects, logs or locks.
fn git_file_matters(rel: &Path) -> bool {
    let s = rel.to_string_lossy();
    if s.ends_with(".lock") {
        return false;
    }
    let first = rel
        .components()
        .next()
        .map(|c| c.as_os_str().to_string_lossy());
    matches!(
        first.as_deref(),
        Some(
            "HEAD"
                | "index"
                | "packed-refs"
                | "refs"
                | "MERGE_HEAD"
                | "CHERRY_PICK_HEAD"
                | "REVERT_HEAD"
                | "BISECT_LOG"
                | "rebase-merge"
                | "rebase-apply"
                | "info"
        )
    ) || (rel.components().count() == 1 && s == "config")
}

/// Decides whether a changed path matters to a checkout.
pub(crate) struct Filter {
    checkout: Checkout,
    /// What the last `git status` said is ignored, relative to the root:
    /// git's own answer, nested `.gitignore`s and global excludes included.
    /// A path never seen before counts until a run says it's ignored.
    ignored: HashSet<PathBuf>,
}

impl Filter {
    pub fn new(checkout: &Checkout) -> Filter {
        Filter {
            checkout: checkout.clone(),
            ignored: HashSet::new(),
        }
    }

    /// Learn what's ignored from a status run (`git status --ignored`).
    pub fn set_ignored(&mut self, paths: &[String]) {
        self.ignored = paths
            .iter()
            .map(|p| PathBuf::from(p.trim_end_matches('/')))
            .collect();
    }

    /// Whether a change to `path` could change the checkout's status.
    /// `None`: the path isn't this checkout's at all.
    pub fn matters(&self, path: &Path) -> Option<bool> {
        let c = &self.checkout;
        // Most specific first: a linked worktree's git dir is inside the
        // common dir, and a main worktree's git dir inside its root.
        if let Ok(rel) = path.strip_prefix(&c.git_dir) {
            return Some(git_file_matters(rel));
        }
        if let Ok(rel) = path.strip_prefix(&c.common_dir) {
            // Shared refs; another worktree's own files don't matter.
            return Some(!rel.starts_with("worktrees") && git_file_matters(rel));
        }
        let rel = path.strip_prefix(&c.root).ok()?;
        if rel.components().any(|p| p.as_os_str() == ".git") {
            // Another checkout's git dir inside ours (a submodule), or our
            // own seen through a different path.
            return Some(false);
        }
        Some(!rel.ancestors().any(|a| self.ignored.contains(a)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn checkout(linked: bool) -> Checkout {
        if linked {
            Checkout {
                root: "/w/fix".into(),
                git_dir: "/r/proj/.git/worktrees/fix".into(),
                common_dir: "/r/proj/.git".into(),
            }
        } else {
            Checkout {
                root: "/r/proj".into(),
                git_dir: "/r/proj/.git".into(),
                common_dir: "/r/proj/.git".into(),
            }
        }
    }

    #[test]
    fn git_dir_files() {
        let f = Filter::new(&checkout(false));
        let m = |p: &str| f.matters(Path::new(p));
        assert_eq!(m("/r/proj/.git/HEAD"), Some(true));
        assert_eq!(m("/r/proj/.git/index"), Some(true));
        assert_eq!(m("/r/proj/.git/refs/heads/main"), Some(true));
        assert_eq!(m("/r/proj/.git/rebase-merge/done"), Some(true));
        assert_eq!(m("/r/proj/.git/index.lock"), Some(false));
        assert_eq!(m("/r/proj/.git/objects/ab/cdef"), Some(false));
        assert_eq!(m("/r/proj/.git/logs/HEAD"), Some(false));
        assert_eq!(m("/r/proj/.git/FETCH_HEAD"), Some(false));
        assert_eq!(m("/r/proj/src/main.rs"), Some(true));
        assert_eq!(m("/r/proj/vendor/sub/.git/HEAD"), Some(false));
        assert_eq!(m("/elsewhere/x"), None);
    }

    #[test]
    fn a_linked_worktree_sees_its_own_head_and_shared_refs() {
        let f = Filter::new(&checkout(true));
        let m = |p: &str| f.matters(Path::new(p));
        assert_eq!(m("/r/proj/.git/worktrees/fix/HEAD"), Some(true));
        assert_eq!(m("/r/proj/.git/worktrees/other/HEAD"), Some(false));
        assert_eq!(m("/r/proj/.git/refs/remotes/origin/main"), Some(true));
        assert_eq!(m("/r/proj/.git/HEAD"), Some(true));
        assert_eq!(m("/w/fix/a.rs"), Some(true));
        assert_eq!(m("/r/proj/a.rs"), None);
    }

    #[test]
    fn what_git_says_is_ignored_doesnt_matter() {
        let mut f = Filter::new(&checkout(false));
        let m = |f: &Filter, p: &str| f.matters(Path::new(p));
        assert_eq!(
            m(&f, "/r/proj/target/debug/out.o"),
            Some(true),
            "not known yet"
        );
        f.set_ignored(&["target/".into(), "logs/a.log".into()]);
        assert_eq!(m(&f, "/r/proj/target"), Some(false));
        assert_eq!(m(&f, "/r/proj/target/debug/out.o"), Some(false));
        assert_eq!(m(&f, "/r/proj/logs/a.log"), Some(false));
        assert_eq!(m(&f, "/r/proj/logs/b.log"), Some(true));
        assert_eq!(m(&f, "/r/proj/targets.rs"), Some(true));
        assert_eq!(m(&f, "/r/proj"), Some(true));
    }
}
