//! The daemon: owns the sessions and the layout, and serves clients over
//! byte streams.
//!
//! Each connection gets a reader thread (decodes requests and acts on them)
//! and a writer thread (drains the connection's [`Outbox`]). Sessions send
//! frames from their own threads into the outbox of each connection viewing
//! them (a view per connection, paced by its own acks), so a slow client
//! never stalls a session or other clients. A session with no views builds
//! no frames; its emulator keeps up with the output.
//!
//! Every session is a pane in the layout ([`crate::layout::Model`]). Actions
//! from the app or the CLI change it, and each change goes to the
//! connections watching it. A shell that exits takes its pane with it.
//!
//! [`Outbox`]: crate::outbox::Outbox

mod conn;
mod listen;
mod panes;
mod places;
mod requests;
mod workspace;

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::Duration;

use proto::Resize;
use proto::git::PaneDir;
use proto::layout::PaneId;
use proto::wire::{ErrorCode, Reply, ServerMsg};
use term::Session;

use crate::layout::Model;
use crate::outbox::Snapshot;
use crate::status::Statuses;

pub use listen::{SocketConfig, serve_socket};

use conn::{Conn, encode};
use places::Place;

type ConnId = u64;

/// How many ended panes to remember, for `kibann pane wait --exit`.
const MAX_ENDED: usize = 256;

struct Entry {
    session: Arc<Session>,
    exited: Arc<AtomicBool>,
    /// Last size the app gave it, to size panes split from it.
    size: Resize,
}

/// What every shell is told about where it runs, so `kibann` in it can
/// find the daemon and its own pane.
#[derive(Debug, Clone, Default)]
pub struct PaneEnv {
    /// The daemon's socket (`KIBANN_SOCKET`).
    pub socket: Option<PathBuf>,
    /// The `kibann` executable (`KIBANN_BIN`).
    pub bin: Option<PathBuf>,
    /// A directory holding a `kibann` link, put first on `PATH`.
    pub path_dir: Option<PathBuf>,
    /// What runs in a pane opened with no program, instead of the login
    /// shell (`KIBANN_COMMAND`, for trying Kibann with vim, htop and the
    /// like).
    pub command: Option<Vec<String>>,
}

#[derive(Default)]
struct State {
    sessions: BTreeMap<PaneId, Entry>,
    next_session: PaneId,
    conns: HashMap<ConnId, Conn>,
    next_conn: ConnId,
    model: Model,
    /// Panes whose shell ended, with the exit code, newest last.
    ended: VecDeque<(PaneId, Option<u32>)>,
    env: PaneEnv,
    /// Agent status per pane.
    status: Statuses,
    /// Directory and checkout per pane.
    places: HashMap<PaneId, Place>,
    /// The git map watchers last got.
    git_sent: BTreeMap<PaneId, PaneDir>,
    /// The sessions' colors: the last a client set, else the saved ones;
    /// `None` until then (libghostty's defaults, the same colors as the
    /// built-in dark theme).
    theme: Option<proto::theme::Theme>,
    shutdown: bool,
    /// Keeps the layout on disk, once [`Daemon::save_layout_to`] set a file.
    saver: Option<crate::saved::Saver>,
}

impl State {
    /// Send the layout to every watcher but `skip`. Done under the lock, so
    /// changes reach each connection in order.
    fn broadcast(&mut self, skip: Option<ConnId>) {
        let msg = encode(&ServerMsg::Layout {
            layout: self.model.layout().clone(),
        });
        self.send_watchers(Snapshot::Layout, &msg, skip);
        self.status_changed();
        self.offer_save();
    }

    /// Keep the layout and each pane's directory on disk (soon). Not while
    /// ending everything on purpose: the panes closing then are to come back.
    fn offer_save(&mut self) {
        if self.shutdown || self.saver.is_none() {
            return;
        }
        let workspace = proto::layout::Workspace::of(self.model.layout(), |p| {
            Some(self.places.get(&p)?.dir.to_str()?.to_owned())
        });
        let saved = crate::saved::Saved {
            workspace,
            theme: self.theme.clone(),
        };
        if let Some(s) = &mut self.saver {
            s.offer(&saved);
        }
    }

