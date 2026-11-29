//! Where each pane is: its directory and the git checkout that holds it,
//! kept current from what its session sees, and sent to watchers as the
//! git map.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::thread;

use proto::git::PaneDir;
use proto::layout::PaneId;
use proto::status::AgentState;
use proto::wire::ServerMsg;
use term::Foreground;

use super::conn::encode;
use super::{Daemon, State};
use crate::outbox::Snapshot;

/// Where a pane is: its directory and the checkout that holds it.
#[derive(Debug, Clone, Default)]
pub(super) struct Place {
    pub(super) dir: PathBuf,
    /// The checkout's root (watched in [`Daemon::git`] for this pane).
    pub(super) root: Option<PathBuf>,
    pub(super) at_shell: bool,
    /// [`Foreground::entered`] when last seen.
    entered: u64,
}

/// `dir` with the home directory shown as `~`.
fn shown(dir: &Path) -> String {
    if let Some(home) = sys::paths::home_dir()
        && let Ok(rest) = dir.strip_prefix(&home)
    {
        return if rest.as_os_str().is_empty() {
            "~".into()
        } else {
            format!("~{}{}", std::path::MAIN_SEPARATOR, rest.display())
        };
    }
    dir.display().to_string()
}

impl State {
    pub(super) fn git_map(&self, git: &git::Watcher) -> BTreeMap<PaneId, PaneDir> {
        self.places
            .iter()
            .map(|(&id, p)| {
                let dir = PaneDir {
                    dir: p.dir.to_string_lossy().into_owned(),
                    shown: shown(&p.dir),
                    git: p.root.as_deref().and_then(|r| git.info(r)),
                };
                (id, dir)
            })
            .collect()
    }

    /// Send the git map to watchers if it changed.
    pub(super) fn git_changed(&mut self, git: &git::Watcher) {
        let now = self.git_map(git);
        if now != self.git_sent {
            self.send_watchers(
                Snapshot::Git,
                &encode(&ServerMsg::Git { panes: now.clone() }),
                None,
            );
            self.git_sent = now;
            // A pane's directory changed.
            self.offer_save();
        }
    }

    /// The pane is gone. Returns the checkout to stop watching for it,
    /// which is for the caller to do outside the lock (see
    /// [`Daemon::git_ops`]).
    #[must_use]
    pub(super) fn forget_place(&mut self, pane: PaneId, git: &git::Watcher) -> Option<PathBuf> {
        let root = self.places.remove(&pane).and_then(|p| p.root);
        self.git_changed(git);
        root
    }
}

impl Daemon {
    /// A session saw its foreground program change (see [`Foreground`]).
    pub(super) fn foreground(&self, id: PaneId, fg: Foreground) {
        let mut st = self.lock();
        if !st.sessions.contains_key(&id) {
            return;
        }
        let agent = fg.agent;
        let seen = st.is_seen(id);
        let was_working = st
            .status
            .get(id)
            .is_some_and(|s| s.state == AgentState::Working);
        st.status.detected(id, agent, fg.at_shell, seen);
        st.status_changed();
        let finished = was_working
            && st
                .status
                .get(id)
                .is_none_or(|s| matches!(s.state, AgentState::Idle | AgentState::Done));

        // Where it is. A new directory is looked up off this (the
        // session's) thread: it runs git.
        let place = st.places.entry(id).or_default();
        // Back at the prompt, or a line entered there (a command too quick
        // to be seen running, like `git init`).
        let back_at_shell = fg.at_shell && (!place.at_shell || fg.entered != place.entered);
        place.at_shell = fg.at_shell;
        place.entered = fg.entered;
        let moved = fg.cwd.as_ref().is_some_and(|dir| *dir != place.dir);
        if let Some(dir) = fg.cwd
            && moved
        {
            place.dir = dir;
        }
        // Events can be missed; a prompt coming back or an agent finishing
        // is a good moment to look again. Look the checkout up again too:
        // `git init`, a clone into `.` or `rm -rf .git` change it without
        // a new directory.
        if (back_at_shell || finished)
            && let Some(root) = &place.root
        {
            self.git.refresh(root);
        }
        if moved || ((back_at_shell || finished) && !place.dir.as_os_str().is_empty()) {
            let dir = place.dir.clone();
            let me = self.me.clone();
            let _ = thread::Builder::new()
                .name("daemon-git-discover".into())
                .spawn(move || {
                    let checkout = git::Checkout::discover(&dir);
                    if let Some(d) = me.upgrade() {
                        d.pane_checkout(id, &dir, checkout);
                    }
                });
        }
        st.git_changed(&self.git);
    }

    /// `dir`, where pane `id` is, belongs to `checkout`.
    fn pane_checkout(&self, id: PaneId, dir: &Path, checkout: Option<git::Checkout>) {
        let _ops = self.git_ops();
        let old = {
            let mut st = self.lock();
            let Some(place) = st.places.get_mut(&id) else {
                return; // closed meanwhile
            };
            if place.dir != dir {
                return; // moved on meanwhile
            }
            let root = checkout.as_ref().map(|c| c.root.clone());
            if place.root == root {
                return;
            }
            std::mem::replace(&mut place.root, root)
        };
        if let Some(old) = old {
            self.git.remove(&old);
        }
        if let Some(c) = &checkout {
            self.git.add(c);
        }
        self.lock().git_changed(&self.git);
    }
}
