//! What the daemon does with each message a client sends.

use std::sync::Arc;
use std::thread;

use proto::layout::{PaneId, TabId};
use proto::status::{AgentState, PaneStatus};
use proto::wire::{ClientMsg, ErrorCode, PROTOCOL_VERSION, PaneInfo, Reply, ServerMsg};
use term::Session;

use super::conn::encode;
use super::panes::type_when_ready;
use super::{ConnId, Daemon, err, no_pane};
use crate::outbox::{Outbox, Snapshot};

impl Daemon {
    /// Act on `msg` from connection `conn`. Returns the reply to a request,
    /// or `None` for a message that gets none and for the requests that
    /// reply themselves (a watch, under the lock; a diff, later).
    pub(super) fn handle(&self, conn: ConnId, out: &Arc<Outbox>, msg: ClientMsg) -> Option<Reply> {
        // Calls on one session, made outside the lock.
        let with = |id: PaneId, f: &dyn Fn(&Session)| {
            if let Some(s) = self.session(id) {
                f(&s);
            }
        };
        let reply = match msg {
            ClientMsg::Hello { .. } => Reply::Hello {
                version: PROTOCOL_VERSION,
                build: self.build.clone(),
                busy: self.busy(),
            },
            ClientMsg::Watch { req } => {
                let mut st = self.lock();
                if let Some(c) = st.conns.get_mut(&conn) {
                    c.watching = true;
                }
                let layout = st.model.layout().clone();
                // Also as the first event, so a client can take every
                // layout from one ordered stream.
                out.push_latest(
                    Snapshot::Layout,
                    encode(&ServerMsg::Layout {
                        layout: layout.clone(),
                    }),
                );
                st.status_changed();
                out.push_latest(
                    Snapshot::Status,
                    encode(&ServerMsg::Status {
                        panes: st.status.map(),
                    }),
                );
                out.push_latest(
                    Snapshot::Git,
                    encode(&ServerMsg::Git {
                        panes: st.git_map(&self.git),
                    }),
                );
                // Under the lock, so no newer layout goes out before it.
                Self::reply(out, req, Reply::Layout { layout });
                return None;
            }
            ClientMsg::GetLayout { .. } => Reply::Layout {
                layout: self.lock().model.layout().clone(),
            },
            ClientMsg::Act { action, .. } => match self.act(conn, action) {
                Ok((pane, tab)) => Reply::Acted { pane, tab },
                Err(e) => e,
            },
            ClientMsg::Panes { .. } => self.panes(),
            ClientMsg::Read {
                pane,
                source,
                lines,
                ..
            } => match self.session(pane) {
                Some(s) => match s.read(source, lines.map(|n| n as usize)) {
                    Some(text) => Reply::Text { text },
                    None => err(ErrorCode::Failed, format!("pane p{pane} is busy")),
                },
                None => no_pane(pane),
            },
            ClientMsg::Type {
                req,
                pane,
                text,
                enter,
            } => {
                let Some(s) = self.session(pane) else {
                    return Some(no_pane(pane));
                };
                // The wait would hold up the connection's keystrokes.
                let out = out.clone();
                let _ = thread::Builder::new()
                    .name("daemon-type".into())
                    .spawn(move || {
                        type_when_ready(&s, &text, enter);
                        Self::reply(&out, req, Reply::Ok);
                    });
                return None;
            }
            ClientMsg::Status { pane, mark, .. } => match self.session(pane) {
                Some(s) => Reply::Status {
                    ended: false,
                    code: None,
                    mark: mark.and_then(|m| s.mark(&m)),
                    agent: self.lock().status.get(pane),
                },
                None => match self.lock().ended.iter().rev().find(|(p, _)| *p == pane) {
                    Some(&(_, code)) => Reply::Status {
                        ended: true,
                        code,
                        mark: None,
                        agent: None,
                    },
                    None => no_pane(pane),
                },
            },
            ClientMsg::Report {
                pane,
                agent,
                state,
                seq,
                ..
            } => {
                let mut st = self.lock();
                if !st.sessions.contains_key(&pane) {
                    no_pane(pane)
                } else if state == AgentState::Done {
                    err(
                        ErrorCode::Invalid,
                        "report idle; done is worked out from it",
                    )
                } else if agent.is_empty() {
                    err(ErrorCode::Invalid, "no agent name")
                } else {
                    let seen = st.is_seen(pane);
                    if st.status.report(pane, agent, state, seq, seen) {
                        st.status_changed();
                        Reply::Ok
                    } else {
                        err(ErrorCode::Stale, "stale seq")
                    }
                }
            }
            ClientMsg::Diff { req, pane } => {
                let root = {
                    let st = self.lock();
                    if st.sessions.contains_key(&pane) {
                        Ok(st.places.get(&pane).and_then(|p| p.root.clone()))
                    } else {
                        Err(no_pane(pane))
                    }
                };
                // Git can take a while; this thread also carries the
                // connection's keystrokes.
                let out = out.clone();
                let _ = thread::Builder::new()
                    .name("daemon-diff".into())
                    .spawn(move || {
                        let reply = match root {
                            Err(e) => e,
                            Ok(None) => err(ErrorCode::NoRepo, "not in a git checkout"),
                            Ok(Some(root)) => match git::Checkout::discover(&root)
                                .ok_or_else(|| err(ErrorCode::NoRepo, "not in a git checkout"))
                                .and_then(|c| {
                                    c.diff(git::Limits::default()).map_err(|e| {
                                        err(ErrorCode::Failed, format!("git diff: {e}"))
                                    })
                                }) {
                                Ok(diff) => Reply::Diff { diff },
                                Err(e) => e,
                            },
                        };
                        Self::reply(&out, req, reply);
                    });
                return None;
            }
            ClientMsg::SetTheme { theme, .. } => {
                let mut st = self.lock();
                for e in st.sessions.values() {
                    e.session.set_theme(theme.clone());
                }
                st.theme = Some(theme);
                st.offer_save();
                Reply::Ok
            }
            ClientMsg::Release { pane, .. } => {
                let mut st = self.lock();
                if st.sessions.contains_key(&pane) {
                    let seen = st.is_seen(pane);
                    st.status.release(pane, seen);
                    st.status_changed();
                    Reply::Ok
                } else {
                    no_pane(pane)
                }
            }
            ClientMsg::Restore { .. } => self.restore(),
            ClientMsg::Looking { pane } => {
                let mut st = self.lock();
                if let Some(c) = st.conns.get_mut(&conn) {
                    c.looking = pane;
                }
                st.status_changed();
                return None;
            }
            ClientMsg::Attach { pane } => {
                with(pane, &|s| {
                    let out = out.clone();
                    s.view(conn, move |frame| {
                        out.push_frame(encode(&ServerMsg::Frame { pane, frame }));
                    });
                });
                return None;
            }
            ClientMsg::Detach { pane } => {
                with(pane, &|s| s.unview(conn));
                return None;
            }
            ClientMsg::Input { pane, event } => {
                with(pane, &|s| s.input(event.clone()));
                return None;
            }
            ClientMsg::Resize { pane, size } => {
                let s = {
                    let mut st = self.lock();
                    st.sessions.get_mut(&pane).map(|e| {
                        e.size = size;
                        e.session.clone()
                    })
                };
                if let Some(s) = s {
                    s.resize(size);
                }
                return None;
            }
            ClientMsg::Ack { pane, seq } => {
                with(pane, &|s| s.ack(conn, seq));
                return None;
            }
            ClientMsg::RequestFull { pane } => {
                with(pane, &|s| s.request_full(conn));
                return None;
            }
            ClientMsg::Shutdown => {
                self.shutdown();
                return None;
            }
        };
        Some(reply)
    }

