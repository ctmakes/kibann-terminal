//! The screens and parts Kibann comes with, built into the binary, and the
//! parts the app draws itself.

use std::borrow::Cow;
use std::path::Path;

pub(super) mod files {
    include!(concat!(env!("OUT_DIR"), "/builtin_files.rs"));
}

/// Parts drawn by the app itself rather than a web page, by name, with
/// what they are. Each can be in a screen once.
pub const NATIVE_PARTS: &[(&str, &str)] = &[
    (
        "sidebar",
        "Kibann's sidebar: every pane, grouped by repository, with its agent",
    ),
    (
        "tabs",
        "Kibann's tab bar (shown when there's more than one tab)",
    ),
];

/// The file every part's page gets first: the `kibann` object.
pub const LIBRARY: &str = "kibann.js";
/// Its types, for agents writing a part.
pub const TYPES: &str = "kibann.d.ts";

/// A file Kibann comes with, by its path from the repository's root
/// (`screens/board/screen.json`, `parts/kibann.js`).
pub fn builtin_file(path: &str) -> Option<&'static [u8]> {
    files::FILES
        .iter()
        .find(|(p, _)| *p == path)
        .map(|(_, b)| *b)
}

/// A built-in file to serve. A debug build reads it from the repository
/// when it's there, so edits to Kibann's own parts show without a rebuild.
pub(super) fn served_builtin(path: &str) -> Option<Cow<'static, [u8]>> {
    let embedded = builtin_file(path)?;
    if cfg!(debug_assertions) {
        let file = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(path);
        if let Ok(b) = std::fs::read(file) {
            return Some(Cow::Owned(b));
        }
    }
    Some(Cow::Borrowed(embedded))
}

pub(super) fn builtin_text(path: &str) -> Option<&'static str> {
    builtin_file(path).and_then(|b| std::str::from_utf8(b).ok())
}

/// The names under `dir/` (`screens` or `parts`) that Kibann comes with.
pub(super) fn builtin_names(dir: &str, file: &str) -> Vec<&'static str> {
    let mut v: Vec<&str> = files::FILES
        .iter()
        .filter_map(|(p, _)| {
            let rest = p.strip_prefix(dir)?.strip_prefix('/')?;
            let (name, f) = rest.split_once('/')?;
            (f == file).then_some(name)
        })
        .collect();
    v.sort_unstable();
    v.dedup();
    v
}
