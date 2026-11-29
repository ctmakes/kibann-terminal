//! Writing a workspace file from the layout on screen: [`write`].

use std::collections::HashMap;
use std::path::Path;

use super::*;
use proto::layout::{Dir, PaneId, Tree};

/// A tab to write.
pub struct SaveTab<'a> {
    pub title: Option<&'a str>,
    pub tree: &'a Tree,
    pub focused: PaneId,
}

/// What's known about a pane being written.
#[derive(Debug, Clone, Default)]
pub struct SavePane {
    pub cwd: Option<String>,
    /// The command line to type, when something other than the shell runs.
    pub command: Option<String>,
}

pub struct SaveOptions<'a> {
    pub name: Option<&'a str>,
    /// Index of the tab shown.
    pub active: usize,
    /// Write directories under this one relative to it (for a project's
    /// `.kibann/workspace.toml`).
    pub relative_to: Option<&'a Path>,
    /// Write directories under home as `~/...`.
    pub home: Option<&'a Path>,
}

/// A workspace file for `tabs`, which [`parse`] reads back as the same tabs.
pub fn write(
    tabs: &[SaveTab<'_>],
    panes: &HashMap<PaneId, SavePane>,
    opts: &SaveOptions<'_>,
) -> String {
    let mut out = String::new();
    if let Some(n) = opts.name {
        out.push_str(&format!("name = {}\n", quote(n)));
    }
    let w = Writer { panes, opts };
    for (i, t) in tabs.iter().enumerate() {
        out.push_str(if out.is_empty() {
            "[[tab]]\n"
        } else {
            "\n[[tab]]\n"
        });
        if let Some(title) = t.title {
            out.push_str(&format!("title = {}\n", quote(title)));
        }
        if i == opts.active && i != 0 {
            out.push_str("focus = true\n");
        }
        let order = t.tree.panes();
        let dirs: Vec<Option<String>> = order.iter().map(|p| w.cwd(*p)).collect();
        // One directory for the whole tab when every pane shares it.
        let common = dirs
            .first()
            .cloned()
            .flatten()
            .filter(|d| dirs.iter().all(|x| x.as_deref() == Some(d)));
        if let Some(d) = common
            .as_ref()
            .filter(|d| !(d.as_str() == "." && opts.relative_to.is_some()))
        {
            out.push_str(&format!("cwd = {}\n", quote(d)));
        }
        let focus = (order.first() != Some(&t.focused)).then_some(t.focused);
        match t.tree {
            Tree::Leaf { pane } => {
                if let Some(c) = &w.pane(*pane).command {
                    out.push_str(&format!("command = {}\n", quote(c)));
                }
            }
            Tree::Split { dir, .. } => {
                out.push_str(&format!("split = {}\n", quote(dir_name(*dir))));
                out.push_str("panes = ");
                w.panes(&mut out, t.tree, *dir, common.as_deref(), focus, 0);
                out.push('\n');
            }
        }
    }
    out
}

struct Writer<'a> {
    panes: &'a HashMap<PaneId, SavePane>,
    opts: &'a SaveOptions<'a>,
}

