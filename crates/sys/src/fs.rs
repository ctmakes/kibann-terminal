//! Files written whole.

use std::io;
use std::path::Path;

/// Write `text` to `path` (its directory made if missing) beside it and
/// rename it over, so a reader never sees half a file.
pub fn write_whole(path: &Path, text: &str) -> io::Result<()> {
    let dir = path
        .parent()
        .ok_or_else(|| io::Error::other("no directory for the file"))?;
    std::fs::create_dir_all(dir)?;
    let mut name = std::ffi::OsString::from(".");
    name.push(path.file_name().unwrap_or_default());
    name.push(".tmp");
    let tmp = dir.join(name);
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}
