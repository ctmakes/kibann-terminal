//! A pty with `openpty`, and the program started on it as a terminal would:
//! a session of its own whose controlling terminal is the pty, default
//! signal handling, the login shell as `-zsh`.

use std::ffi::{CStr, OsStr, OsString};
use std::fs::File;
use std::io::{self, Read};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::Stdio;

use proto::Resize;

use super::{Command, Spawned};

pub struct Pty {
    master: OwnedFd,
}

pub struct Child {
    child: std::process::Child,
}

pub struct Killer {
    pid: libc::pid_t,
}

fn winsize(size: Resize) -> libc::winsize {
    let (ws_row, ws_col, ws_xpixel, ws_ypixel) = super::cells(size);
    libc::winsize {
        ws_row,
        ws_col,
        ws_xpixel,
        ws_ypixel,
    }
}

fn check(r: libc::c_int) -> io::Result<libc::c_int> {
    if r == -1 {
        Err(io::Error::last_os_error())
    } else {
        Ok(r)
    }
}

/// Close-on-exec, so no other program started later inherits it.
fn cloexec(fd: &OwnedFd) -> io::Result<()> {
    // SAFETY: fcntl on a descriptor we own.
    unsafe {
        let flags = check(libc::fcntl(fd.as_raw_fd(), libc::F_GETFD))?;
        check(libc::fcntl(
            fd.as_raw_fd(),
            libc::F_SETFD,
            flags | libc::FD_CLOEXEC,
        ))?;
    }
    Ok(())
}

fn openpty(size: Resize) -> io::Result<(OwnedFd, OwnedFd)> {
    let (mut master, mut slave) = (-1, -1);
    let ws = winsize(size);
    // SAFETY: openpty writes the two descriptors and only reads `ws` (a
    // `*mut` on macOS, a `*const` on Linux); no name buffer or termios.
    check(unsafe {
        libc::openpty(
            &mut master,
            &mut slave,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::addr_of!(ws).cast_mut(),
        )
    })?;
    // SAFETY: openpty succeeded, so both are open and ours alone.
    let (master, slave) = unsafe { (OwnedFd::from_raw_fd(master), OwnedFd::from_raw_fd(slave)) };
    cloexec(&master)?;
    cloexec(&slave)?;
    Ok((master, slave))
}

/// The user's entry in the password database: their shell and home.
fn passwd() -> (Option<PathBuf>, Option<PathBuf>) {
    // SAFETY: getpwuid's result is valid until the next call; it's copied
    // out at once. The daemon starts panes from one thread at a time.
    unsafe {
        let ent = libc::getpwuid(libc::getuid());
        if ent.is_null() {
            return (None, None);
        }
        let path = |p: *const libc::c_char| {
            (!p.is_null()).then(|| PathBuf::from(OsStr::from_bytes(CStr::from_ptr(p).to_bytes())))
        };
        (path((*ent).pw_shell), path((*ent).pw_dir))
    }
}

fn executable(p: &Path) -> bool {
    let Ok(c) = std::ffi::CString::new(p.as_os_str().as_bytes()) else {
        return false;
    };
    // SAFETY: a NUL-terminated path.
    unsafe { libc::access(c.as_ptr(), libc::X_OK) == 0 }
}

/// `$SHELL` if it can run, else the password database's, else `/bin/sh`.
fn login_shell(cmd: &Command) -> PathBuf {
    cmd.var("SHELL")
        .map(PathBuf::from)
        .filter(|s| executable(s))
        .or_else(|| passwd().0.filter(|s| executable(s)))
        .unwrap_or_else(|| "/bin/sh".into())
}

fn home(cmd: &Command) -> PathBuf {
    cmd.var("HOME")
        .map(PathBuf::from)
        .or_else(|| passwd().1)
        .unwrap_or_else(|| "/".into())
}

