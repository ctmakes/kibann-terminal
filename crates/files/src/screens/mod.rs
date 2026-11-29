//! Screens and parts: their files' format ([`types`]) and what a part sees
//! of the window ([`api`]); where they're found (the user's in the config
//! folder, else the ones Kibann comes with), reading and checking them,
//! serving a part's files to the app, and what each part was allowed to
//! do.
//!
//! The app shows them; `kibann screen` lists, checks and copies them.

use std::collections::{BTreeMap, HashSet};
use std::path::{Component, Path, PathBuf};

use crate::config::valid_name;

pub mod api;
mod builtin;
mod check;
mod copy;
mod parts;
mod serve;
pub mod types;

pub use api::*;
pub use builtin::{LIBRARY, NATIVE_PARTS, TYPES, builtin_file};
use builtin::{builtin_names, builtin_text, served_builtin};
pub use check::*;
pub use copy::*;
pub use parts::*;
pub use serve::*;
pub use types::*;

/// Where a screen or part is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Origin {
    Builtin,
    /// Its folder.
    User(PathBuf),
}

fn user_folder(dir: Option<PathBuf>, name: &str, file: &str) -> Option<PathBuf> {
    let d = dir?.join(name);
    d.join(file).is_file().then_some(d)
}

// ---- Screens ----

/// Every screen: the user's, then the built-in ones they don't replace.
pub fn list() -> Vec<ScreenEntry> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    if let Some(dir) = sys::paths::screens_dir()
        && let Ok(entries) = std::fs::read_dir(&dir)
    {
        let mut names: Vec<String> = entries
            .flatten()
            .filter(|e| e.path().join("screen.json").is_file())
            .filter_map(|e| e.file_name().to_str().map(str::to_owned))
            .filter(|n| valid_name(n))
            .collect();
        names.sort();
        for name in names {
            let path = dir.join(&name).join("screen.json");
            let about = std::fs::read_to_string(&path)
                .ok()
                .and_then(|t| parse(&t).ok())
                .and_then(|s| s.about);
            seen.insert(name.clone());
            out.push(ScreenEntry {
                name,
                about,
                builtin: false,
                path: Some(path.to_string_lossy().into_owned()),
            });
        }
    }
    for name in builtin_names("screens", "screen.json") {
        if seen.contains(name) {
            continue;
        }
        let about = builtin_text(&format!("screens/{name}/screen.json"))
            .and_then(|t| parse(t).ok())
            .and_then(|s| s.about);
        out.push(ScreenEntry {
            name: name.to_owned(),
            about,
            builtin: true,
            path: None,
        });
    }
    out
}

/// The screen named `name`, its text and where it is.
pub fn find(name: &str) -> Result<(String, Origin), String> {
    if !valid_name(name) {
        return Err(format!(
            "{name:?} can't be a screen's name (lowercase letters, digits and dashes)"
        ));
    }
    if let Some(d) = user_folder(sys::paths::screens_dir(), name, "screen.json") {
        let text = std::fs::read_to_string(d.join("screen.json"))
            .map_err(|e| format!("{}: {e}", d.join("screen.json").display()))?;
        return Ok((text, Origin::User(d)));
    }
    builtin_text(&format!("screens/{name}/screen.json"))
        .map(|t| (t.to_owned(), Origin::Builtin))
        .ok_or_else(|| format!("no screen named {name} (kibann screen list shows them)"))
}

/// A screen's text, read: `line:column: what's wrong` when it can't be.
pub fn parse(text: &str) -> Result<Screen, String> {
    serde_json::from_str(text).map_err(|e| {
        let msg = e.to_string();
        let msg = match msg.rfind(" at line ") {
            Some(i) => &msg[..i],
            None => &msg,
        };
        format!("{}:{}: {msg}", e.line(), e.column())
    })
}

/// Every web part `screen` uses, once each, in order.
pub fn parts_of(screen: &Screen) -> Vec<String> {
    fn walk(n: &Node, out: &mut Vec<String>) {
        if let Some(p) = n.content.as_ref().and_then(|c| c.part.as_ref()) {
            out.push(p.clone());
        }
        for c in &n.children {
            walk(c, out);
        }
    }
    let mut all = Vec::new();
    walk(&screen.root, &mut all);
    all.extend(
        screen
            .floating
            .iter()
            .filter_map(|f| f.content.part.clone()),
    );
    let mut seen = HashSet::new();
    all.retain(|p| !NATIVE_PARTS.iter().any(|(n, _)| n == p) && seen.insert(p.clone()));
    all
}

