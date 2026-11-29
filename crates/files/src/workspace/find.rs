//! Where workspace files are found: the built-in ones, the user's, a
//! project's.

use std::path::{Path, PathBuf};

use proto::layout::Workspace;
use serde::Serialize;

use super::*;

/// The workspaces Kibann comes with, by name.
pub const BUILTINS: &[(&str, &str)] = &[
    ("system", include_str!("../../../../workspaces/system.toml")),
    ("ports", include_str!("../../../../workspaces/ports.toml")),
    ("agents", include_str!("../../../../workspaces/agents.toml")),
    (
        "agents-4",
        include_str!("../../../../workspaces/agents-4.toml"),
    ),
    ("review", include_str!("../../../../workspaces/review.toml")),
];

/// A project's workspace, inside the project.
pub const PROJECT_FILE: &str = ".kibann/workspace.toml";

/// Where a workspace came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ts_rs::TS)]
#[serde(rename_all = "lowercase")]
#[ts(export, rename = "WorkspaceOrigin")]
pub enum Origin {
    /// Comes with Kibann.
    Builtin,
    /// In the user's workspaces folder.
    User,
    /// A project's `.kibann/workspace.toml`.
    Project,
    /// Any other file, named by its path.
    File,
}

/// A workspace file, read.
#[derive(Debug, Clone)]
pub struct Found {
    pub name: String,
    pub origin: Origin,
    /// `None` for a built-in one.
    pub path: Option<PathBuf>,
    pub text: String,
}

fn builtin(name: &str) -> Option<&'static str> {
    BUILTINS.iter().find(|(n, _)| *n == name).map(|(_, t)| *t)
}

/// Whether `arg` names a file rather than a workspace.
fn is_path(arg: &str) -> bool {
    arg.contains('/') || arg.contains('\\') || arg.ends_with(".toml")
}

/// The project's workspace for `cwd`: `.kibann/workspace.toml` there or in a
/// directory above, up to the repository's root (or home, outside one).
pub fn project_workspace(cwd: &Path) -> Option<PathBuf> {
    let home = sys::paths::home_dir();
    for dir in cwd.ancestors() {
        let f = dir.join(PROJECT_FILE);
        if f.is_file() {
            return Some(f);
        }
        if dir.join(".git").exists() || home.as_deref() == Some(dir) {
            return None;
        }
    }
    None
}

/// The workspace `arg` names, read: a path, a name (the user's workspaces first,
/// then the built-in ones), or with no `arg` the project's.
pub fn find(arg: Option<&str>, cwd: &Path) -> Result<Found, String> {
    let read = |path: PathBuf, name: String, origin: Origin| {
        std::fs::read_to_string(&path)
            .map(|text| Found {
                name,
                origin,
                path: Some(path.clone()),
                text,
            })
            .map_err(|e| format!("can't read {}: {e}", path.display()))
    };
    match arg {
        None => {
            let path = project_workspace(cwd).ok_or_else(|| {
                format!(
                    "no {PROJECT_FILE} in {} or above it; name a workspace instead (kibann workspace list)",
                    cwd.display()
                )
            })?;
            let name = project_name(&path);
            read(path, name, Origin::Project)
        }
        Some(a) if is_path(a) => {
            let path = resolve_path(a, cwd, sys::paths::home_dir().as_deref())
                .unwrap_or_else(|| cwd.join(a));
            let origin = if path.ends_with(PROJECT_FILE) {
                Origin::Project
            } else if sys::paths::workspaces_dir().is_some_and(|d| path.parent() == Some(&*d)) {
                Origin::User
            } else {
                Origin::File
            };
            let name = if origin == Origin::Project {
                project_name(&path)
            } else {
                stem(&path)
            };
            read(path, name, origin)
        }
        Some(name) => {
            if let Some(dir) = sys::paths::workspaces_dir() {
                let path = dir.join(format!("{name}.toml"));
                if path.is_file() {
                    return read(path, name.to_owned(), Origin::User);
                }
            }
            match builtin(name) {
                Some(text) => Ok(Found {
                    name: name.to_owned(),
                    origin: Origin::Builtin,
                    path: None,
                    text: text.to_owned(),
                }),
                None => Err(format!(
                    "no workspace named {name} (kibann workspace list shows them)"
                )),
            }
        }
    }
}

