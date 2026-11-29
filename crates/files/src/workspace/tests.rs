//! The file format: reading, writing, and both ways round.

use std::collections::HashMap;

use proto::layout::{Dir, PaneId, Run, Tree, Workspace, WorkspaceTree};

use super::*;
use std::path::{Path, PathBuf};

/// A scratch directory with `subdirs` in it, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(subdirs: &[&str]) -> Self {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let root =
            std::env::temp_dir().join(format!("kibann-workspace-{}-{n}", std::process::id()));
        for d in subdirs {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        std::fs::create_dir_all(&root).unwrap();
        // Canonical, so comparisons don't trip on /var -> /private/var.
        Self(root.canonicalize().unwrap())
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn parse_in(dir: &Path, text: &str) -> Result<Workspace, Problems> {
    parse_text(&Source {
        text,
        file: None,
        opened_from: dir,
        home: Some(dir),
    })
}

fn messages(r: Result<Workspace, Problems>) -> Vec<String> {
    r.unwrap_err()
        .0
        .into_iter()
        .map(|p| p.to_string())
        .collect()
}

fn cwd_of(t: &WorkspaceTree) -> &str {
    match t {
        WorkspaceTree::Leaf { cwd, .. } => cwd,
        _ => panic!("not a leaf"),
    }
}

const PLAN_EXAMPLE: &str = r#"
name = "myapp"
root = "."

[[tab]]
title = "agents"
split = "right"
panes = [
  { command = "claude", size = 60, focus = true },
  { split = "down", panes = [
      { command = "npm run dev" },
      { cwd = "docs" },
  ] },
]

[[tab]]
title = "git"
command = "lazygit"
"#;

#[test]
fn the_plans_example_opens() {
    let s = Scratch::new(&["docs"]);
    let t = parse_in(&s.0, PLAN_EXAMPLE).unwrap();
    assert_eq!(t.name.as_deref(), Some("myapp"));
    assert_eq!(t.tabs.len(), 2);
    assert_eq!(t.active, 0);
    let agents = &t.tabs[0];
    assert_eq!(agents.title.as_deref(), Some("agents"));
    assert_eq!(agents.focused, 0);
    let WorkspaceTree::Split { dir, ratio, a, b } = &agents.tree else {
        panic!()
    };
    assert_eq!(*dir, Dir::Row);
    assert!((ratio - 0.6).abs() < 1e-9);
    assert_eq!(
        **a,
        WorkspaceTree::Leaf {
            cwd: s.0.to_string_lossy().into_owned(),
            run: Some(Run::Type {
                commands: vec!["claude".into()],
                missing: None
            }),
        }
    );
    let WorkspaceTree::Split {
        dir,
        ratio,
        b: docs,
        ..
    } = &**b
    else {
        panic!()
    };
    assert_eq!(*dir, Dir::Column);
    assert!((ratio - 0.5).abs() < 1e-9);
    assert_eq!(cwd_of(docs), s.0.join("docs").to_string_lossy());
    assert_eq!(
        t.tabs[1].tree,
        WorkspaceTree::Leaf {
            cwd: s.0.to_string_lossy().into_owned(),
            run: Some(Run::Type {
                commands: vec!["lazygit".into()],
                missing: None
            }),
        }
    );
}

#[test]
fn panes_without_a_size_share_the_rest() {
    let s = Scratch::new(&[]);
    let t = parse_in(
        &s.0,
        r#"
[[tab]]
split = "right"
panes = [{ size = 40 }, {}, {}]
"#,
    )
    .unwrap();
    let WorkspaceTree::Split { ratio, b, .. } = &t.tabs[0].tree else {
        panic!()
    };
    assert!((ratio - 0.4).abs() < 1e-9);
    let WorkspaceTree::Split { ratio, .. } = &**b else {
        panic!()
    };
    assert!((ratio - 0.5).abs() < 1e-9);
    assert_eq!(t.tabs[0].tree.leaves().len(), 3);
}

#[test]
fn tables_of_panes_work_too() {
    let s = Scratch::new(&[]);
    let t = parse_in(
        &s.0,
        r#"
[[tab]]
split = "down"

[[tab.panes]]
command = "htop"

[[tab.panes]]
exec = ["top", "-o", "cpu"]
focus = true
"#,
    )
    .unwrap();
    assert_eq!(t.tabs[0].focused, 1);
    let leaves = t.tabs[0].tree.leaves();
    assert!(matches!(
        leaves[1],
        WorkspaceTree::Leaf { run: Some(Run::Exec { argv }), .. } if argv[0] == "top"
    ));
}

#[test]
fn relative_cwds_start_at_the_parent() {
    let s = Scratch::new(&["web/src", "web/test"]);
    let t = parse_in(
        &s.0,
        r#"
[[tab]]
cwd = "web"
split = "right"
panes = [{ cwd = "src" }, { cwd = "./test/../test" }, { cwd = "~" }]
"#,
    )
    .unwrap();
    let leaves = t.tabs[0].tree.leaves();
    assert_eq!(cwd_of(leaves[0]), s.0.join("web/src").to_string_lossy());
    assert_eq!(cwd_of(leaves[1]), s.0.join("web/test").to_string_lossy());
    assert_eq!(cwd_of(leaves[2]), s.0.to_string_lossy());
}

#[test]
fn a_projects_file_opens_in_the_project() {
    let s = Scratch::new(&[".kibann", "elsewhere"]);
    let file = s.0.join(".kibann/workspace.toml");
    let t = parse_text(&Source {
        text: "[[tab]]\n",
        file: Some(&file),
        opened_from: &s.0.join("elsewhere"),
        home: None,
    })
    .unwrap();
    assert_eq!(cwd_of(&t.tabs[0].tree), s.0.to_string_lossy());
    assert_eq!(t.name.as_deref(), Some("workspace"));
}

#[test]
fn root_is_relative_to_the_file() {
    let s = Scratch::new(&["workspaces", "proj", "here"]);
    let file = s.0.join("workspaces/x.toml");
    let t = parse_text(&Source {
        text: "root = \"../proj\"\n[[tab]]\n",
        file: Some(&file),
        opened_from: &s.0.join("here"),
        home: None,
    })
    .unwrap();
    assert_eq!(cwd_of(&t.tabs[0].tree), s.0.join("proj").to_string_lossy());

    // Without a root, a file outside .kibann opens where it's opened.
    let t = parse_text(&Source {
        text: "[[tab]]\n",
        file: Some(&file),
        opened_from: &s.0.join("here"),
        home: None,
    })
    .unwrap();
    assert_eq!(cwd_of(&t.tabs[0].tree), s.0.join("here").to_string_lossy());
}

#[test]
fn commands_by_system_and_alternatives() {
    let s = Scratch::new(&[]);
    let t = parse_in(
        &s.0,
        r#"
[[tab]]
split = "right"
panes = [
  { command = ["btop", "htop", "top"], missing = "brew install btop" },
  { command = { macos = "macmon", linux = ["nvtop", "nvidia-smi -l 2"], windows = "nvidia-smi -l 2" } },
  { command = { linux = "nvtop", default = "true" } },
  { command = { plan9 = "x" } },
]
"#,
    );
    // The last pane names a system that doesn't exist.
    let m = messages(t);
    assert_eq!(m.len(), 1, "{m:?}");
    assert!(m[0].starts_with("8:15: no system `plan9`"), "{m:?}");

    let t = parse_in(
        &s.0,
        r#"
[[tab]]
split = "right"
panes = [
  { command = ["btop", "htop", "top"], missing = "brew install btop" },
  { command = { macos = "macmon", linux = ["nvtop", "nvidia-smi -l 2"], windows = "nvidia-smi -l 2" } },
  { command = { plan9 = "x", default = "y" }, missing = "no" },
]
"#,
    );
    assert!(t.is_err());

    let t = parse_in(
            &s.0,
            r#"
[[tab]]
split = "right"
panes = [
  { command = ["btop", "htop", "top"], missing = "brew install btop" },
  { command = { macos = "macmon", linux = ["nvtop", "nvidia-smi -l 2"], windows = "nvidia-smi -l 2" } },
  { command = { windows = "x" }, missing = "only on Windows" },
]
"#,
        )
        .unwrap();
    let leaves = t.tabs[0].tree.leaves();
    let run = |i: usize| match leaves[i] {
        WorkspaceTree::Leaf { run, .. } => run.clone(),
        _ => unreachable!(),
    };
    assert_eq!(
        run(0),
        Some(Run::Type {
            commands: vec!["btop".into(), "htop".into(), "top".into()],
            missing: Some("brew install btop".into())
        })
    );
    if cfg!(target_os = "macos") {
        assert_eq!(
            run(1),
            Some(Run::Type {
                commands: vec!["macmon".into()],
                missing: None
            })
        );
        assert_eq!(
            run(2),
            Some(Run::Type {
                commands: vec![],
                missing: Some("only on Windows".into())
            })
        );
    }
}

#[test]
fn problems_name_the_line() {
    let s = Scratch::new(&[]);
    let m = messages(parse_in(
        &s.0,
        "[[tab]]\nsplit = \"right\"\npanes = [{ comand = \"x\" }, {}]\n",
    ));
    assert_eq!(m.len(), 1);
    assert!(m[0].starts_with("3:"), "{m:?}");
    assert!(m[0].contains("comand"), "{m:?}");

    let m = messages(parse_in(
        &s.0,
        "[[tab]]\nsplit = \"left\"\npanes = [{}, {}]\n",
    ));
    assert!(m[0].starts_with("2:9:"), "{m:?}");
    assert!(m[0].contains("right"), "{m:?}");

    let m = messages(parse_in(&s.0, "[[tab]\n"));
    assert!(m[0].starts_with("1:"), "{m:?}");
}

#[test]
fn mistakes_are_all_reported() {
    let s = Scratch::new(&[]);
    let m = messages(parse_in(
        &s.0,
        r#"
[[tab]]
split = "right"
command = "x"
panes = [
  { size = 70, title = "no", command = "a", exec = ["b"] },
  { size = 40, cwd = "nope", focus = true },
  { panes = [{}, {}], focus = true },
]

[[tab]]
focus = true
size = 50

[[tab]]
focus = true
split = "down"
panes = [{ missing = "m" }]
"#,
    ));
    let want = [
        "4:11: a split has no `command`",
        "5:9: the sizes add up to 110, more than 100",
        "6:24: `title` is for tabs",
        "6:52: give `command`",
        "7:22: no directory",
        "8:3: `panes` needs `split",
        "8:31: `focus` is for a pane or a tab",
        "13:8: `size` is for panes",
        "16:9: only one tab",
        "18:9: a split needs two or more",
        "18:22: `missing` goes with `command`",
    ];
    for w in want {
        assert!(m.iter().any(|m| m.starts_with(w)), "no {w:?} in {m:#?}");
    }
}

#[test]
fn limits() {
    let s = Scratch::new(&[]);
    assert!(messages(parse_in(&s.0, "name = \"x\"\n"))[0].contains("at least one [[tab]]"));
    let many = "[[tab]]\n".repeat(MAX_TABS + 1);
    assert!(messages(parse_in(&s.0, &many))[0].contains("at most 16 tabs"));
    let wide = format!(
        "[[tab]]\nsplit = \"right\"\npanes = [{}]\n",
        vec!["{}"; 33].join(",")
    );
    let m = messages(parse_in(&s.0, &wide));
    assert!(m.iter().any(|m| m.contains("at most 32 panes")), "{m:?}");
}

#[test]
fn sizes_must_add_up() {
    let s = Scratch::new(&[]);
    let m = messages(parse_in(
        &s.0,
        "[[tab]]\nsplit = \"right\"\npanes = [{ size = 50 }, { size = 30 }]\n",
    ));
    assert!(m[0].contains("add up to 80"), "{m:?}");
    let m = messages(parse_in(
        &s.0,
        "[[tab]]\nsplit = \"right\"\npanes = [{ size = 2 }, {}]\n",
    ));
    assert!(m[0].contains("from 5 to 95, not 2"), "{m:?}");
}

fn roundtrip(tree: Tree, focused: PaneId, dirs: &[(PaneId, &str, Option<&str>)], s: &Scratch) {
    let panes: HashMap<PaneId, SavePane> = dirs
        .iter()
        .map(|(p, d, c)| {
            (
                *p,
                SavePane {
                    cwd: Some(normalize(&s.0.join(d)).to_string_lossy().into_owned()),
                    command: c.map(str::to_owned),
                },
            )
        })
        .collect();
    let text = write(
        &[SaveTab {
            title: Some("t \"one\""),
            tree: &tree,
            focused,
        }],
        &panes,
        &SaveOptions {
            name: Some("saved"),
            active: 0,
            relative_to: Some(&s.0),
            home: None,
        },
    );
    let t = parse_in(&s.0, &text).unwrap_or_else(|e| panic!("{e}\n{text}"));
    assert_eq!(t.name.as_deref(), Some("saved"));
    assert_eq!(t.tabs[0].title.as_deref(), Some("t \"one\""));
    // Same panes in the same places: compare each pane's box.
    let want = boxes_of_tree(&tree, (0.0, 0.0, 1.0, 1.0));
    let got = boxes_of_workspace(&t.tabs[0].tree, (0.0, 0.0, 1.0, 1.0));
    assert_eq!(want.len(), got.len(), "{text}");
    for (w, (g, cwd, run)) in want.iter().zip(&got) {
        let (pane, wb) = w;
        for k in 0..4 {
            assert!((wb[k] - g[k]).abs() < 0.011, "{text}\n{wb:?} vs {g:?}");
        }
        let (_, d, c) = dirs.iter().find(|(p, ..)| p == pane).unwrap();
        assert_eq!(*cwd, normalize(&s.0.join(d)).to_string_lossy());
        assert_eq!(
            run.clone(),
            c.map(|c| Run::Type {
                commands: vec![c.into()],
                missing: None
            })
        );
    }
    let order = tree.panes();
    let at = order.iter().position(|p| *p == focused).unwrap();
    assert_eq!(t.tabs[0].focused as usize, at, "{text}");
}

type Box4 = [f64; 4];
type Rect = (f64, f64, f64, f64);

fn cut(dir: Dir, r: f64, (x, y, w, h): Rect) -> (Rect, Rect) {
    match dir {
        Dir::Row => ((x, y, w * r, h), (x + w * r, y, w * (1.0 - r), h)),
        Dir::Column => ((x, y, w, h * r), (x, y + h * r, w, h * (1.0 - r))),
    }
}

fn boxes_of_tree(t: &Tree, b: Rect) -> Vec<(PaneId, Box4)> {
    match t {
        Tree::Leaf { pane } => vec![(*pane, [b.0, b.1, b.2, b.3])],
        Tree::Split {
            dir,
            ratio,
            a,
            b: bb,
        } => {
            let (l, r) = cut(*dir, *ratio, b);
            let mut v = boxes_of_tree(a, l);
            v.extend(boxes_of_tree(bb, r));
            v
        }
    }
}

fn boxes_of_workspace(t: &WorkspaceTree, b: Rect) -> Vec<(Box4, String, Option<Run>)> {
    match t {
        WorkspaceTree::Leaf { cwd, run } => {
            vec![([b.0, b.1, b.2, b.3], cwd.clone(), run.clone())]
        }
        WorkspaceTree::Split {
            dir,
            ratio,
            a,
            b: bb,
        } => {
            let (l, r) = cut(*dir, *ratio, b);
            let mut v = boxes_of_workspace(a, l);
            v.extend(boxes_of_workspace(bb, r));
            v
        }
    }
}

fn split(dir: Dir, ratio: f64, a: Tree, b: Tree) -> Tree {
    Tree::Split {
        dir,
        ratio,
        a: Box::new(a),
        b: Box::new(b),
    }
}

#[test]
fn saved_layouts_read_back_the_same() {
    let s = Scratch::new(&["a", "b/c"]);
    // Split right, then the right side down, then its top right again.
    let tree = split(
        Dir::Row,
        0.6,
        Tree::leaf(1),
        split(
            Dir::Column,
            0.3,
            split(Dir::Row, 0.5, Tree::leaf(2), Tree::leaf(3)),
            Tree::leaf(4),
        ),
    );
    roundtrip(
        tree,
        3,
        &[
            (1, ".", Some("claude")),
            (2, "a", None),
            (3, "b/c", Some("npm run \"dev\"")),
            (4, ".", None),
        ],
        &s,
    );
    // The left side split again to the right: one list of three.
    let tree = split(
        Dir::Row,
        0.5,
        split(Dir::Row, 0.5, Tree::leaf(1), Tree::leaf(2)),
        Tree::leaf(3),
    );
    roundtrip(
        tree,
        1,
        &[(1, "a", None), (2, "a", None), (3, "a", None)],
        &s,
    );
    roundtrip(Tree::leaf(9), 9, &[(9, "b/c", Some("htop"))], &s);
}

#[test]
fn writes_what_people_would() {
    let s = Scratch::new(&[]);
    let home = s.0.join("home");
    let tree = split(
        Dir::Row,
        0.5,
        Tree::leaf(1),
        split(Dir::Column, 0.5, Tree::leaf(2), Tree::leaf(3)),
    );
    let panes = HashMap::from([
        (
            1,
            SavePane {
                cwd: Some(home.join("src/app").to_string_lossy().into()),
                command: Some("claude".into()),
            },
        ),
        (
            2,
            SavePane {
                cwd: Some(home.join("src/app").to_string_lossy().into()),
                command: None,
            },
        ),
        (
            3,
            SavePane {
                cwd: Some(home.join("src/app").to_string_lossy().into()),
                command: Some("npm run dev".into()),
            },
        ),
    ]);
    let text = write(
        &[
            SaveTab {
                title: None,
                tree: &tree,
                focused: 1,
            },
            SaveTab {
                title: Some("git"),
                tree: &Tree::leaf(1),
                focused: 1,
            },
        ],
        &panes,
        &SaveOptions {
            name: Some("app"),
            active: 1,
            relative_to: None,
            home: Some(&home),
        },
    );
    assert_eq!(
        text,
        r#"name = "app"

[[tab]]
cwd = "~/src/app"
split = "right"
panes = [
  { command = "claude" },
  { split = "down", panes = [
    {},
    { command = "npm run dev" },
  ] },
]

[[tab]]
title = "git"
focus = true
cwd = "~/src/app"
command = "claude"
"#
    );
}

#[test]
fn paths_resolve() {
    let base = Path::new("/a/b");
    let home = Path::new("/h");
    assert_eq!(
        resolve_path("c/../d/.", base, None).unwrap(),
        Path::new("/a/b/d")
    );
    assert_eq!(
        resolve_path("../../..", base, None).unwrap(),
        Path::new("/")
    );
    assert_eq!(
        resolve_path("~/x", base, Some(home)).unwrap(),
        Path::new("/h/x")
    );
    assert_eq!(
        resolve_path("~", base, Some(home)).unwrap(),
        Path::new("/h")
    );
    assert_eq!(resolve_path("~", base, None), None);
    assert_eq!(resolve_path("/abs", base, None).unwrap(), Path::new("/abs"));
    assert_eq!(
        resolve_path("~x", base, None).unwrap(),
        Path::new("/a/b/~x")
    );
}

#[test]
fn quoting() {
    assert_eq!(quote("a\"b\\c\nd\u{1}"), r#""a\"b\\c\nd\u0001""#);
}
