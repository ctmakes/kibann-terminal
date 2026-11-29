//! Reading a workspace file: [`parse_text`] turns one into a [`Workspace`]
//! (directories made absolute and checked, commands picked for this system,
//! splits of N panes turned into binary ones).

use std::collections::HashMap;
use std::fmt;
use std::ops::Range;
use std::path::{Component, Path, PathBuf};

use proto::layout::{Dir, Run, Workspace, WorkspaceTab, WorkspaceTree};
use serde::Deserialize;
use toml::Spanned;

pub(crate) const MAX_TABS: usize = 16;
pub(crate) const MAX_PANES: usize = 32;
/// A pane's share of its split, in percent.
pub(super) const MIN_SIZE: f64 = 5.0;
pub(super) const MAX_SIZE: f64 = 95.0;

/// Something wrong with a workspace file, at a line and column (both from 1).
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Problem {
    pub line: usize,
    pub col: usize,
    pub message: String,
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}: {}", self.line, self.col, self.message)
    }
}

/// Every problem found, in file order.
#[derive(Debug, Clone, PartialEq)]
pub struct Problems(pub Vec<Problem>);

impl fmt::Display for Problems {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, p) in self.0.iter().enumerate() {
            if i > 0 {
                writeln!(f)?;
            }
            write!(f, "{p}")?;
        }
        Ok(())
    }
}

impl std::error::Error for Problems {}

/// A workspace file's text and where it's being opened.
pub struct Source<'a> {
    pub text: &'a str,
    /// The file, if it is one (a built-in layout isn't). Relative paths in
    /// it start from its directory.
    pub file: Option<&'a Path>,
    /// Where it's opened from: the CLI's directory, or the focused pane's.
    /// Absolute.
    pub opened_from: &'a Path,
    /// For `~`.
    pub home: Option<&'a Path>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Doc {
    name: Option<String>,
    root: Option<Spanned<String>>,
    #[serde(default, rename = "tab")]
    tabs: Vec<Spanned<Node>>,
}

/// A tab, a split or a pane: which one depends on the keys given.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Node {
    title: Option<Spanned<String>>,
    focus: Option<Spanned<bool>>,
    cwd: Option<Spanned<String>>,
    command: Option<Spanned<toml::Value>>,
    exec: Option<Spanned<Vec<String>>>,
    missing: Option<Spanned<String>>,
    split: Option<Spanned<SplitDir>>,
    panes: Option<Spanned<Vec<Spanned<Node>>>>,
    size: Option<Spanned<f64>>,
}

#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum SplitDir {
    Right,
    Down,
}

/// The systems `command` can be given for, by table key.
const SYSTEMS: [&str; 4] = ["macos", "linux", "windows", "default"];

fn this_system() -> &'static str {
    if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "linux") {
        "linux"
    } else {
        "default"
    }
}

/// The commands to try on this system, from a `command` value: a string,
/// a list to try in order, or a table of either by system. `Ok(None)` when
/// the table gives none for this system. Every entry is checked, not only
/// this system's, so a mistake shows wherever the file is opened.
fn commands_for_this_system(v: &toml::Value) -> Result<Option<Vec<String>>, String> {
    fn choices(v: &toml::Value) -> Result<Vec<String>, String> {
        let list = match v {
            toml::Value::String(s) => vec![s.clone()],
            toml::Value::Array(a) => a
                .iter()
                .map(|x| x.as_str().map(str::to_owned))
                .collect::<Option<Vec<_>>>()
                .ok_or("each command in the list is a string")?,
            _ => {
                return Err(
                    "`command` is a string, a list of them to try in order, or a table of them by system (macos, linux, windows, default)".into(),
                )
            }
        };
        if list.is_empty() {
            return Err("the list of commands is empty".into());
        }
        if list.iter().any(|c| c.trim().is_empty()) {
            return Err("a command is empty".into());
        }
        Ok(list)
    }
    let toml::Value::Table(t) = v else {
        return choices(v).map(Some);
    };
    let mut found = HashMap::new();
    for (k, c) in t {
        if !SYSTEMS.contains(&k.as_str()) {
            return Err(format!(
                "no system `{k}` (use macos, linux, windows or default)"
            ));
        }
        found.insert(k.as_str(), choices(c)?);
    }
    Ok(found
        .remove(this_system())
        .or_else(|| found.remove("default")))
}