impl Writer<'_> {
    fn pane(&self, p: PaneId) -> SavePane {
        self.panes.get(&p).cloned().unwrap_or_default()
    }

    fn cwd(&self, p: PaneId) -> Option<String> {
        let d = self.pane(p).cwd?;
        Some(show_path(
            Path::new(&d),
            self.opts.relative_to,
            self.opts.home,
        ))
    }

    /// The `panes = [...]` list of a split in `dir`, flattening splits in
    /// the same direction into it.
    fn panes(
        &self,
        out: &mut String,
        tree: &Tree,
        dir: Dir,
        tab_cwd: Option<&str>,
        focus: Option<PaneId>,
        depth: usize,
    ) {
        let items = flatten(tree, dir, 1.0);
        let sizes = percents(&items.iter().map(|(_, s)| *s).collect::<Vec<_>>());
        let pad = "  ".repeat(depth + 1);
        out.push_str("[\n");
        for (k, (node, _)) in items.iter().enumerate() {
            let mut keys: Vec<String> = Vec::new();
            match node {
                Tree::Leaf { pane } => {
                    let cwd = self.cwd(*pane);
                    // "." is where relative paths start anyway.
                    let implied =
                        |c: &str| tab_cwd.is_none() && c == "." && self.opts.relative_to.is_some();
                    if let Some(c) = cwd
                        .as_deref()
                        .filter(|c| Some(*c) != tab_cwd && !implied(c))
                    {
                        keys.push(format!("cwd = {}", quote(c)));
                    }
                    if let Some(c) = &self.pane(*pane).command {
                        keys.push(format!("command = {}", quote(c)));
                    }
                    if let Some(s) = &sizes {
                        keys.push(format!("size = {}", s[k]));
                    }
                    if focus == Some(*pane) {
                        keys.push("focus = true".into());
                    }
                    out.push_str(&format!("{pad}{},\n", inline(&keys)));
                }
                Tree::Split { dir: d, .. } => {
                    keys.push(format!("split = {}", quote(dir_name(*d))));
                    if let Some(s) = &sizes {
                        keys.push(format!("size = {}", s[k]));
                    }
                    out.push_str(&format!("{pad}{{ {}, panes = ", keys.join(", ")));
                    self.panes(out, node, *d, tab_cwd, focus, depth + 1);
                    out.push_str(" },\n");
                }
            }
        }
        out.push_str(&"  ".repeat(depth));
        out.push(']');
    }
}

fn inline(keys: &[String]) -> String {
    if keys.is_empty() {
        "{}".into()
    } else {
        format!("{{ {} }}", keys.join(", "))
    }
}

fn dir_name(d: Dir) -> &'static str {
    match d {
        Dir::Row => "right",
        Dir::Column => "down",
    }
}

/// The parts of a split in `dir`, splits in the same direction opened up
/// into it, each with its share of the whole.
fn flatten(tree: &Tree, dir: Dir, share: f64) -> Vec<(&Tree, f64)> {
    match tree {
        Tree::Split {
            dir: d,
            ratio,
            a,
            b,
            ..
        } if *d == dir => {
            let mut v = flatten(a, dir, share * ratio);
            v.extend(flatten(b, dir, share * (1.0 - ratio)));
            v
        }
        _ => vec![(tree, share)],
    }
}

/// Whole percents for `shares` (adding up to 100, each at least the
/// smallest size allowed), or `None` when they're all equal anyway.
fn percents(shares: &[f64]) -> Option<Vec<i64>> {
    let total: f64 = shares.iter().sum();
    let even = 100.0 / shares.len() as f64;
    if shares
        .iter()
        .all(|s| (s / total * 100.0 - even).abs() < 0.5)
    {
        return None;
    }
    let mut v: Vec<i64> = shares
        .iter()
        .map(|s| ((s / total * 100.0).round() as i64).clamp(MIN_SIZE as i64, MAX_SIZE as i64))
        .collect();
    let diff = 100 - v.iter().sum::<i64>();
    let biggest = (0..v.len()).max_by_key(|&i| v[i]).unwrap_or(0);
    v[biggest] += diff;
    Some(v)
}

/// A directory as a workspace file writes it.
fn show_path(p: &Path, relative_to: Option<&Path>, home: Option<&Path>) -> String {
    let slashes = |p: &Path| {
        p.components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/")
    };
    if let Some(rest) = relative_to.and_then(|r| p.strip_prefix(r).ok()) {
        return if rest.as_os_str().is_empty() {
            ".".into()
        } else {
            slashes(rest)
        };
    }
    if let Some(rest) = home.and_then(|h| p.strip_prefix(h).ok()) {
        return if rest.as_os_str().is_empty() {
            "~".into()
        } else {
            format!("~/{}", slashes(rest))
        };
    }
    p.to_string_lossy().into_owned()
}

/// A TOML basic string.
pub(super) fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c if c.is_control() => out.push_str(&format!("\\u{:04X}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
