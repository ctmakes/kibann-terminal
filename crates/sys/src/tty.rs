//! The terminal a command line program runs in (Unix).

use std::io;

/// Stdin in raw mode until dropped: no echo, no line editing, no signals
/// from keys.
pub struct Raw(libc::termios);

impl Raw {
    /// `Err` when stdin isn't a terminal.
    pub fn enable() -> io::Result<Self> {
        // SAFETY: tcgetattr fills the zeroed termios; tcsetattr reads one.
        unsafe {
            let mut t: libc::termios = std::mem::zeroed();
            if libc::tcgetattr(libc::STDIN_FILENO, &mut t) != 0 {
                return Err(io::Error::last_os_error());
            }
            let saved = t;
            libc::cfmakeraw(&mut t);
            if libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &t) != 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(Self(saved))
        }
    }
}

impl Drop for Raw {
    fn drop(&mut self) {
        // SAFETY: restores the attributes tcgetattr gave.
        unsafe { libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &self.0) };
    }
}

/// Stdout's terminal size, `(cols, rows)`; `None` when it isn't a terminal.
pub fn size() -> Option<(u16, u16)> {
    // SAFETY: TIOCGWINSZ only writes a winsize into the one we pass.
    let mut ws: libc::winsize = unsafe { std::mem::zeroed() };
    let ok = unsafe { libc::ioctl(libc::STDOUT_FILENO, libc::TIOCGWINSZ, &mut ws) } == 0;
    (ok && ws.ws_col > 0 && ws.ws_row > 0).then_some((ws.ws_col, ws.ws_row))
}