/// Line and column (from 1, the column in characters) of byte `at`.
fn position(text: &str, at: usize) -> (usize, usize) {
    let at = at.min(text.len());
    let before = &text[..at];
    let line = before.matches('\n').count() + 1;
    let start = before.rfind('\n').map_or(0, |i| i + 1);
    (line, before[start..].chars().count() + 1)
}

struct Ctx<'a> {
    text: &'a str,
    home: Option<&'a Path>,
    problems: Vec<Problem>,
    panes: usize,
}

impl Ctx<'_> {
    fn problem(&mut self, span: Range<usize>, message: impl Into<String>) {
        let (line, col) = position(self.text, span.start);
        self.problems.push(Problem {
            line,
            col,
            message: message.into(),
        });
    }

    /// `raw` made absolute against `base`; a problem (and `None`) when it
    /// uses `~` and there's no home.
    fn path(&mut self, raw: &Spanned<String>, base: &Path) -> Option<PathBuf> {
        match resolve_path(raw.get_ref(), base, self.home) {
            Some(p) => Some(p),
            None => {
                self.problem(raw.span(), "`~` needs a home directory, and there is none");
                None
            }
        }
    }

    /// Build a tab's tree. `focus` collects the index of the leaf asking for
    /// focus, by reading order.
    fn node(
        &mut self,
        node: &Spanned<Node>,
        parent_cwd: &Path,
        top: bool,
        leaves: &mut usize,
        focus: &mut Option<(usize, Range<usize>)>,
    ) -> WorkspaceTree {
        let n = node.get_ref();
        if !top && let Some(t) = &n.title {
            self.problem(t.span(), "`title` is for tabs, not panes");
        }
        let cwd = match &n.cwd {
            Some(raw) => self
                .path(raw, parent_cwd)
                .unwrap_or_else(|| parent_cwd.to_path_buf()),
            None => parent_cwd.to_path_buf(),
        };
        if n.split.is_some() || n.panes.is_some() {
            self.split(node, &cwd, top, leaves, focus)
        } else {
            self.leaf(node, cwd, top, leaves, focus)
        }
    }

    fn split(
        &mut self,
        node: &Spanned<Node>,
        cwd: &Path,
        top: bool,
        leaves: &mut usize,
        focus: &mut Option<(usize, Range<usize>)>,
    ) -> WorkspaceTree {
        let n = node.get_ref();
        for (key, span) in [
            ("command", n.command.as_ref().map(Spanned::span)),
            ("exec", n.exec.as_ref().map(Spanned::span)),
            ("missing", n.missing.as_ref().map(Spanned::span)),
        ] {
            if let Some(span) = span {
                self.problem(
                    span,
                    format!("a split has no `{key}`: give it to one of its panes"),
                );
            }
        }
        if !top && let Some(f) = &n.focus {
            self.problem(f.span(), "`focus` is for a pane or a tab, not a split");
        }
        let dir = match &n.split {
            Some(d) => match d.get_ref() {
                SplitDir::Right => Dir::Row,
                SplitDir::Down => Dir::Column,
            },
            None => {
                self.problem(
                    node.span(),
                    "`panes` needs `split = \"right\"` (side by side) or `split = \"down\"` (stacked)",
                );
                Dir::Row
            }
        };
        let empty = Vec::new();
        let (panes, panes_span) = match &n.panes {
            Some(p) => (p.get_ref(), p.span()),
            None => {
                self.problem(node.span(), "`split` needs `panes`, two or more of them");
                (&empty, node.span())
            }
        };
        if panes.len() == 1 {
            self.problem(panes_span.clone(), "a split needs two or more panes");
        }
        if panes.is_empty() {
            // Stand-in, so the tab still has a tree; the problem is reported.
            return self.leaf(node, cwd.to_path_buf(), true, leaves, focus);
        }
        let shares = self.shares(panes, panes_span);
        let kids: Vec<WorkspaceTree> = panes
            .iter()
            .map(|p| self.node(p, cwd, false, leaves, focus))
            .collect();
        chain(dir, kids, &shares)
    }

    fn leaf(
        &mut self,
        node: &Spanned<Node>,
        cwd: PathBuf,
        top: bool,
        leaves: &mut usize,
        focus: &mut Option<(usize, Range<usize>)>,
    ) -> WorkspaceTree {
        let n = node.get_ref();
        let index = *leaves;
        *leaves += 1;
        self.panes += 1;
        if !top && let Some(f) = n.focus.as_ref().filter(|f| *f.get_ref()) {
            if focus.is_some() {
                self.problem(f.span(), "only one pane in a tab can have `focus = true`");
            } else {
                *focus = Some((index, f.span()));
            }
        }
        if let (Some(_), Some(e)) = (&n.command, &n.exec) {
            self.problem(
                e.span(),
                "give `command` (typed into the shell) or `exec` (run instead of it), not both",
            );
        }
        if let (Some(m), None) = (&n.missing, &n.command) {
            self.problem(
                m.span(),
                "`missing` goes with `command`: it's shown when none of its commands is installed",
            );
        }
        let missing = n.missing.as_ref().map(|m| m.get_ref().clone());
        let run = if let Some(c) = &n.command {
            let span = c.span();
            match commands_for_this_system(c.get_ref()) {
                Err(m) => {
                    self.problem(span, m);
                    None
                }
                Ok(Some(v)) => Some(Run::Type {
                    commands: v,
                    missing,
                }),
                // None for this system: a plain shell, with the note if any.
                Ok(None) => missing.map(|m| Run::Type {
                    commands: Vec::new(),
                    missing: Some(m),
                }),
            }
        } else if let Some(e) = &n.exec {
            let argv = e.get_ref().clone();
            if argv.first().is_none_or(|a| a.trim().is_empty()) {
                self.problem(
                    e.span(),
                    "`exec` needs the program first: exec = [\"htop\"]",
                );
            }
            Some(Run::Exec { argv })
        } else {
            None
        };
        if !cwd.is_dir() {
            let span = n.cwd.as_ref().map_or(node.span(), Spanned::span);
            self.problem(span, format!("no directory {}", cwd.display()));
        }
        WorkspaceTree::Leaf {
            cwd: cwd.to_string_lossy().into_owned(),
            run,
        }
    }

    /// Each pane's share of the split (adding up to 1), from the sizes
    /// given; panes without one share what's left equally.
    fn shares(&mut self, panes: &[Spanned<Node>], span: Range<usize>) -> Vec<f64> {
        let mut given = 0.0;
        let mut open = 0usize;
        let mut ok = true;
        for p in panes {
            match &p.get_ref().size {
                Some(s) => {
                    let v = *s.get_ref();
                    if !(MIN_SIZE..=MAX_SIZE).contains(&v) {
                        self.problem(
                            s.span(),
                            format!("`size` is a percent from {MIN_SIZE} to {MAX_SIZE}, not {v}"),
                        );
                        ok = false;
                    }
                    given += v;
                }
                None => open += 1,
            }
        }
        if ok {
            if given > 100.5 || (open > 0 && given >= 100.0) {
                self.problem(span, format!("the sizes add up to {given}, more than 100"));
                ok = false;
            } else if open == 0 && (given - 100.0).abs() > 0.5 {
                self.problem(span, format!("the sizes add up to {given}, not 100"));
                ok = false;
            } else if open > 0 && (100.0 - given) / (open as f64) < MIN_SIZE {
                self.problem(
                    span,
                    format!(
                        "the sizes leave {}% for {open} pane(s); each needs at least {MIN_SIZE}%",
                        100.0 - given
                    ),
                );
                ok = false;
            }
        }
        if !ok {
            return vec![1.0 / panes.len() as f64; panes.len()];
        }
        let rest = if open > 0 {
            (100.0 - given) / open as f64
        } else {
            0.0
        };
        let raw: Vec<f64> = panes
            .iter()
            .map(|p| p.get_ref().size.as_ref().map_or(rest, |s| *s.get_ref()))
            .collect();
        let total: f64 = raw.iter().sum();
        raw.iter().map(|v| v / total).collect()
    }
}

