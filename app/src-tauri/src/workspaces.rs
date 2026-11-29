//! The workspace commands: list, open (asking about a file's commands)
//! and save.

use proto::layout::{Action, PaneId};
use tauri::{AppHandle, State};

use crate::link::Term;

/// Where a layout is opened from: `pane`'s directory, else home.
fn opened_from(client: &client::Client, pane: Option<PaneId>) -> std::path::PathBuf {
    let cwd = pane.and_then(|id| {
        let panes = client.panes().ok()?;
        panes.into_iter().find(|p| p.id == id).and_then(|p| p.cwd)
    });
    cwd.map(std::path::PathBuf::from)
        .filter(|d| d.is_dir())
        .or_else(sys::paths::home_dir)
        .unwrap_or_else(|| std::path::PathBuf::from("/"))
}

/// The workspaces for the focused pane's directory (View → Open Workspace…).
#[tauri::command]
pub async fn workspaces_list(
    state: State<'_, Term>,
    pane: Option<PaneId>,
) -> Result<Vec<files::workspace::Listed>, String> {
    Ok(files::workspace::list(&opened_from(
        &*state.client()?,
        pane,
    )))
}

/// Open a workspace: a built-in one by `name`, a file by `path`. A file that
/// runs commands from someone else asks first; false when the user says no.
#[tauri::command]
pub async fn workspace_open(
    app: AppHandle,
    state: State<'_, Term>,
    name: String,
    path: Option<String>,
    pane: Option<PaneId>,
) -> Result<bool, String> {
    use files::workspace;
    let here = opened_from(&*state.client()?, pane);
    let f = workspace::find(Some(path.as_deref().unwrap_or(&name)), &here)?;
    let t = workspace::parse(&f, &here).map_err(|p| {
        p.0.iter()
            .map(|p| format!("line {}: {}", p.line, p.message))
            .collect::<Vec<_>>()
            .join("; ")
    })?;
    if workspace::needs_asking(&f, &t) {
        let file = f
            .path
            .as_ref()
            .map_or_else(|| f.name.clone(), |p| p.display().to_string());
        let list: Vec<String> = workspace::commands(&t)
            .into_iter()
            .map(|r| format!("• {}", r.run))
            .collect();
        let yes = crate::ask::ask_await(
            &app,
            crate::ask::AskKind::Warning,
            format!("Open the workspace {}?", f.name),
            format!(
                "{file} runs these commands:\n\n{}\n\nOnly open workspaces from people you trust.",
                list.join("\n")
            ),
            ("Open and Run", Some("Cancel")),
        )
        .await;
        if !yes {
            return Ok(false);
        }
        if let Some(p) = &f.path {
            workspace::trust(p, &t).map_err(|e| e.to_string())?;
        }
    }
    state
        .client()?
        .act(Action::OpenWorkspace { workspace: t })
        .map_err(|e| e.to_string())?;
    Ok(true)
}

/// Save the window as the user's workspace `name` (View → Save Workspace…).
/// Returns where; fails saying it "exists" unless `force`.
#[tauri::command]
pub async fn workspace_save(
    state: State<'_, Term>,
    name: String,
    force: bool,
) -> Result<String, String> {
    use files::workspace;
    if !workspace::is_name(&name) {
        return Err(format!("{name:?} can't be a workspace's name"));
    }
    let target = workspace::user_file(&name).ok_or("no home directory")?;
    let dir = target.parent().ok_or("no workspaces folder")?;
    if target.exists() && !force {
        return Err(format!("{} exists", target.display()));
    }
    let layout = state.client()?.layout().map_err(|e| e.to_string())?;
    let panes = state.client()?.panes().map_err(|e| e.to_string())?;
    let text = workspace::snapshot(
        &layout,
        &panes,
        &workspace::SaveSpec {
            name: Some(&name),
            tab: None,
            relative_to: None,
        },
    )?;
    workspace::save(&target, &text, dir).map_err(|e| e.to_string())?;
    Ok(target.display().to_string())
}
