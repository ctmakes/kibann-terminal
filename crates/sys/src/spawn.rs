//! Starting a process that outlives its starter.

use std::process::Command;

/// Make `cmd` start on its own: in a session of its own on Unix, so no
/// terminal's hang-up reaches it; with no console and out of the starter's
/// Ctrl+C group on Windows, so closing the starter's console doesn't end it.
#[cfg(unix)]
pub fn detach(cmd: &mut Command) {
    use std::os::unix::process::CommandExt;
    // SAFETY: setsid is async-signal-safe.
    unsafe {
        cmd.pre_exec(|| {
            if libc::setsid() == -1 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
}

#[cfg(windows)]
pub fn detach(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    cmd.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
}

/// Close every descriptor but stdin, stdout and stderr. A process that
/// outlives whoever started it mustn't keep their files open: on macOS a
/// `fork` in another of the starter's threads can hand the child
/// descriptors that weren't close-on-exec yet, like the pipe on which that
/// thread's own `spawn` waits for its child's `exec` (which then never
/// returns while this process lives). Call it first thing, before any
/// thread starts.
#[cfg(unix)]
pub fn close_inherited() {
    let Ok(dir) = std::fs::read_dir("/dev/fd") else {
        return;
    };
    // Listed first, closed after: reading the directory uses a descriptor.
    let fds: Vec<i32> = dir
        .filter_map(|e| e.ok()?.file_name().to_str()?.parse().ok())
        .filter(|fd| *fd > 2)
        .collect();
    for fd in fds {
        // SAFETY: nothing in this process uses these yet; the one that was
        // reading /dev/fd is already closed (EBADF, ignored).
        unsafe { libc::close(fd) };
    }
}

/// Nothing to do: Windows hands a child only the handles marked to inherit.
#[cfg(windows)]
pub fn close_inherited() {}

/// How far [`keep_none`] looks: the descriptor limit, at most 65536. Found
/// before forking: the child may only make async-signal-safe calls.
#[cfg(unix)]
pub fn fd_limit() -> libc::c_int {
    let mut r = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: getrlimit fills in `r`.
    let cur = if unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut r) } == 0 {
        r.rlim_cur
    } else {
        1024
    };
    cur.min(1 << 16) as libc::c_int
}

/// In a child between `fork` and `exec`: mark every descriptor above 2
/// close-on-exec, so the program keeps none of this process's. Another
/// thread's that wasn't close-on-exec yet (std marks a pipe or a socket
/// after making it, on macOS; `openpty` makes both ends without) would
/// stay open for as long as a shell runs: another pane's pty, which then
/// never ends, or the pipe another thread's `spawn` waits on, which then
/// never returns. Marked rather than closed, so std's own pipe still says
/// whether `exec` failed. Only async-signal-safe calls; `limit` is
/// [`fd_limit`].
#[cfg(unix)]
pub fn keep_none(limit: libc::c_int) {
    #[cfg(target_os = "linux")]
    {
        // SAFETY: close_range only changes flags (Linux 5.11 and later).
        let r = unsafe {
            libc::syscall(
                libc::SYS_close_range,
                3u32,
                u32::MAX,
                libc::CLOSE_RANGE_CLOEXEC,
            )
        };
        if r == 0 {
            return;
        }
    }
    for fd in 3..limit {
        // SAFETY: fcntl on a number that may or may not be open (EBADF).
        unsafe {
            let flags = libc::fcntl(fd, libc::F_GETFD);
            if flags >= 0 && flags & libc::FD_CLOEXEC == 0 {
                libc::fcntl(fd, libc::F_SETFD, flags | libc::FD_CLOEXEC);
            }
        }
    }
}