/// Panes side by side (or stacked) with the given shares, as nested
/// binary splits: the first pane against the rest, and so on.
fn chain(dir: Dir, mut kids: Vec<WorkspaceTree>, shares: &[f64]) -> WorkspaceTree {
    if kids.len() == 1 {
        return kids.pop().unwrap();
    }
    let total: f64 = shares.iter().sum();
    let first = kids.remove(0);
    WorkspaceTree::Split {
        dir,
        ratio: shares[0] / total,
        a: Box::new(first),
        b: Box::new(chain(dir, kids, &shares[1..])),
    }
}

/// `raw` made absolute: `~` is home, a relative path starts at `base`.
/// `.` and `..` are taken out. `None` for `~` without a home.
pub fn resolve_path(raw: &str, base: &Path, home: Option<&Path>) -> Option<PathBuf> {
    let p = if raw == "~" {
        home?.to_path_buf()
    } else if let Some(rest) = sys::paths::under_home(raw) {
        home?.join(rest)
    } else if Path::new(raw).is_absolute() {
        PathBuf::from(raw)
    } else {
        base.join(raw)
    };
    Some(normalize(&p))
}

pub(super) fn normalize(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(out.components().next_back(), Some(Component::Normal(_))) {
                    out.pop();
                } else if !out.has_root() {
                    out.push("..");
                }
            }
            c => out.push(c.as_os_str()),
        }
    }
    out
}