/// Read and check the screen `name`.
pub fn read(name: &str) -> Result<(Screen, Origin), String> {
    let (text, origin) = find(name)?;
    let file = match &origin {
        Origin::User(d) => d.join("screen.json").to_string_lossy().into_owned(),
        Origin::Builtin => format!("{name} (built in)"),
    };
    let screen = parse(&text).map_err(|e| format!("{file}:{e}"))?;
    let problems = check(&screen, &|p| part(p).map(|_| ()));
    if !problems.is_empty() {
        return Err(format!("{file}: {}", problems.join("; ")));
    }
    Ok((screen, origin))
}

/// The screen `name` as the app shows it: its parts' pages are served
/// from `base` (`kpart://localhost/`).
pub fn now(name: &str, base: &str) -> Result<ScreenNow, String> {
    let (screen, _) = read(name)?;
    let mut parts = BTreeMap::new();
    for p in parts_of(&screen) {
        let (manifest, origin) = part(&p)?;
        let granted = granted(&origin, &manifest);
        parts.insert(
            p.clone(),
            PartNow {
                url: format!("{base}{p}/index.html"),
                manifest,
                granted,
            },
        );
    }
    Ok(ScreenNow {
        name: name.to_owned(),
        screen,
        parts,
        problem: String::new(),
    })
}

// ---- Parts ----

/// When a screen or part last changed on disk: for noticing edits.
pub fn stamp() -> Vec<(PathBuf, Option<std::time::SystemTime>)> {
    let mut out = Vec::new();
    for dir in [sys::paths::screens_dir(), sys::paths::parts_dir()]
        .into_iter()
        .flatten()
    {
        walk_stamps(&dir, 0, &mut out);
    }
    out.sort();
    out
}

