//! The session thread's inbox: control messages, always taken first, and
//! the program's output, bounded so a flood of it slows the reader down
//! instead of growing memory.

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Instant;

use super::Msg;

/// Chunks of output in flight to the session thread.
const OUTPUT_CHUNKS: usize = 256;

#[derive(Default)]
struct State {
    control: VecDeque<Msg>,
    output: VecDeque<Vec<u8>>,
    /// Control senders still around.
    senders: usize,
    /// The output's reader is gone: what's queued is the last of it.
    reader_done: bool,
    /// The inbox is gone: nothing reads any more.
    closed: bool,
}

#[derive(Default)]
struct Queue {
    state: Mutex<State>,
    /// Something was queued, or a sender went.
    ready: Condvar,
    /// Output was taken, or the inbox went.
    space: Condvar,
}

impl Queue {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// A new inbox, a sender of control messages, and the output's sender.
pub(super) fn new() -> (Inbox, Sender, OutputSender) {
    let q = Arc::new(Queue::default());
    q.lock().senders = 1;
    (Inbox(q.clone()), Sender(q.clone()), OutputSender(q))
}

/// Sends control messages; clones send to the same inbox.
pub(super) struct Sender(Arc<Queue>);

impl Sender {
    pub(super) fn send(&self, m: Msg) {
        let mut s = self.0.lock();
        if !s.closed {
            s.control.push_back(m);
            self.0.ready.notify_one();
        }
    }
}

impl Clone for Sender {
    fn clone(&self) -> Self {
        self.0.lock().senders += 1;
        Sender(self.0.clone())
    }
}

impl Drop for Sender {
    fn drop(&mut self) {
        self.0.lock().senders -= 1;
        self.0.ready.notify_one();
    }
}

/// Sends the program's output. Dropping it ends the output.
pub(super) struct OutputSender(Arc<Queue>);

impl OutputSender {
    /// Queue `data`, waiting while the queue is full. `false` once nothing
    /// reads any more.
    pub(super) fn send(&self, data: Vec<u8>) -> bool {
        let mut s = self.0.lock();
        while s.output.len() >= OUTPUT_CHUNKS && !s.closed {
            s = self.0.space.wait(s).unwrap_or_else(|e| e.into_inner());
        }
        if s.closed {
            return false;
        }
        s.output.push_back(data);
        self.0.ready.notify_one();
        true
    }
}

impl Drop for OutputSender {
    fn drop(&mut self) {
        self.0.lock().reader_done = true;
        self.0.ready.notify_one();
    }
}

/// One message from an [`Inbox`].
pub(super) enum In {
    Msg(Msg),
    Output(Vec<u8>),
    /// The output has ended.
    End,
}

pub(super) struct Inbox(Arc<Queue>);

impl Inbox {
    /// Wait until `wake` (forever if `None`) for a message, control first;
    /// output only while `output` (it hasn't ended). `None` on timeout;
    /// `Err` once nothing can send any more.
    pub(super) fn wait(&self, wake: Option<Instant>, output: bool) -> Result<Option<In>, ()> {
        let mut s = self.0.lock();
        loop {
            if let Some(m) = self.take(&mut s, output) {
                return Ok(Some(m));
            }
            if s.senders == 0 {
                return Err(());
            }
            s = match wake {
                None => self.0.ready.wait(s).unwrap_or_else(|e| e.into_inner()),
                Some(w) => {
                    let now = Instant::now();
                    if now >= w {
                        return Ok(None);
                    }
                    let waited = self.0.ready.wait_timeout(s, w - now);
                    waited.unwrap_or_else(|e| e.into_inner()).0
                }
            };
        }
    }

    /// The next waiting message, control first; output only if `output`.
    pub(super) fn next(&self, output: bool) -> Option<In> {
        self.take(&mut self.0.lock(), output)
    }

    fn take(&self, s: &mut State, output: bool) -> Option<In> {
        if let Some(m) = s.control.pop_front() {
            return Some(In::Msg(m));
        }
        if !output {
            return None;
        }
        if let Some(data) = s.output.pop_front() {
            self.0.space.notify_one();
            return Some(In::Output(data));
        }
        s.reader_done.then_some(In::End)
    }
}

impl Drop for Inbox {
    fn drop(&mut self) {
        let mut s = self.0.lock();
        s.closed = true;
        s.control.clear();
        s.output.clear();
        self.0.space.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn control_before_output_and_end_after_it() {
        let (inbox, tx, out) = new();
        assert!(out.send(b"a".to_vec()));
        tx.send(Msg::Shutdown);
        assert!(matches!(inbox.next(true), Some(In::Msg(Msg::Shutdown))));
        assert!(matches!(inbox.next(true), Some(In::Output(d)) if d == b"a"));
        assert!(inbox.next(true).is_none());
        drop(out);
        assert!(inbox.next(false).is_none());
        assert!(matches!(inbox.next(true), Some(In::End)));
    }

    #[test]
    fn wait_times_out_then_ends_with_the_senders() {
        let (inbox, tx, _out) = new();
        let soon = Instant::now() + Duration::from_millis(10);
        assert!(matches!(inbox.wait(Some(soon), true), Ok(None)));
        drop(tx);
        assert!(inbox.wait(None, false).is_err());
    }

    #[test]
    fn a_full_queue_waits_and_a_gone_inbox_frees_the_reader() {
        let (inbox, _tx, out) = new();
        let reader = std::thread::spawn(move || {
            let mut sent = 0;
            while out.send(vec![0]) {
                sent += 1;
            }
            sent
        });
        while inbox.0.lock().output.len() < OUTPUT_CHUNKS {
            std::thread::yield_now();
        }
        assert!(matches!(inbox.next(true), Some(In::Output(_))));
        drop(inbox);
        assert!(reader.join().unwrap() <= OUTPUT_CHUNKS + 1);
    }
}