    fn panes(&self) -> Reply {
        type Row = (
            PaneId,
            TabId,
            Option<Arc<Session>>,
            Option<PaneStatus>,
            Option<proto::git::GitInfo>,
        );
        let list: Vec<Row> = {
            let st = self.lock();
            st.model
                .layout()
                .tabs
                .iter()
                .flat_map(|t| t.tree.panes().into_iter().map(move |p| (p, t.id)))
                .map(|(p, t)| {
                    let s = st.sessions.get(&p).map(|e| e.session.clone());
                    let git = st
                        .places
                        .get(&p)
                        .and_then(|pl| pl.root.as_deref())
                        .and_then(|r| self.git.info(r));
                    (p, t, s, st.status.get(p), git)
                })
                .collect()
        };
        let panes = list
            .into_iter()
            .map(|(id, tab, s, status, git)| PaneInfo {
                git,
                id,
                tab,
                agent: status.as_ref().map(|a| a.agent.clone()),
                state: status.map(|a| a.state),
                title: s.as_ref().map(|s| s.title()).unwrap_or_default(),
                program: s.as_ref().and_then(|s| s.program()),
                shell: s.as_ref().and_then(|s| s.shell().map(str::to_owned)),
                cwd: s
                    .and_then(|s| s.cwd())
                    .map(|d| d.to_string_lossy().into_owned()),
            })
            .collect();
        Reply::Panes { panes }
    }

    /// What runs in the panes besides their shells: a program name for each
    /// pane not at its prompt.
    fn busy(&self) -> Vec<String> {
        let sessions: Vec<Arc<Session>> = {
            let st = self.lock();
            st.sessions
                .iter()
                .filter(|(id, _)| st.places.get(id).is_some_and(|p| !p.at_shell))
                .map(|(_, e)| e.session.clone())
                .collect()
        };
        sessions
            .iter()
            .map(|s| {
                s.program()
                    .and_then(|argv| argv.into_iter().next())
                    .map(|p| sys::process::program_name(&p))
                    .unwrap_or_else(|| "a program".to_owned())
            })
            .collect()
    }
}
