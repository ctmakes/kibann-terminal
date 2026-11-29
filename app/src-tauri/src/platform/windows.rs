//! The shell's `open` verb, and Explorer to select a file.

use std::ffi::OsStr;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;

use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

fn wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain([0]).collect()
}

/// What double-clicking `target` would do.
fn shell_open(target: &OsStr) -> io::Result<()> {
    let verb = wide(OsStr::new("open"));
    let file = wide(target);
    // SAFETY: both strings are NUL-terminated and outlive the call; the
    // rest may be null.
    let r = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    // Above 32 is success; the rest are error codes.
    if r as usize > 32 {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "ShellExecute failed ({})",
            r as usize
        )))
    }
}

/// In the browser, mail app and so on.
pub fn open_url(url: &str) -> io::Result<()> {
    shell_open(OsStr::new(url))
}

/// With the file's default app (Explorer for a folder).
pub fn open_path(path: &Path) -> io::Result<()> {
    shell_open(path.as_os_str())
}

/// Selected in Explorer, not opened.
pub fn reveal(path: &Path) -> io::Result<()> {
    // Explorer parses its own command line: `/select,"C:\a b\c"`.
    let mut arg = std::ffi::OsString::from("/select,\"");
    arg.push(path.as_os_str());
    arg.push("\"");
    Command::new("explorer.exe").raw_arg(arg).spawn().map(drop)
}

/// In Notepad: Windows asks which app opens a file without an extension.
pub fn edit(path: &Path) -> io::Result<()> {
    Command::new("notepad.exe").arg(path).spawn().map(drop)
}
