//! A client's connection: its threads, its outbox, and what it watches.

use std::io::{self, Read, Write};
use std::sync::Arc;
use std::thread;

use proto::Frame;
use proto::layout::PaneId;
use proto::wire::{ClientMsg, ErrorCode, Reply, ReqId, ServerMsg, write_msg};

use super::{ConnId, Daemon, err};
use crate::outbox::Outbox;

/// A client connected now.
pub(super) struct Conn {
    /// Its messages, for its writer thread.
    pub(super) out: Arc<Outbox>,
    /// Gets every layout change (see [`ClientMsg::Watch`]).
    pub(super) watching: bool,
    /// The pane its user is looking at (see [`ClientMsg::Looking`]).
    pub(super) looking: Option<PaneId>,
}

/// One message, framed, ready for an outbox.
pub(super) fn encode(msg: &ServerMsg) -> Vec<u8> {
    let mut buf = Vec::new();
    // Writing to a Vec only fails for a message over the size cap.
    let _ = write_msg(&mut buf, msg);
    buf
}

impl Daemon {
    /// Serve one client: requests are read from `reader`, replies and frames
    /// written to `writer`, each on its own thread. Returns at once.
    pub fn serve(
        self: &Arc<Self>,
        reader: impl Read + Send + 'static,
        writer: impl Write + Send + 'static,
    ) -> io::Result<()> {
        let out = Arc::new(Outbox::new());
        let conn = {
            let mut st = self.lock();
            st.next_conn += 1;
            let id = st.next_conn;
            st.conns.insert(
                id,
                Conn {
                    out: out.clone(),
                    watching: false,
                    looking: None,
                },
            );
            id
        };
        {
            let out = out.clone();
            let mut writer = writer;
            thread::Builder::new()
                .name("daemon-writer".into())
                .spawn(move || {
                    while let Some(bytes) = out.pop() {
                        if writer
                            .write_all(&bytes)
                            .and_then(|()| writer.flush())
                            .is_err()
                        {
                            out.close();
                            break;
                        }
                    }
                })?;
        }
        // Requests (which get a reply, and can take a while: opening a
        // workspace starts its panes) run in order on their own thread, so
        // typing, resizes and acks on the reader thread never wait on them.
        let (requests, queue) = std::sync::mpsc::channel::<ClientMsg>();
        let worker = {
            let me = self.clone();
            let out = out.clone();
            thread::Builder::new()
                .name("daemon-requests".into())
                .spawn(move || {
                    for msg in queue {
                        me.receive(conn, &out, msg);
                    }
                })?
        };
        let me = self.clone();
        let mut reader = reader;
        thread::Builder::new()
            .name("daemon-reader".into())
            .spawn(move || {
                while let Ok(Some(body)) = proto::wire::read_raw(&mut reader) {
                    match serde_json::from_slice::<ClientMsg>(&body) {
                        Ok(msg) if msg.req().is_some() => {
                            let _ = requests.send(msg);
                        }
                        Ok(msg) => me.receive(conn, &out, msg),
                        // A request this daemon doesn't know (a newer app or
                        // CLI): answer it with an error and carry on, rather
                        // than dropping the client, which takes its panes.
                        Err(e) => {
                            let req = serde_json::from_slice::<serde_json::Value>(&body)
                                .ok()
                                .and_then(|v| v.get("req")?.as_u64());
                            eprintln!("kibannd: a request it can't read: {e}");
                            if let Some(req) = req.and_then(|r| ReqId::try_from(r).ok()) {
                                Self::reply(
                                    &out,
                                    req,
                                    err(
                                        ErrorCode::Unsupported,
                                        format!(
                                        "this terminal service (build {}) can't do that; restart it to use the newer version",
                                        me.build
                                    )),
                                );
                            }
                        }
                    }
                }
                // Its requests finish first, so none acts for it after it's
                // gone.
                drop(requests);
                let _ = worker.join();
                me.disconnect(conn);
            })?;
        Ok(())
    }

    /// Act on a message from the client, and reply when it's a request
    /// [`Self::handle`] answers.
    fn receive(&self, conn: ConnId, out: &Arc<Outbox>, msg: ClientMsg) {
        let req = msg.req();
        if let Some(reply) = self.handle(conn, out, msg)
            && let Some(req) = req
        {
            Self::reply(out, req, reply);
        }
    }

    pub(super) fn reply(out: &Outbox, req: ReqId, reply: Reply) {
        out.push(encode(&ServerMsg::<Frame>::Reply { req, reply }));
    }

    /// The client went away: its sessions keep running, unattached.
    fn disconnect(&self, conn: ConnId) {
        let mut st = self.lock();
        if let Some(c) = st.conns.remove(&conn) {
            c.out.close();
        }
        st.status_changed();
        for e in st.sessions.values() {
            e.session.unview(conn);
        }
    }
}
