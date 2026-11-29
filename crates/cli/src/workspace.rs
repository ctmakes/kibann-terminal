//! `kibann workspace ...`: workspace files, checked, opened and saved.

use std::io;
use std::path::PathBuf;

use proto::layout::{Action, TabId};
use serde_json::json;

use files::workspace::{self, Found};

use crate::args::Args;
use crate::{Code, Fail, Out, connect, error, made, tab_id, usage};

fn here() -> Result<PathBuf, Fail> {
    std::env::current_dir().map_err(|e| error(Code::NoCwd, format!("no current directory: {e}")))
}

pub fn list(_: &Args) -> Out {
    Ok(Some(json!({"workspaces": workspace::list(&here()?)})))
}

/// Find and read the workspace named on the command line.
fn workspace_found(
    a: &Args,
    here: &std::path::Path,
) -> Result<(Found, proto::layout::Workspace), Fail> {
    if a.pos.len() > 1 {
        return Err(usage("give one workspace: a name or a file"));
    }
    let f = workspace::find(a.pos.first().map(String::as_str), here)
        .map_err(|m| error(Code::NotFound, m))?;
    let t = workspace::parse(&f, here).map_err(|p| {
        let file = f
            .path
            .as_ref()
            .map_or_else(|| f.name.clone(), |p| p.display().to_string());
        let lines: Vec<String> = p.0.iter().map(|p| format!("{file}:{p}")).collect();
        error(Code::Invalid, lines.join("\n"))
    })?;
    Ok((f, t))
}

pub fn check(a: &Args) -> Out {
    let here = here()?;
    let (f, t) = workspace_found(a, &here)?;
    let panes: usize = t.tabs.iter().map(|t| t.tree.leaves().len()).sum();
    Ok(Some(json!({
        "name": t.name,
        "origin": f.origin,
        "path": f.path,
        "tabs": t.tabs.len(),
        "panes": panes,
        "runs": workspace::commands(&t),
        "asks": workspace::needs_asking(&f, &t),
        "workspace": t,
    })))
}

pub fn open(a: &Args) -> Out {
    let here = here()?;
    let (f, t) = workspace_found(a, &here)?;
    if workspace::needs_asking(&f, &t) {
        if !a.has("--yes") {
            ask_to_run(&f, &t)?;
        }
        if let Some(p) = &f.path {
            workspace::trust(p, &t)?;
        }
    }
    let name = t.name.clone();
    let (p, tab) = connect()?
        .act(Action::OpenWorkspace { workspace: t })
        .map_err(|e| error(Code::Open, e.to_string()))?;
    Ok(Some(
        json!({"opened": name, "tab": tab.map(tab_id), "pane": made(p, tab)}),
    ))
}

/// Ask on the terminal before running a file's commands; without one (an
/// agent, a script), refuse and say how to agree.
fn ask_to_run(f: &Found, t: &proto::layout::Workspace) -> Result<(), Fail> {
    use std::io::{BufRead, IsTerminal, Write};
    let file = f
        .path
        .as_ref()
        .map_or_else(|| f.name.clone(), |p| p.display().to_string());
    let mut list = String::new();
    for r in workspace::commands(t) {
        list.push_str(&format!("  {}  (in {})\n", r.run, r.cwd));
    }
    if !io::stdin().is_terminal() || !io::stderr().is_terminal() {
        return Err(error(
            Code::Untrusted,
            format!(
                "{file} runs commands you haven't agreed to:\n{list}Run kibann workspace open again with --yes once the user agrees."
            ),
        ));
    }
    eprint!("{file} runs:\n{list}Run them? [y/N] ");
    let _ = io::stderr().flush();
    let mut line = String::new();
    io::stdin().lock().read_line(&mut line)?;
    if matches!(line.trim(), "y" | "Y" | "yes") {
        Ok(())
    } else {
        Err(error(Code::Declined, "not opened"))
    }
}

pub fn save(a: &Args) -> Out {
    let here = here()?;
    let home = sys::paths::home_dir();
    let to = a.get("--to").map(|t| {
        workspace::resolve_path(t, &here, home.as_deref()).unwrap_or_else(|| here.join(t))
    });
    let name = match (a.pos.first(), &to) {
        (Some(n), _) => n.clone(),
        (None, Some(t)) if t.ends_with(workspace::PROJECT_FILE) => t
            .parent()
            .and_then(std::path::Path::parent)
            .and_then(|d| d.file_name())
            .map_or_else(|| "project".into(), |n| n.to_string_lossy().into_owned()),
        (None, Some(t)) => t
            .file_stem()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
        (None, None) => return Err(usage("give the workspace a name (or --to FILE)")),
    };
    if a.pos.len() > 1 {
        return Err(usage("give one name"));
    }
    if to.is_none() && !workspace::is_name(&name) {
        return Err(usage(format!("{name:?} can't be a workspace's name")));
    }
    let target = match to {
        Some(t) => t,
        None => workspace::user_file(&name)
            .ok_or_else(|| error(Code::NoHome, "no home directory for the workspaces folder"))?,
    };
    if target.exists() && !a.has("--force") {
        return Err(error(
            Code::Exists,
            format!("{} exists; --force replaces it", target.display()),
        ));
    }
    let text = match a.get("--from") {
        Some(from) => {
            workspace::find(Some(from), &here)
                .map_err(|m| error(Code::NotFound, m))?
                .text
        }
        None => {
            let c = connect()?;
            let layout = c.layout()?;
            let panes = c.panes()?;
            let tab = match a.get("--tab") {
                Some(t) => Some(
                    t.strip_prefix('t')
                        .unwrap_or(t)
                        .parse::<TabId>()
                        .map_err(|_| usage(format!("not a tab id: {t}")))?,
                ),
                None => None,
            };
            let in_project = target
                .parent()
                .filter(|d| d.file_name().is_some_and(|n| n == ".kibann"))
                .and_then(std::path::Path::parent)
                .map(std::path::Path::to_path_buf);
            let relative_to = if a.has("--relative") {
                Some(here.clone())
            } else {
                in_project
            };
            workspace::snapshot(
                &layout,
                &panes,
                &workspace::SaveSpec {
                    name: Some(&name),
                    tab,
                    relative_to: relative_to.as_deref(),
                },
            )
            .map_err(|m| error(Code::NotFound, m))?
        }
    };
    workspace::save(&target, &text, &here)?;
    Ok(Some(json!({"saved": target, "name": name})))
}
