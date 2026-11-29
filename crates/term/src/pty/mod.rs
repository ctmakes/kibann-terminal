//! The pseudo-terminal a pane's program runs on, and starting the program
//! on it: our own on Unix (`openpty`, a session of its own, the pty as its
//! controlling terminal), ConPTY through portable-pty on Windows.

use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::path::PathBuf;

use proto::Resize;

use crate::emulator::TERMINFO_NAME;

#[cfg(unix)]
mod unix;
#[cfg(unix)]
use unix as os;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as os;

/// What to start on a pty: a program, or the user's login shell.
#[derive(Debug, Clone, Default)]
pub struct Command {
    /// Program and arguments; `None` is the login shell.
    argv: Option<Vec<String>>,
    /// Variables set, in order, over what this process has.
    env: Vec<(OsString, OsString)>,
    /// Variables of this process the program doesn't get.
    remove: Vec<OsString>,
    /// Where it starts; the home directory when `None` or not a directory.
    cwd: Option<PathBuf>,
}

impl Command {
    /// `argv` (the login shell when it's `None` or empty) with the
    /// environment every pane's program gets: other terminals' variables
    /// gone, and ours.
    pub fn new(argv: Option<&[String]>) -> Self {
        let mut cmd = Command {
            argv: argv.filter(|a| !a.is_empty()).map(<[String]>::to_vec),
            ..Command::default()
        };
        cmd.remove = std::env::vars_os()
            .map(|(k, _)| k)
            .filter(|k| k.to_str().is_some_and(is_foreign_terminal_var))
            .collect();
        cmd.env("TERM", TERMINFO_NAME)
            .env("COLORTERM", "truecolor")
            .env("TERM_PROGRAM", "kibann")
            .env("TERM_PROGRAM_VERSION", env!("CARGO_PKG_VERSION"));
        cmd
    }

    pub fn env(&mut self, key: impl Into<OsString>, value: impl Into<OsString>) -> &mut Self {
        self.env.push((key.into(), value.into()));
        self
    }

    pub fn cwd(&mut self, dir: impl Into<PathBuf>) -> &mut Self {
        self.cwd = Some(dir.into());
        self
    }

    /// The value the program gets for `key`, set here or inherited.
    #[cfg(unix)]
    fn var(&self, key: &str) -> Option<OsString> {
        if let Some((_, v)) = self.env.iter().rev().find(|(k, _)| k == key) {
            return Some(v.clone());
        }
        if self.remove.iter().any(|k| k == key) {
            return None;
        }
        std::env::var_os(key)
    }
}

/// Variables describing the terminal (or multiplexer, or agent) that started
/// the app. Programs use them for feature detection, so inherited ones would
/// make them think they run somewhere else. Everything else, `EDITOR` and
/// `PATH` included, passes through.
pub fn is_foreign_terminal_var(name: &str) -> bool {
    const NAMES: &[&str] = &[
        "TERM_PROGRAM",
        "TERM_PROGRAM_VERSION",
        "TERM_SESSION_ID",
        "LC_TERMINAL",
        "LC_TERMINAL_VERSION",
        "COLORFGBG",
        "VTE_VERSION",
        "WINDOWID",
        "TMUX",
        "TMUX_PANE",
        "STY",
        "WT_SESSION",
        "WT_PROFILE_ID",
        "TERMINAL_EMULATOR",
        "CLAUDECODE",
        "CLAUDE_CODE_ENTRYPOINT",
    ];
    const PREFIXES: &[&str] = &[
        "GHOSTTY_",
        "ITERM_",
        "KITTY_",
        "WEZTERM_",
        "ALACRITTY_",
        "KONSOLE_",
        "VSCODE_",
        "KIBANN_",
    ];
    NAMES.contains(&name) || PREFIXES.iter().any(|p| name.starts_with(p))
}

/// A program started on a new pty.
pub struct Spawned {
    pub pty: Pty,
    pub child: Child,
    /// The program's output; the end once it and its children are gone.
    pub reader: Box<dyn Read + Send>,
    /// The program's input.
    pub writer: Box<dyn Write + Send>,
}

/// Start `cmd` on a new pty of `size`.
pub fn spawn(cmd: &Command, size: Resize) -> io::Result<Spawned> {
    os::spawn(cmd, size)
}

/// The pty's own side (the "master").
pub struct Pty(os::Pty);

impl Pty {
    pub fn resize(&self, size: Resize) -> io::Result<()> {
        self.0.resize(size)
    }

    /// The process group in the foreground (Unix); `None` where the pty
    /// can't say.
    pub fn foreground(&self) -> Option<i32> {
        self.0.foreground()
    }
}

/// The program started on the pty.
pub struct Child(os::Child);

impl Child {
    pub fn pid(&self) -> Option<u32> {
        self.0.pid()
    }

    /// Something that ends the program from another thread.
    pub fn killer(&self) -> Killer {
        Killer(self.0.killer())
    }

    /// Wait for it to end: its exit code (128 + the signal for one a signal
    /// ended), `None` when unknown.
    pub fn wait(&mut self) -> Option<u32> {
        self.0.wait()
    }

    /// Its exit code if it has ended.
    pub fn try_wait(&mut self) -> io::Result<Option<u32>> {
        self.0.try_wait()
    }
}

/// Ends the program: a hang-up on Unix, as closing a terminal sends.
pub struct Killer(os::Killer);

impl Killer {
    pub fn kill(&self) {
        self.0.kill();
    }
}

/// The size in the form both systems take.
fn cells(s: Resize) -> (u16, u16, u16, u16) {
    (
        s.rows.max(1),
        s.cols.max(1),
        s.cols.saturating_mul(s.cell_w),
        s.rows.saturating_mul(s.cell_h),
    )
}