pub fn spawn(cmd: &Command, size: Resize) -> io::Result<Spawned> {
    let (master, slave) = openpty(size)?;
    let dir = cmd
        .cwd
        .clone()
        .filter(|d| d.is_dir())
        .unwrap_or_else(|| home(cmd));
    let shell = login_shell(cmd);
    let mut c = match cmd.argv.as_deref() {
        Some([program, args @ ..]) => {
            let mut c = std::process::Command::new(program);
            c.args(args);
            c
        }
        _ => {
            // A login shell: its name with a `-` in front as argv[0].
            let mut c = std::process::Command::new(&shell);
            let mut arg0 = OsString::from("-");
            arg0.push(shell.file_name().unwrap_or(shell.as_os_str()));
            c.arg0(arg0);
            c
        }
    };
    c.current_dir(&dir);
    for k in &cmd.remove {
        c.env_remove(k);
    }
    if cmd.var("SHELL").is_none() {
        c.env("SHELL", &shell);
    }
    c.envs(cmd.env.iter().map(|(k, v)| (k, v)));
    c.stdin(Stdio::from(slave.try_clone()?))
        .stdout(Stdio::from(slave.try_clone()?))
        .stderr(Stdio::from(slave));
    let limit = sys::spawn::fd_limit();
    // SAFETY: only async-signal-safe calls between fork and exec. std has
    // put the pty on 0, 1 and 2 by the time this runs.
    unsafe {
        c.pre_exec(move || {
            sys::spawn::keep_none(limit);
            // Dispositions and the mask a daemon thread had aren't the
            // program's.
            for sig in [
                libc::SIGCHLD,
                libc::SIGHUP,
                libc::SIGINT,
                libc::SIGQUIT,
                libc::SIGTERM,
                libc::SIGALRM,
                libc::SIGPIPE,
            ] {
                libc::signal(sig, libc::SIG_DFL);
            }
            let mut empty: libc::sigset_t = std::mem::zeroed();
            libc::sigemptyset(&mut empty);
            libc::sigprocmask(libc::SIG_SETMASK, &empty, std::ptr::null_mut());
            // A session of its own, with the pty as its terminal: job
            // control, SIGWINCH on resize, SIGHUP when it closes.
            check(libc::setsid())?;
            check(libc::ioctl(0, libc::TIOCSCTTY as _, 0))?;
            Ok(())
        });
    }
    let child = c.spawn()?;
    // The program's copies of the pty went with `c`; ours is the master.
    let reader = Box::new(Reader(File::from(master.try_clone()?)));
    let writer = Box::new(File::from(master.try_clone()?));
    Ok(Spawned {
        pty: super::Pty(Pty { master }),
        child: super::Child(Child { child }),
        reader,
        writer,
    })
}

/// The master's output. Linux says EIO once the program and its children
/// have closed the pty: that's the end, not an error.
struct Reader(File);

impl Read for Reader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self.0.read(buf) {
            Err(e) if e.raw_os_error() == Some(libc::EIO) => Ok(0),
            r => r,
        }
    }
}

impl Pty {
    pub fn resize(&self, size: Resize) -> io::Result<()> {
        let ws = winsize(size);
        // SAFETY: TIOCSWINSZ reads a winsize.
        check(unsafe { libc::ioctl(self.master.as_raw_fd(), libc::TIOCSWINSZ as _, &ws) })?;
        Ok(())
    }

    pub fn foreground(&self) -> Option<i32> {
        // SAFETY: tcgetpgrp on our descriptor.
        let pgrp = unsafe { libc::tcgetpgrp(self.master.as_raw_fd()) };
        (pgrp > 0).then_some(pgrp)
    }
}

fn code(status: std::process::ExitStatus) -> Option<u32> {
    match (status.code(), status.signal()) {
        (Some(c), _) => u32::try_from(c).ok(),
        (None, Some(sig)) => u32::try_from(128 + sig).ok(),
        (None, None) => None,
    }
}

impl Child {
    pub fn pid(&self) -> Option<u32> {
        Some(self.child.id())
    }

    pub fn killer(&self) -> Killer {
        Killer {
            pid: self.child.id() as libc::pid_t,
        }
    }

    pub fn wait(&mut self) -> Option<u32> {
        self.child.wait().ok().and_then(code)
    }

    pub fn try_wait(&mut self) -> io::Result<Option<u32>> {
        Ok(self.child.try_wait()?.and_then(code))
    }
}

impl Killer {
    pub fn kill(&self) {
        // SAFETY: a signal to the program's pid. A hang-up, as a closing
        // terminal sends: shells save their history; most programs end.
        unsafe { libc::kill(self.pid, libc::SIGHUP) };
    }
}