fn stem(p: &Path) -> String {
    p.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// A project's workspace is named after the project's directory.
fn project_name(path: &Path) -> String {
    path.parent()
        .and_then(Path::parent)
        .map(stem)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "project".into())
}

/// Read `f`'s workspace as opened from `cwd`.
pub fn parse(f: &Found, cwd: &Path) -> Result<Workspace, Problems> {
    let home = sys::paths::home_dir();
    let mut t = parse_text(&Source {
        text: &f.text,
        file: f.path.as_deref(),
        opened_from: cwd,
        home: home.as_deref(),
    })?;
    if t.name.is_none() || f.origin == Origin::Project {
        t.name = Some(f.name.clone());
    }
    Ok(t)
}

/// A workspace `kibann workspace list` shows.
#[derive(Debug, Clone, Serialize, ts_rs::TS)]
#[ts(export, rename = "WorkspaceEntry")]
pub struct Listed {
    pub name: String,
    pub origin: Origin,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional, type = "string")]
    pub path: Option<PathBuf>,
    /// The first comment line of the file, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub about: Option<String>,
}

fn about(text: &str) -> Option<String> {
    let mut lines = Vec::new();
    for l in text.lines() {
        match l.trim().strip_prefix('#') {
            Some(c) => lines.push(c.trim().to_owned()),
            None => break,
        }
    }
    let joined = lines.join(" ");
    // The first sentence is enough for a list.
    let first = match joined.find(". ") {
        Some(i) => &joined[..=i],
        None => &joined,
    };
    (!first.is_empty()).then(|| first.trim_end_matches(':').to_owned())
}

