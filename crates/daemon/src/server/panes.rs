//! Panes coming and going: layout actions, starting a pane's shell, and a
//! pane going when it's closed or its shell ends.

use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};
use std::thread;
use std::time::{Duration, Instant};

use proto::layout::{Action, Dir, PaneId, TabId};
use proto::wire::{ErrorCode, Reply};
use proto::{InputEvent, ReadSource, Resize};
use term::{Event, Session, Spawn};

use super::{ConnId, Daemon, Entry, err, no_pane};

/// Size of a pane started with nothing to size it after. The app resizes
/// it as soon as it shows it.
pub(super) const DEFAULT_SIZE: Resize = Resize {
    cols: 80,
    rows: 24,
    cell_w: 8,
    cell_h: 16,
};

impl Daemon {
    /// Apply a layout action. Returns the pane and tab it made or acted on.
    pub(super) fn act(
        &self,
        conn: ConnId,
        action: Action,
    ) -> Result<(Option<PaneId>, Option<TabId>), Reply> {
        let no_tab = |t: TabId| err(ErrorCode::NotFound, format!("no tab t{t}"));
        match action {
            Action::NewTab {
                near,
                cwd,
                argv,
                focus,
            } => {
                let size = near
                    .and_then(|p| self.lock().sessions.get(&p).map(|e| e.size))
                    .unwrap_or(DEFAULT_SIZE);
                let cwd = cwd
                    .map(PathBuf::from)
                    .or_else(|| self.session(near?)?.cwd());
                let pane = self.spawn(size, cwd, argv).map_err(spawn_error)?;
                let mut st = self.lock();
                let tab = st.model.new_tab(pane, focus);
                st.drop_ended([pane]);
                st.broadcast(None);
                Ok((Some(pane), Some(tab)))
            }
            Action::Split {
                pane: target,
                dir,
                cwd,
                argv,
                focus,
            } => {
                let size = {
                    let st = self.lock();
                    if st.model.layout().tab_of(target).is_none() {
                        return Err(no_pane(target));
                    }
                    st.sessions
                        .get(&target)
                        .map_or(DEFAULT_SIZE, |e| half(e.size, dir))
                };
                let cwd = cwd
                    .map(PathBuf::from)
                    .or_else(|| self.session(target)?.cwd());
                let pane = self.spawn(size, cwd, argv).map_err(spawn_error)?;
                let mut st = self.lock();
                match st.model.split(target, dir, pane, focus) {
                    Some(tab) => {
                        st.drop_ended([pane]);
                        st.broadcast(None);
                        Ok((Some(pane), Some(tab)))
                    }
                    // The target closed meanwhile.
                    None => {
                        let entry = st.sessions.remove(&pane);
                        drop(st);
                        drop(entry);
                        Err(no_pane(target))
                    }
                }
            }
            Action::Close { pane } => {
                // Only a pane in the layout: one still starting isn't there
                // yet.
                let placed = self.lock().model.layout().tab_of(pane).is_some();
                if !placed || !self.remove_pane(pane, None) {
                    return Err(no_pane(pane));
                }
                Ok((Some(pane), None))
            }
            // Focus changes the app makes itself aren't echoed back to it:
            // a late echo could undo a newer click.
            Action::Focus { pane } => {
                let mut st = self.lock();
                if !st.model.focus(pane) {
                    return Err(no_pane(pane));
                }
                st.broadcast(Some(conn));
                let tab = st.model.layout().active;
                Ok((Some(pane), tab))
            }
            Action::Activate { tab } => {
                let mut st = self.lock();
                if !st.model.activate(tab) {
                    return Err(no_tab(tab));
                }
                st.broadcast(Some(conn));
                Ok((None, Some(tab)))
            }
            Action::SetRatio { tab, path, ratio } => {
                let mut st = self.lock();
                if !st.model.set_ratio(tab, &path, ratio) {
                    return Err(err(ErrorCode::NotFound, "no such split"));
                }
                st.broadcast(None);
                Ok((None, Some(tab)))
            }
            Action::Equalize { tab } => {
                let mut st = self.lock();
                if !st.model.equalize(tab) {
                    return Err(no_tab(tab));
                }
                st.broadcast(None);
                Ok((None, Some(tab)))
            }
            Action::OpenWorkspace { workspace } => self.open_workspace(workspace),
            Action::Zoom { tab, pane } => {
                let mut st = self.lock();
                if !st.model.zoom(tab, pane) {
                    return Err(err(ErrorCode::NotFound, "no such tab or pane"));
                }
                st.broadcast(None);
                Ok((pane, Some(tab)))
            }
        }
    }

