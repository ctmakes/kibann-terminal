//! A connection's queue of encoded messages, drained by its writer thread.
//!
//! Sessions push frames from their own threads and must never block on a
//! slow client, so frames beyond [`MAX_FRAMES`] are dropped: the client sees
//! the gap in `seq` and asks for a full frame. A snapshot (the layout,
//! agent status, git) replaces one of its kind still waiting, so a stalled
//! client holds at most one of each. Replies are always kept. Which is
//! which comes from the message itself ([`Encoded::new`]).

use std::collections::VecDeque;
use std::mem::Discriminant;
use std::sync::{Condvar, Mutex};

use proto::wire::{ServerMsg, write_msg};

/// Frames queued at most. Ack-based pacing keeps two or so in flight per
/// session, so this only fills when the client stops reading.
pub const MAX_FRAMES: usize = 64;

/// What the queue may do with a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// May be dropped.
    Frame,
    /// Must arrive.
    Kept,
    /// Says all there is to know of its kind (the layout, agent status,
    /// git): a newer one makes a waiting one useless.
    Latest(Discriminant<ServerMsg>),
}

/// A message framed for the wire, with what a queue may do with it.
#[derive(Debug, Clone)]
pub struct Encoded {
    bytes: Vec<u8>,
    kind: Kind,
}

impl Encoded {
    pub fn new(msg: &ServerMsg) -> Self {
        let kind = match msg {
            ServerMsg::Frame { .. } => Kind::Frame,
            ServerMsg::Reply { .. } => Kind::Kept,
            ServerMsg::Layout { .. } | ServerMsg::Status { .. } | ServerMsg::Git { .. } => {
                Kind::Latest(std::mem::discriminant(msg))
            }
        };
        let mut bytes = Vec::new();
        // Writing to a Vec only fails for a message over the size cap.
        let _ = write_msg(&mut bytes, msg);
        Self { bytes, kind }
    }
}

#[derive(Default)]
struct Queue {
    items: VecDeque<(Vec<u8>, Kind)>,
    frames: usize,
    closed: bool,
}

#[derive(Default)]
pub struct Outbox {
    q: Mutex<Queue>,
    cv: Condvar,
}

impl Outbox {
    pub fn new() -> Self {
        Self::default()
    }

    /// Queue a message: a frame is dropped if too many are waiting, and
    /// a snapshot takes the place of one of its kind still waiting (which
    /// so arrives sooner, and newer).
    pub fn push(&self, msg: Encoded) {
        let mut q = self.q.lock().unwrap();
        if q.closed {
            return;
        }
        match msg.kind {
            Kind::Frame if q.frames >= MAX_FRAMES => return,
            Kind::Frame => q.frames += 1,
            Kind::Latest(_) => {
                if let Some(waiting) = q.items.iter_mut().find(|(_, k)| *k == msg.kind) {
                    waiting.0 = msg.bytes;
                    return;
                }
            }
            Kind::Kept => {}
        }
        q.items.push_back((msg.bytes, msg.kind));
        self.cv.notify_one();
    }

    /// The next message, waiting for one. `None` once closed.
    pub fn pop(&self) -> Option<Vec<u8>> {
        let mut q = self.q.lock().unwrap();
        loop {
            if q.closed {
                return None;
            }
            if let Some((bytes, kind)) = q.items.pop_front() {
                if kind == Kind::Frame {
                    q.frames -= 1;
                }
                return Some(bytes);
            }
            q = self.cv.wait(q).unwrap();
        }
    }

    /// Stop: pending and future messages are discarded and `pop` returns `None`.
    pub fn close(&self) {
        let mut q = self.q.lock().unwrap();
        q.closed = true;
        q.items.clear();
        self.cv.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use proto::wire::Reply;

    use super::*;

    fn frame(n: u8) -> Encoded {
        Encoded {
            bytes: vec![n],
            kind: Kind::Frame,
        }
    }

    fn reply(req: u32) -> Encoded {
        Encoded::new(&ServerMsg::Reply {
            req,
            reply: Reply::Ok,
        })
    }

    fn status() -> Encoded {
        Encoded::new(&ServerMsg::Status {
            panes: BTreeMap::new(),
        })
    }

    fn git() -> Encoded {
        Encoded::new(&ServerMsg::Git {
            panes: BTreeMap::new(),
        })
    }

    /// `msg`, with its first byte changed so two of a kind differ.
    fn marked(mut msg: Encoded, n: u8) -> Encoded {
        msg.bytes[0] = n;
        msg
    }

    #[test]
    fn frames_drop_when_full_but_other_messages_stay() {
        let o = Outbox::new();
        for i in 0..MAX_FRAMES + 5 {
            o.push(frame(i as u8));
        }
        o.push(reply(1));
        for i in 0..MAX_FRAMES {
            assert_eq!(o.pop(), Some(vec![i as u8]));
        }
        assert_eq!(o.pop(), Some(reply(1).bytes));
        // Room again.
        o.push(frame(1));
        assert_eq!(o.pop(), Some(vec![1]));
        o.close();
        assert_eq!(o.pop(), None);
    }

    #[test]
    fn a_snapshot_replaces_a_waiting_one_of_its_kind() {
        let o = Outbox::new();
        o.push(marked(status(), 1));
        o.push(reply(1));
        o.push(git());
        o.push(marked(status(), 2));
        assert_eq!(o.pop(), Some(marked(status(), 2).bytes));
        assert_eq!(o.pop(), Some(reply(1).bytes));
        // Once sent, the next one queues again.
        o.push(marked(status(), 3));
        assert_eq!(o.pop(), Some(git().bytes));
        assert_eq!(o.pop(), Some(marked(status(), 3).bytes));
    }
}