/// Every workspace there is for `cwd`: the project's first, then the user's,
/// then the built-in ones the user's don't replace.
pub fn list(cwd: &Path) -> Vec<Listed> {
    let mut out = Vec::new();
    if let Some(p) = project_workspace(cwd) {
        let text = std::fs::read_to_string(&p).unwrap_or_default();
        out.push(Listed {
            name: project_name(&p),
            origin: Origin::Project,
            about: about(&text),
            path: Some(p),
        });
    }
    let mut mine = Vec::new();
    if let Some(dir) = sys::paths::workspaces_dir()
        && let Ok(rd) = std::fs::read_dir(dir)
    {
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().is_some_and(|x| x == "toml") && p.is_file() {
                let text = std::fs::read_to_string(&p).unwrap_or_default();
                mine.push(Listed {
                    name: stem(&p),
                    origin: Origin::User,
                    about: about(&text),
                    path: Some(p),
                });
            }
        }
    }
    mine.sort_by(|a, b| a.name.cmp(&b.name));
    for (name, text) in BUILTINS {
        if !mine.iter().any(|m| m.name == *name) {
            mine.push(Listed {
                name: (*name).to_owned(),
                origin: Origin::Builtin,
                path: None,
                about: about(text),
            });
        }
    }
    out.extend(mine);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_builtin_workspaces_open() {
        let here = std::env::temp_dir().canonicalize().unwrap();
        for (name, text) in BUILTINS {
            let f = Found {
                name: (*name).into(),
                origin: Origin::Builtin,
                path: None,
                text: (*text).into(),
            };
            let t = parse(&f, &here).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(t.name.as_deref(), Some(*name));
            assert!(about(text).is_some(), "{name} has no description");
            assert!(!needs_asking(&f, &t));
        }
    }

    /// The ```toml blocks of a Markdown file.
    fn toml_blocks(md: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut cur: Option<String> = None;
        for line in md.lines() {
            match (&mut cur, line.trim_start()) {
                (None, l) if l.starts_with("```toml") => cur = Some(String::new()),
                (Some(_), l) if l.starts_with("```") => out.push(cur.take().unwrap()),
                (Some(b), _) => {
                    b.push_str(line);
                    b.push('\n');
                }
                _ => {}
            }
        }
        out
    }

    /// Every example in the docs is a workspace that opens (but for the
    /// folders it names, which aren't here).
    #[test]
    fn the_docs_examples_are_workspaces() {
        let here = std::env::temp_dir().canonicalize().unwrap();
        let docs = [
            (
                "SKILL.md",
                include_str!("../../../../skills/kibann-workspaces/SKILL.md"),
            ),
            ("README.md", include_str!("../../../../README.md")),
        ];
        let mut seen = 0;
        for (file, md) in docs {
            for block in toml_blocks(md) {
                if !block.contains("[[tab]]") {
                    continue;
                }
                seen += 1;
                let r = parse_text(&Source {
                    text: &block,
                    file: None,
                    opened_from: &here,
                    home: Some(&here),
                });
                if let Err(p) = r {
                    let real: Vec<_> =
                        p.0.iter()
                            .filter(|p| !p.message.starts_with("no directory"))
                            .collect();
                    assert!(real.is_empty(), "{file}: {real:?}\n{block}");
                }
            }
        }
        assert!(seen >= 3, "found only {seen} examples");
    }

    #[test]
    fn descriptions_are_the_first_sentence() {
        assert_eq!(
            about("# Two agents. And more\n# here.\nname = \"x\"").as_deref(),
            Some("Two agents.")
        );
        assert_eq!(about("name = \"x\"\n# late"), None);
    }

    #[test]
    fn a_projects_workspace_is_found_above_but_not_past_the_repo() {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("kibann-workspaces-{}", std::process::id()));
        let repo = root.join("repo");
        std::fs::create_dir_all(repo.join(".git")).unwrap();
        std::fs::create_dir_all(repo.join("src/deep")).unwrap();
        std::fs::create_dir_all(root.join(".kibann")).unwrap();
        std::fs::write(root.join(PROJECT_FILE), "[[tab]]\n").unwrap();
        // Above the repo: not this project's.
        assert_eq!(project_workspace(&repo.join("src/deep")), None);
        std::fs::create_dir_all(repo.join(".kibann")).unwrap();
        std::fs::write(repo.join(PROJECT_FILE), "[[tab]]\ncommand = \"make\"\n").unwrap();
        let f = find(None, &repo.join("src/deep")).unwrap();
        assert_eq!(f.path, Some(repo.join(PROJECT_FILE)));
        assert_eq!(f.name, "repo");
        assert_eq!(f.origin, Origin::Project);
        let t = parse(&f, &repo.join("src/deep")).unwrap();
        assert_eq!(t.name.as_deref(), Some("repo"));
        assert_eq!(list(&repo)[0].name, "repo");

        // Trust: asked until agreed to, and again after a change.
        let store = root.join("trusted.json");
        assert!(needs_asking_in(&f, &t, Some(&store)));
        crate::trust::agree_file(&store, f.path.as_ref().unwrap(), &t).unwrap();
        assert!(!needs_asking_in(&f, &t, Some(&store)));
        // A change that leaves the commands alone doesn't ask again.
        let retitled = Found {
            text: format!("# a comment\n{}", f.text),
            ..f.clone()
        };
        let t1 = parse(&retitled, &repo.join("src/deep")).unwrap();
        assert!(!needs_asking_in(&retitled, &t1, Some(&store)));
        let changed = Found {
            text: "[[tab]]\ncommand = \"rm -rf ~\"\n".into(),
            ..f.clone()
        };
        let t2 = parse(&changed, &repo).unwrap();
        assert!(needs_asking_in(&changed, &t2, Some(&store)));
        // A workspace with no commands never asks.
        let quiet = Found {
            text: "[[tab]]\n".into(),
            ..f
        };
        let t3 = parse(&quiet, &repo).unwrap();
        assert!(!needs_asking_in(&quiet, &t3, Some(&store)));
        std::fs::remove_dir_all(&root).unwrap();
    }
}
