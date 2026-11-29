//! Workspaces: opening a workspace file's tabs, and the layout kept on disk
//! to open again.

use std::collections::HashSet;
use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use proto::layout::{PaneId, Run, TabId, Workspace, WorkspaceTree};
use proto::wire::{ErrorCode, Reply};

use super::panes::{DEFAULT_SIZE, type_when_ready};
use super::{Daemon, err};
use crate::installed;

impl Daemon {
    /// Open a workspace file's tabs after the others: every pane started,
    /// then the tabs added in one go (one redraw, nothing half built). A
    /// pane that can't start is left out. Returns the shown tab and pane.
    pub(super) fn open_workspace(
        &self,
        workspace: Workspace,
    ) -> Result<(Option<PaneId>, Option<TabId>), Reply> {
        if workspace.tabs.is_empty() {
            return Err(err(ErrorCode::Invalid, "the layout has no tabs"));
        }
        // Which programs are installed, for commands with alternatives (or
        // a note for when none is): asked once, before anything starts.
        let mut names = Vec::new();
        for t in &workspace.tabs {
            for leaf in t.tree.leaves() {
                if let WorkspaceTree::Leaf {
                    run: Some(Run::Type { commands, missing }),
                    ..
                } = leaf
                    && (commands.len() > 1 || missing.is_some())
                {
                    names.extend(commands.iter().filter_map(|c| installed::program_of(c)));
                }
            }
        }
        let have = installed::check(&names);

        let mut failed = Vec::new();
        // What to do in each pane once it's up: a command to type, a note.
        let mut todo: Vec<(PaneId, Option<String>, Option<String>)> = Vec::new();
        let mut start = |cwd: &str, run: &Option<Run>| -> PaneId {
            let dir = Some(PathBuf::from(cwd)).filter(|d| d.is_dir());
            let (argv, typed, note) = match run {
                None => (None, None, None),
                Some(Run::Exec { argv }) => (Some(argv.clone()), None, None),
                Some(Run::Type { commands, missing }) => {
                    let (typed, note) = to_type(commands, missing.as_deref(), &have);
                    (None, typed, note)
                }
            };
            match self.spawn(DEFAULT_SIZE, dir, argv) {
                Ok(id) => {
                    if typed.is_some() || note.is_some() {
                        todo.push((id, typed, note));
                    }
                    id
                }
                Err(e) => {
                    eprintln!("kibannd: opening a layout's pane: {e}");
                    let id = PaneId::MAX - failed.len() as PaneId;
                    failed.push(id);
                    id
                }
            }
        };
        fn build(
            t: &WorkspaceTree,
            start: &mut dyn FnMut(&str, &Option<Run>) -> PaneId,
        ) -> proto::layout::Tree {
            match t {
                WorkspaceTree::Leaf { cwd, run } => proto::layout::Tree::leaf(start(cwd, run)),
                WorkspaceTree::Split { dir, ratio, a, b } => proto::layout::Tree::Split {
                    dir: *dir,
                    ratio: ratio.clamp(0.05, 0.95),
                    a: Box::new(build(a, start)),
                    b: Box::new(build(b, start)),
                },
            }
        }
        let trees: Vec<_> = workspace
            .tabs
            .iter()
            .map(|t| build(&t.tree, &mut start))
            .collect();
        let placed: Vec<PaneId> = trees.iter().flat_map(|t| t.panes()).collect();
        let mut st = self.lock();
        for (i, (tree, t)) in trees.into_iter().zip(&workspace.tabs).enumerate() {
            let order = tree.panes();
            let focused = order.get(t.focused as usize).copied().unwrap_or(order[0]);
            st.model.add_tab(
                tree,
                focused,
                t.title.clone(),
                i == workspace.active as usize,
            );
        }
        st.drop_ended(placed);
        st.broadcast(None);
        let shown = st.model.layout().active;
        let pane = shown
            .and_then(|t| st.model.layout().tab(t))
            .map(|t| t.focused);
        let sessions: Vec<_> = todo
            .into_iter()
            .filter_map(|(id, typed, note)| {
                st.sessions
                    .get(&id)
                    .map(|e| (e.session.clone(), typed, note))
            })
            .collect();
        drop(st);
        let opened = workspace
            .tabs
            .iter()
            .map(|t| t.tree.leaves().len())
            .sum::<usize>();
        if failed.len() == opened {
            return Err(err(
                ErrorCode::Failed,
                "none of the workspace's panes could start",
            ));
        }
        for (session, typed, note) in sessions {
            if let Some(n) = note {
                // Dim, above the prompt.
                session.show(&format!("\x1b[2mkibann: {n}\x1b[0m\r\n"));
            }
            if let Some(cmd) = typed {
                let _ = thread::Builder::new()
                    .name("layout-type".into())
                    .spawn(move || type_when_ready(&session, &cmd, true));
            }
        }
        Ok((pane, shown))
    }