    /// Send to every connection watching the layout but `skip`.
    fn send_watchers(&self, kind: Snapshot, msg: &[u8], skip: Option<ConnId>) {
        for (&id, c) in &self.conns {
            if c.watching && Some(id) != skip {
                c.out.push_latest(kind, msg.to_vec());
            }
        }
    }

    /// Someone is looking at `pane`, through any client.
    fn is_seen(&self, pane: PaneId) -> bool {
        self.conns.values().any(|c| c.looking == Some(pane))
    }

    /// After anything that may change agent status (or what is seen): clear
    /// done on the panes looked at, and send the map if it changed.
    fn status_changed(&mut self) {
        for p in self.conns.values().filter_map(|c| c.looking) {
            self.status.seen(p);
        }
        if let Some(panes) = self.status.changed() {
            self.send_watchers(
                Snapshot::Status,
                &encode(&ServerMsg::Status { panes }),
                None,
            );
        }
    }

    /// Of panes just placed in the layout, those with no session go again:
    /// they couldn't start, or their shell ended before they were placed
    /// (so the exit found no pane to take).
    fn drop_ended(&mut self, panes: impl IntoIterator<Item = PaneId>) {
        for p in panes {
            if !self.sessions.contains_key(&p) {
                self.model.remove(p);
            }
        }
    }

    fn note_ended(&mut self, pane: PaneId, code: Option<u32>) {
        if self.ended.len() == MAX_ENDED {
            self.ended.pop_front();
        }
        self.ended.push_back((pane, code));
    }
}

pub struct Daemon {
    state: Mutex<State>,
    build: String,
    me: Weak<Daemon>,
    /// Keeps each checkout's git info current.
    git: git::Watcher,
    /// Held while a pane's checkout changes, from before taking `state`
    /// until the watch is added or removed after releasing it: watching a
    /// big tree takes a while, and mustn't stall everyone holding `state`.
    git_ops: Mutex<()>,
}

fn err(code: ErrorCode, message: impl Into<String>) -> Reply {
    Reply::Error {
        code,
        message: message.into(),
    }
}

/// The error for a pane that isn't there.
fn no_pane(pane: PaneId) -> Reply {
    err(ErrorCode::NotFound, format!("no pane p{pane}"))
}

impl Daemon {
    /// `build` identifies this daemon's binary; see [`crate::BUILD`].
    pub fn new(build: impl Into<String>) -> Arc<Self> {
        let build = build.into();
        Arc::new_cyclic(|me: &Weak<Daemon>| {
            let weak = me.clone();
            Self {
                state: Mutex::new(State::default()),
                build,
                me: me.clone(),
                git: git::Watcher::new(move |_root, _info| {
                    if let Some(d) = weak.upgrade() {
                        let mut st = d.lock();
                        st.git_changed(&d.git);
                    }
                }),
                git_ops: Mutex::new(()),
            }
        })
    }

    /// What new shells are told about the daemon (see [`PaneEnv`]).
    pub fn set_pane_env(&self, env: PaneEnv) {
        self.lock().env = env;
    }

    /// A panic on one connection's thread mustn't lock everyone out.
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// See [`Daemon::git_ops`]; always taken before `state`.
    fn git_ops(&self) -> MutexGuard<'_, ()> {
        self.git_ops.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn session(&self, id: PaneId) -> Option<Arc<Session>> {
        self.lock().sessions.get(&id).map(|e| e.session.clone())
    }

    /// Save the layout, then end every session; [`serve_socket`] then exits.
    pub fn shutdown(&self) {
        // Outside the lock: the saver writes on its own thread.
        let saver = self.lock().saver.take();
        if let Some(s) = &saver {
            s.flush(Duration::from_secs(2));
        }
        let sessions = {
            let mut st = self.lock();
            st.shutdown = true;
            for c in st.conns.values() {
                c.out.close();
            }
            std::mem::take(&mut st.sessions)
        };
        drop(sessions);
    }

    pub fn is_shut_down(&self) -> bool {
        self.lock().shutdown
    }

    /// Git checkouts watched for panes now.
    pub fn checkouts_watched(&self) -> usize {
        self.git.watching()
    }

    /// Connections open now.
    fn clients(&self) -> usize {
        self.lock().conns.len()
    }

    /// Sessions whose program is still running.
    pub fn live_sessions(&self) -> usize {
        self.lock()
            .sessions
            .values()
            .filter(|e| !e.exited.load(Ordering::SeqCst))
            .count()
    }
}
