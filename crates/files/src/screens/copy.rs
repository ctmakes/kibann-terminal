//! `kibann screen copy`: a built-in or user screen or part copied into the
//! user's folder to edit.

use std::io;
use std::path::{Path, PathBuf};

use super::*;

/// Copy screen `from` (the user's or built in) to the user's screens as
/// `to`, with any parts it uses that are built in left as they are. The
/// new folder.
pub fn copy(from: &str, to: &str, force: bool) -> Result<PathBuf, String> {
    if !valid_name(to) {
        return Err(format!(
            "{to:?} can't be a screen's name (lowercase letters, digits and dashes)"
        ));
    }
    let (text, origin) = find(from)?;
    let dir = sys::paths::screens_dir()
        .ok_or("no home directory for the screens folder")?
        .join(to);
    if dir.join("screen.json").exists() && !force {
        return Err(format!(
            "{} exists (--force replaces it)",
            dir.join("screen.json").display()
        ));
    }
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    std::fs::write(dir.join("screen.json"), text).map_err(|e| e.to_string())?;
    // Its preview, when it has one.
    let preview: Option<Vec<u8>> = match origin {
        Origin::User(d) => std::fs::read(d.join("preview.png")).ok(),
        Origin::Builtin => builtin_file(&format!("screens/{from}/preview.png")).map(<[u8]>::to_vec),
    };
    if let Some(p) = preview {
        let _ = std::fs::write(dir.join("preview.png"), p);
    }
    Ok(dir)
}

/// Copy the built-in part `from` to the user's parts as `to`, to change
/// it. The new folder.
pub fn copy_part(from: &str, to: &str, force: bool) -> Result<PathBuf, String> {
    if !valid_name(to) || NATIVE_PARTS.iter().any(|(n, _)| *n == to) {
        return Err(format!("{to:?} can't be a part's name"));
    }
    let (_, origin) = part(from)?;
    let dir = sys::paths::parts_dir()
        .ok_or("no home directory for the parts folder")?
        .join(to);
    if dir.join("part.json").exists() && !force {
        return Err(format!(
            "{} exists (--force replaces it)",
            dir.join("part.json").display()
        ));
    }
    let files: Vec<(String, Vec<u8>)> = match origin {
        Origin::Builtin => {
            let prefix = format!("parts/{from}/");
            builtin::files::FILES
                .iter()
                .filter_map(|(p, b)| Some((p.strip_prefix(&prefix)?.to_owned(), b.to_vec())))
                .collect()
        }
        Origin::User(src) => {
            let mut all = Vec::new();
            collect(&src, &src, &mut all).map_err(|e| e.to_string())?;
            all
        }
    };
    for (rel, bytes) in files {
        let f = dir.join(&rel);
        if let Some(d) = f.parent() {
            std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
        }
        std::fs::write(&f, bytes).map_err(|e| format!("{}: {e}", f.display()))?;
    }
    Ok(dir)
}

fn collect(root: &Path, dir: &Path, out: &mut Vec<(String, Vec<u8>)>) -> io::Result<()> {
    for e in std::fs::read_dir(dir)? {
        let e = e?;
        let p = e.path();
        if e.file_type()?.is_dir() {
            collect(root, &p, out)?;
        } else if e.file_type()?.is_file() {
            let rel = p
                .strip_prefix(root)
                .unwrap_or(&p)
                .to_string_lossy()
                .replace('\\', "/");
            out.push((rel, std::fs::read(&p)?));
        }
    }
    Ok(())
}