    /// Keep the layout in `path` from now on, for [`Self::restore`],
    /// written once it stayed the same for `delay`
    /// ([`crate::saved::SAVE_DELAY`]).
    /// The theme saved there is used until a client sets one.
    pub fn save_layout_to(&self, path: PathBuf, delay: Duration) {
        let theme = crate::saved::load_theme(&path);
        let mut st = self.lock();
        if st.theme.is_none() {
            st.theme = theme;
        }
        st.saver = Some(crate::saved::Saver::start(path, delay));
    }

    /// With no panes open, reopen the saved layout: a fresh shell per pane
    /// in its directory (home when it's gone), the same splits, sizes and
    /// focus. Nothing when panes are open or nothing was saved.
    pub(super) fn restore(&self) -> Reply {
        let nothing = Reply::Restored { tabs: 0, panes: 0 };
        let saved = {
            let st = self.lock();
            if !st.model.layout().tabs.is_empty() {
                return nothing;
            }
            st.saver.as_ref().and_then(|s| crate::saved::load(s.path()))
        };
        let Some(saved) = saved else {
            return nothing;
        };
        let tabs = saved.workspace.tabs.len() as u32;
        if self.open_workspace(saved.workspace).is_err() {
            return nothing;
        }
        let st = self.lock();
        let panes = st
            .model
            .layout()
            .tabs
            .iter()
            .map(|t| t.tree.panes().len() as u32)
            .sum();
        Reply::Restored { tabs, panes }
    }
}

/// What a pane that types one of `commands` ([`Run::Type`]) gets: the
/// command to type (the first whose program is in `have`, or the only one
/// when there's no `missing`), else a note on what isn't installed.
fn to_type(
    commands: &[String],
    missing: Option<&str>,
    have: &HashSet<String>,
) -> (Option<String>, Option<String>) {
    if commands.len() == 1 && missing.is_none() {
        return (Some(commands[0].clone()), None);
    }
    let pick = commands
        .iter()
        .find(|c| installed::program_of(c).is_some_and(|p| have.contains(p)));
    let note = match (pick, missing) {
        (Some(_), _) => None,
        (None, m) if commands.is_empty() => m.map(str::to_owned),
        (None, m) => {
            let names: Vec<&str> = commands
                .iter()
                .filter_map(|c| installed::program_of(c))
                .collect();
            let what = if names.len() == 1 {
                format!("{} isn't installed", names[0])
            } else {
                format!("none of {} is installed", names.join(", "))
            };
            Some(match m {
                Some(m) => format!("{what}: {m}"),
                None => what,
            })
        }
    };
    (pick.cloned(), note)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(s: &[&str]) -> Vec<String> {
        s.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn one_command_is_typed_without_asking() {
        let have = HashSet::new();
        assert_eq!(
            to_type(&strings(&["vim ."]), None, &have),
            (Some("vim .".into()), None)
        );
    }

    #[test]
    fn the_first_installed_command_is_typed() {
        let have = HashSet::from(["htop".to_string(), "top".to_string()]);
        assert_eq!(
            to_type(&strings(&["btop", "FOO=1 htop -d 5", "top"]), None, &have),
            (Some("FOO=1 htop -d 5".into()), None)
        );
        assert_eq!(
            to_type(&strings(&["htop"]), Some("brew install htop"), &have),
            (Some("htop".into()), None)
        );
    }

    #[test]
    fn with_none_installed_a_note_says_so() {
        let have = HashSet::new();
        assert_eq!(
            to_type(&strings(&["btop"]), Some("brew install btop"), &have),
            (None, Some("btop isn't installed: brew install btop".into()))
        );
        assert_eq!(
            to_type(&strings(&["btop", "htop"]), None, &have),
            (None, Some("none of btop, htop is installed".into()))
        );
        assert_eq!(
            to_type(&[], Some("nothing for this system"), &have),
            (None, Some("nothing for this system".into()))
        );
    }
}