fn walk_stamps(dir: &Path, depth: usize, out: &mut Vec<(PathBuf, Option<std::time::SystemTime>)>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        let Ok(t) = e.file_type() else { continue };
        if t.is_dir() && depth < 4 {
            walk_stamps(&p, depth + 1, out);
        } else if t.is_file() {
            let m = e.metadata().and_then(|m| m.modified()).ok();
            out.push((p, m));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn no_parts(p: &str) -> Result<(), String> {
        Err(format!("no part named {p}"))
    }

    fn problems(json: &str) -> Vec<String> {
        check(&parse(json).unwrap(), &no_parts)
    }

    #[test]
    fn every_builtin_screen_reads_and_checks() {
        let names = builtin_names("screens", "screen.json");
        assert!(names.contains(&"default"), "{names:?}");
        for n in names {
            let text = builtin_text(&format!("screens/{n}/screen.json")).unwrap();
            let s = parse(text).unwrap_or_else(|e| panic!("{n}: {e}"));
            let p = check(&s, &|p| {
                builtin_file(&format!("parts/{p}/part.json"))
                    .map(|_| ())
                    .ok_or_else(|| format!("no built-in part {p}"))
            });
            assert!(p.is_empty(), "{n}: {p:?}");
            assert!(s.about.is_some(), "{n} says what it's for");
        }
    }

    #[test]
    fn every_builtin_part_reads() {
        for n in builtin_names("parts", "part.json") {
            let text = builtin_text(&format!("parts/{n}/part.json")).unwrap();
            let m: PartManifest = serde_json::from_str(text).unwrap_or_else(|e| panic!("{n}: {e}"));
            assert!(m.about.is_some(), "{n} says what it is");
            assert!(
                builtin_file(&format!("parts/{n}/index.html")).is_some(),
                "{n}"
            );
        }
        assert!(builtin_file("parts/kibann.js").is_some());
        assert!(builtin_file("parts/kibann.d.ts").is_some());
    }

    /// The examples in the guide for agents read and check.
    #[test]
    fn the_guides_examples_are_right() {
        let guide = include_str!("../../../../skills/kibann-screens/SKILL.md");
        let blocks: Vec<&str> = guide
            .split("```json\n")
            .skip(1)
            .map(|b| b.split("```").next().unwrap())
            .collect();
        assert_eq!(blocks.len(), 2, "a screen and a part.json");
        let screen = parse(blocks[0]).unwrap_or_else(|e| panic!("{e}"));
        let p = check(&screen, &|p| {
            builtin_file(&format!("parts/{p}/part.json"))
                .map(|_| ())
                .ok_or_else(|| format!("no built-in part {p}"))
        });
        assert!(p.is_empty(), "{p:?}");
        let m: PartManifest = serde_json::from_str(blocks[1]).unwrap();
        assert_eq!(m.permissions.exec, vec!["gh"]);
    }

    #[test]
    fn mistakes_say_where() {
        let e = parse("{\n  \"root\": {\"type\": \"block\", \"colour\": 1}\n}").unwrap_err();
        assert!(e.starts_with("2:"), "{e}");
        assert!(e.contains("unknown field `colour`"), "{e}");
        let e = parse("{\"root\": {\"type\": \"grid\"}}").unwrap_err();
        assert!(e.contains("unknown variant `grid`"), "{e}");
    }

    #[test]
    fn what_check_catches() {
        let p = problems(
            r#"{"root": {"type": "row", "children": [
                {"type": "block", "id": "a", "content": {"tab": "active"}},
                {"type": "block", "id": "a", "content": {"pane": "focused"}},
                {"type": "block", "content": {"part": "nope", "props": 1}},
                {"type": "block", "content": {"tab": "active", "part": "sidebar"}},
                {"type": "block"},
                {"type": "column", "children": []},
                {"type": "block", "resizable": true, "content": {"part": "sidebar"}},
                {"type": "block", "content": {"part": "sidebar"}, "style": {"position": "fixed", "background": "url(https://x)"}},
                {"type": "stack", "active": "zz", "children": [{"type": "block", "content": {"part": "tabs"}}]}
            ]}}"#,
        );
        let has = |s: &str| p.iter().any(|x| x.contains(s));
        assert!(has("another node has the id \"a\""), "{p:#?}");
        assert!(has("the terminals are in another block already"), "{p:#?}");
        assert!(has("no part named nope"), "{p:#?}");
        assert!(has("content is one of tab, pane or part"), "{p:#?}");
        assert!(has("a block needs content"), "{p:#?}");
        assert!(has("needs children"), "{p:#?}");
        assert!(has("resizable needs a px size"), "{p:#?}");
        assert!(has("resizable needs an id"), "{p:#?}");
        assert!(has("sidebar is in another block already"), "{p:#?}");
        assert!(has("style can't set \"position\""), "{p:#?}");
        assert!(has("style background can't be"), "{p:#?}");
        assert!(has("no child has the id \"zz\""), "{p:#?}");
    }

    #[test]
    fn a_plain_screen_is_fine() {
        let p = problems(
            r##"{"root": {"type": "row", "children": [
                {"type": "block", "size": "auto", "content": {"part": "sidebar"}},
                {"type": "column", "children": [
                    {"type": "block", "size": "auto", "content": {"part": "tabs"}},
                    {"type": "block", "content": {"tab": "active"}, "style": {"padding": "4px"}}
                ]}
            ]}, "chrome": {"colors": {"sidebar": "#101010"}}}"##,
        );
        assert!(p.is_empty(), "{p:?}");
    }

    #[test]
    fn pages_get_the_library_first() {
        let page = with_library(b"<!doctype html><html><head><title>x</title></head></html>");
        assert_eq!(
            String::from_utf8(page).unwrap(),
            "<!doctype html><html><head><script src=\"../kibann.js\"></script><title>x</title></head></html>"
        );
        let page = with_library(b"<!DOCTYPE html><div>hi</div>");
        assert_eq!(
            String::from_utf8(page).unwrap(),
            "<!DOCTYPE html><script src=\"../kibann.js\"></script><div>hi</div>"
        );
    }

    #[test]
    fn serving_stays_in_the_part() {
        assert!(serve("kibann.js").is_some());
        assert!(serve("board/../../etc/passwd").is_none());
        assert!(serve("board/%2e%2e/x").is_none());
        assert!(serve("Board/index.html").is_none());
        let (page, mime) = serve("board/index.html").unwrap();
        assert!(mime.starts_with("text/html"));
        assert!(String::from_utf8_lossy(&page).contains("../kibann.js"));
    }

    #[test]
    fn csp_lets_out_only_what_was_allowed() {
        let none = csp("kpart://localhost", &Permissions::default());
        assert!(none.contains("connect-src 'none'"));
        let net = csp(
            "kpart://localhost",
            &Permissions {
                net: vec!["api.github.com".into()],
                ..Default::default()
            },
        );
        assert!(net.contains("connect-src https://api.github.com wss://api.github.com;"));
    }
}
