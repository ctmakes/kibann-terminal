//! What the user agreed may run: the commands of a workspace file that
//! isn't theirs, and the permissions of a part they added. Kept in
//! `trusted.json` as what was agreed to, not as a hash of the file, so an
//! edit that leaves the commands alone (a comment, a tab title) doesn't ask
//! again and the file says what it allows.

use std::collections::BTreeMap;
use std::io;
use std::path::Path;

use crate::screens::Permissions;
use proto::layout::{Run, Workspace, WorkspaceTree};
use serde::{Deserialize, Serialize};

/// One pane's command, as agreed to: where, and what.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Agreed {
    cwd: String,
    run: Run,
}

#[derive(Default, Serialize, Deserialize)]
struct Trusted {
    /// A workspace file's path to the commands the user agreed it may run.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    files: BTreeMap<String, Vec<Agreed>>,
    /// A part's folder to the permissions the user allowed it.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    parts: BTreeMap<String, Permissions>,
}

/// What a workspace runs, pane by pane, in order (panes that only open a
/// shell left out).
pub(crate) fn runs(t: &Workspace) -> Vec<Agreed> {
    t.tabs
        .iter()
        .flat_map(|tab| tab.tree.leaves())
        .filter_map(|leaf| match leaf {
            WorkspaceTree::Leaf {
                cwd,
                run: Some(run),
            } if !matches!(run, Run::Type { commands, .. } if commands.is_empty()) => {
                Some(Agreed {
                    cwd: cwd.clone(),
                    run: run.clone(),
                })
            }
            _ => None,
        })
        .collect()
}

/// A file is known by its real path.
fn key(path: &Path) -> String {
    path.canonicalize()
        .unwrap_or_else(|_| path.to_path_buf())
        .to_string_lossy()
        .into_owned()
}

/// What's kept in `store`; nothing when it's missing or unreadable.
fn load(store: &Path) -> Trusted {
    std::fs::read_to_string(store)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn update(store: &Path, change: impl FnOnce(&mut Trusted)) -> io::Result<()> {
    let mut t = load(store);
    change(&mut t);
    sys::fs::write_whole(
        store,
        &serde_json::to_string_pretty(&t).map_err(io::Error::other)?,
    )
}

/// Whether the user agreed that the file at `path` may run exactly `t`'s
/// commands.
pub(crate) fn file_agreed(store: &Path, path: &Path, t: &Workspace) -> bool {
    load(store).files.get(&key(path)) == Some(&runs(t))
}

/// Remember that the file at `path` may run `t`'s commands.
pub(crate) fn agree_file(store: &Path, path: &Path, t: &Workspace) -> io::Result<()> {
    let runs = runs(t);
    update(store, |s| {
        s.files.insert(key(path), runs);
    })
}

/// Whether the user allowed the part in `dir` exactly `p`.
pub(crate) fn part_agreed(store: &Path, dir: &Path, p: &Permissions) -> bool {
    load(store).parts.get(&key(dir)) == Some(p)
}

/// Remember that the part in `dir` may do `p`.
pub(crate) fn agree_part(store: &Path, dir: &Path, p: &Permissions) -> io::Result<()> {
    update(store, |s| {
        s.parts.insert(key(dir), p.clone());
    })
}
