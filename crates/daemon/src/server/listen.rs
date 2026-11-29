//! Taking clients from a socket (a named pipe on Windows).

use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::Daemon;

/// Where [`serve_socket`] listens, and when it stops.
pub struct SocketConfig {
    pub socket: PathBuf,
    /// Exit after this long with no clients and no running sessions.
    pub idle_exit: Duration,
}

/// How often the accept loop looks at whether it should stop.
const ACCEPT_WAIT: Duration = Duration::from_millis(50);

/// Listen on the socket and serve until shut down or idle. Then new
/// clients find nobody there, and the lock stays held until every session
/// has ended. Fails with `AddrInUse` if another daemon already serves this
/// socket.
pub fn serve_socket(daemon: &Arc<Daemon>, cfg: &SocketConfig) -> io::Result<()> {
    let listener = sys::endpoint::Listener::bind(&cfg.socket)?;
    let mut idle_since: Option<Instant> = None;
    let result = loop {
        if daemon.is_shut_down() {
            break Ok(());
        }
        match listener.accept(ACCEPT_WAIT) {
            Ok(Some(c)) => daemon.serve(c.reader, c.writer)?,
            Ok(None) => {}
            Err(e) => break Err(e),
        }
        if daemon.clients() == 0 && daemon.live_sessions() == 0 {
            let since = *idle_since.get_or_insert_with(Instant::now);
            if since.elapsed() >= cfg.idle_exit {
                break Ok(());
            }
        } else {
            idle_since = None;
        }
    };
    let lock = listener.close();
    daemon.shutdown();
    drop(lock);
    result
}