    /// Start a shell for a new pane (not yet in the layout).
    pub(super) fn spawn(
        &self,
        size: Resize,
        cwd: Option<PathBuf>,
        argv: Option<Vec<String>>,
    ) -> io::Result<PaneId> {
        let (id, env) = {
            let mut st = self.lock();
            st.next_session += 1;
            (st.next_session, st.env.clone())
        };
        let mut argv = argv.or(env.command);
        // `kibann` is this daemon's own, wherever the asker runs.
        if let (Some(first), Some(bin)) = (argv.as_mut().and_then(|a| a.first_mut()), &env.bin)
            && first == "kibann"
        {
            *first = bin.to_string_lossy().into_owned();
        }
        let mut vars = vec![("KIBANN_PANE".to_owned(), format!("p{id}"))];
        if let Some(s) = &env.socket {
            vars.push(("KIBANN_SOCKET".into(), s.to_string_lossy().into_owned()));
        }
        if let Some(b) = &env.bin {
            vars.push(("KIBANN_BIN".into(), b.to_string_lossy().into_owned()));
        }
        if let Some(dir) = &env.path_dir {
            let mut path = std::ffi::OsString::from(dir);
            if let Some(old) = std::env::var_os("PATH") {
                path.push(if cfg!(windows) { ";" } else { ":" });
                path.push(old);
            }
            vars.push(("PATH".into(), path.to_string_lossy().into_owned()));
        }
        let session = Session::spawn(
            Spawn {
                argv,
                cwd,
                env: vars,
            },
            size,
        )?;
        let session = Arc::new(session);
        let exited = Arc::new(AtomicBool::new(false));
        let mut st = self.lock();
        // Under the lock, so a theme set meanwhile isn't missed.
        if let Some(t) = &st.theme {
            session.set_theme(t.clone());
        }
        st.sessions.insert(
            id,
            Entry {
                session: session.clone(),
                exited: exited.clone(),
                size,
            },
        );
        // Only now: a program that ends at once must find its session to
        // take with it (an exit before this waits for it). Sending it is
        // a message to the session's thread, safe under the lock.
        session.on_event(events(id, exited, self.me.clone()));
        Ok(id)
    }

    /// Pane `id` goes: out of the layout, its session ended, its status
    /// and place forgotten, noted as ended with `code`. False when it was
    /// neither in the layout nor running.
    fn remove_pane(&self, id: PaneId, code: Option<u32>) -> bool {
        let ops = self.git_ops();
        let (entry, root) = {
            let mut st = self.lock();
            let placed = st.model.remove(id);
            let entry = st.sessions.remove(&id);
            if !placed && entry.is_none() {
                return false;
            }
            st.note_ended(id, code);
            st.status.remove(id);
            let root = st.forget_place(id, &self.git);
            if placed {
                st.broadcast(None);
            } else {
                st.status_changed();
            }
            (entry, root)
        };
        if let Some(root) = root {
            self.git.remove(&root);
        }
        drop(ops);
        // Dropping ends the shell and joins its thread: not under the lock.
        drop(entry);
        true
    }
}

/// Type `text` (pasted if it has several lines), then Enter if `enter`,
/// into a pane just opened once its program printed something (usually
/// the prompt; at most 3 s): typed before, it shows twice (echoed, then
/// redrawn by the prompt).
pub(super) fn type_when_ready(session: &Session, text: &str, enter: bool) {
    let deadline = Instant::now() + Duration::from_secs(3);
    while session
        .read(ReadSource::Visible, None)
        .is_none_or(|t| t.trim().is_empty())
        && Instant::now() < deadline
    {
        thread::sleep(Duration::from_millis(50));
    }
    session.input(if text.contains('\n') {
        InputEvent::Paste { data: text.into() }
    } else {
        InputEvent::Text { data: text.into() }
    });
    if enter {
        session.input(InputEvent::Text { data: "\r".into() });
    }
}

/// Where a session's events go: to the daemon, which closes the pane when
/// it exits.
fn events(
    id: PaneId,
    exited: Arc<AtomicBool>,
    daemon: Weak<Daemon>,
) -> impl FnMut(Event) + Send + 'static {
    move |event| match event {
        Event::Foreground(fg) => {
            if let Some(d) = daemon.upgrade() {
                d.foreground(id, fg);
            }
        }
        Event::Exited(code) => {
            if exited.swap(true, Ordering::SeqCst) {
                return;
            }
            // Not on this thread: closing the session joins it.
            let daemon = daemon.clone();
            let _ = thread::Builder::new()
                .name("daemon-exit".into())
                .spawn(move || {
                    if let Some(d) = daemon.upgrade() {
                        d.remove_pane(id, code);
                    }
                });
        }
    }
}

/// Half of `size` along `dir`, for a pane split from one this size.
fn half(size: Resize, dir: Dir) -> Resize {
    match dir {
        Dir::Row => Resize {
            cols: (size.cols.saturating_sub(1) / 2).max(1),
            ..size
        },
        Dir::Column => Resize {
            rows: (size.rows.saturating_sub(1) / 2).max(1),
            ..size
        },
    }
}

fn spawn_error(e: io::Error) -> Reply {
    err(ErrorCode::Failed, format!("could not start the shell: {e}"))
}
