//! `/usr/bin/open` does it all.

use std::io;
use std::path::Path;
use std::process::Command;

fn open() -> Command {
    Command::new("/usr/bin/open")
}

/// In the browser, mail app and so on.
pub fn open_url(url: &str) -> io::Result<()> {
    run(open().arg(url))
}

/// With the file's default app (Finder for a folder).
pub fn open_path(path: &Path) -> io::Result<()> {
    run(open().arg(path))
}

/// Selected in Finder, not opened.
pub fn reveal(path: &Path) -> io::Result<()> {
    run(open().arg("-R").arg(path))
}

/// In the text editor, not whatever opens files without an extension.
pub fn edit(path: &Path) -> io::Result<()> {
    run(open().arg("-t").arg(path))
}

/// The menu bar always has room for the icon.
pub fn has_tray() -> bool {
    true
}

/// Wait for `cmd` and fail on a nonzero exit.
fn run(cmd: &mut std::process::Command) -> std::io::Result<()> {
    let s = cmd.status()?;
    if s.success() {
        Ok(())
    } else {
        Err(std::io::Error::other(format!("{cmd:?}: {s}")))
    }
}
