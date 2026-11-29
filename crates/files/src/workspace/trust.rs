//! Which workspaces may run their commands without asking.

use std::io;
use std::path::Path;

use proto::layout::{Run, Workspace, WorkspaceTree};
use serde::Serialize;

use super::*;

/// What one pane of a workspace runs, for asking before running it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Runs {
    pub cwd: String,
    pub run: String,
}

/// Every command a workspace would run, in order.
pub fn commands(t: &Workspace) -> Vec<Runs> {
    let mut out = Vec::new();
    for tab in &t.tabs {
        for leaf in tab.tree.leaves() {
            let WorkspaceTree::Leaf {
                cwd,
                run: Some(run),
            } = leaf
            else {
                continue;
            };
            let what = match run {
                Run::Type { commands, .. } if commands.is_empty() => continue,
                Run::Type { commands, .. } => commands.join("  or  "),
                Run::Exec { argv } => shell_words(argv),
            };
            out.push(Runs {
                cwd: cwd.clone(),
                run: what,
            });
        }
    }
    out
}

/// Whether opening `f` must ask first: it runs commands, and isn't the
/// user's own (built-in, in their workspaces folder, or agreed to before
/// with exactly these commands).
pub fn needs_asking(f: &Found, t: &Workspace) -> bool {
    needs_asking_in(f, t, sys::paths::trusted_file().as_deref())
}

pub(super) fn needs_asking_in(f: &Found, t: &Workspace, store: Option<&Path>) -> bool {
    if matches!(f.origin, Origin::Builtin | Origin::User) || crate::trust::runs(t).is_empty() {
        return false;
    }
    let (Some(path), Some(store)) = (&f.path, store) else {
        return true;
    };
    !crate::trust::file_agreed(store, path, t)
}

/// Remember that the file at `path` may run `t`'s commands.
pub fn trust(path: &Path, t: &Workspace) -> io::Result<()> {
    match sys::paths::trusted_file() {
        Some(store) => crate::trust::agree_file(&store, path, t),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_are_listed_for_asking() {
        let here = std::env::temp_dir().canonicalize().unwrap();
        let f = Found {
            name: "x".into(),
            origin: Origin::File,
            path: None,
            text: "[[tab]]\nsplit = \"right\"\npanes = [{ command = [\"btop\", \"top\"] }, { exec = [\"tail\", \"-f\", \"a b\"] }, {}]\n".into(),
        };
        let t = parse(&f, &here).unwrap();
        let c: Vec<String> = commands(&t).into_iter().map(|r| r.run).collect();
        assert_eq!(c, ["btop  or  top", "tail -f 'a b'"]);
        assert!(needs_asking(&f, &t));
    }
}