/// Where relative paths start when the file has no `root`: the directory
/// holding `.kibann/` for a project's file, else where it's opened from.
fn default_root(file_dir: Option<&Path>, opened_from: &Path) -> PathBuf {
    match file_dir {
        Some(d) if d.file_name().is_some_and(|n| n == ".kibann") => {
            d.parent().unwrap_or(d).to_path_buf()
        }
        _ => opened_from.to_path_buf(),
    }
}

/// Read a workspace file: every problem in it, or the workspace to open.
pub fn parse_text(src: &Source<'_>) -> Result<Workspace, Problems> {
    let doc: Doc = match toml::from_str(src.text) {
        Ok(d) => d,
        Err(e) => {
            let (line, col) = position(src.text, e.span().map_or(0, |s| s.start));
            return Err(Problems(vec![Problem {
                line,
                col,
                message: e.message().trim().to_owned(),
            }]));
        }
    };
    let mut cx = Ctx {
        text: src.text,
        home: src.home,
        problems: Vec::new(),
        panes: 0,
    };
    let file = src.file.map(|f| src.opened_from.join(f));
    let file_dir = file.as_deref().and_then(Path::parent);
    let root = match &doc.root {
        Some(r) => cx
            .path(r, file_dir.unwrap_or(src.opened_from))
            .unwrap_or_else(|| src.opened_from.to_path_buf()),
        None => default_root(file_dir, src.opened_from),
    };
    if doc.tabs.is_empty() {
        cx.problem(0..0, "a layout needs at least one [[tab]]");
    }
    if let Some(t) = doc.tabs.get(MAX_TABS) {
        cx.problem(
            t.span(),
            format!("a layout can have at most {MAX_TABS} tabs"),
        );
    }
    let mut tabs = Vec::new();
    let mut active: Option<(usize, Range<usize>)> = None;
    for (i, t) in doc.tabs.iter().take(MAX_TABS).enumerate() {
        let n = t.get_ref();
        if let Some(s) = &n.size {
            cx.problem(s.span(), "`size` is for panes in a split, not tabs");
        }
        if let Some(f) = n.focus.as_ref().filter(|f| *f.get_ref()) {
            if active.is_some() {
                cx.problem(f.span(), "only one tab can have `focus = true`");
            } else {
                active = Some((i, f.span()));
            }
        }
        let mut leaves = 0;
        let mut focus = None;
        let tree = cx.node(t, &root, true, &mut leaves, &mut focus);
        tabs.push(WorkspaceTab {
            title: n.title.as_ref().map(|t| t.get_ref().clone()),
            tree,
            focused: focus.map_or(0, |(i, _)| i as u32),
        });
    }
    if cx.panes > MAX_PANES {
        cx.problem(
            0..0,
            format!(
                "a layout can have at most {MAX_PANES} panes, and this one has {}",
                cx.panes
            ),
        );
    }
    if !cx.problems.is_empty() {
        let mut p = cx.problems;
        p.sort_by_key(|p| (p.line, p.col));
        return Err(Problems(p));
    }
    let name = doc.name.or_else(|| {
        file.as_deref()
            .and_then(Path::file_stem)
            .map(|s| s.to_string_lossy().into_owned())
    });
    Ok(Workspace {
        name,
        tabs,
        active: active.map_or(0, |(i, _)| i as u32),
    })
}
