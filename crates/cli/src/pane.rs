//! `kibann pane ...` and `kibann tab new`: making, typing into, reading and
//! closing panes.

use proto::ReadSource;
use proto::layout::{Action, Dir, PaneId};
use proto::status::AgentState;
use proto::wire::{ClientMsg, ErrorCode, Reply};
use serde_json::{Value, json};

use client::{Client, unexpected};

use crate::args::{Args, current_pane, parse_pane};
use crate::{Code, Fail, Out, check_pane, connect, error, made, pane_id, tab_id, usage, wait};

pub fn list(_: &Args) -> Out {
    listing(&connect()?, None)
}

pub fn current(_: &Args) -> Out {
    let p = current_pane()?;
    listing(&connect()?, Some(p))
}

fn listing(c: &Client, only: Option<PaneId>) -> Out {
    let layout = c.layout()?;
    let panes = c.panes()?;
    let entry = |p: &proto::wire::PaneInfo| {
        let focused =
            layout.active == Some(p.tab) && layout.tab(p.tab).is_some_and(|t| t.focused == p.id);
        json!({
            "id": pane_id(p.id),
            "tab": tab_id(p.tab),
            "title": p.title,
            "cwd": p.cwd,
            "focused": focused,
            "agent": p.agent,
            "state": p.state.map(AgentState::name),
            "git": p.git,
        })
    };
    match only {
        Some(id) => {
            let p = panes
                .iter()
                .find(|p| p.id == id)
                .ok_or_else(|| error(Code::NotFound, format!("no pane {}", pane_id(id))))?;
            Ok(Some(json!({"pane": entry(p)})))
        }
        None => Ok(Some(
            json!({"panes": panes.iter().map(entry).collect::<Vec<_>>()}),
        )),
    }
}

pub fn split(a: &Args) -> Out {
    let dir = match a.get("--direction").unwrap_or("right") {
        "right" => Dir::Row,
        "down" => Dir::Column,
        d => return Err(usage(format!("--direction is right or down, not {d}"))),
    };
    let pane = a.pane()?;
    let c = connect()?;
    let (p, t) = c.act(Action::Split {
        pane,
        dir,
        cwd: cwd(a)?,
        argv: None,
        focus: a.has("--focus"),
    })?;
    Ok(Some(json!({"pane": made(p, t)})))
}

pub fn tab_new(a: &Args) -> Out {
    let near = std::env::var("KIBANN_PANE")
        .ok()
        .and_then(|p| parse_pane(&p).ok());
    let (p, t) = connect()?.act(Action::NewTab {
        near,
        cwd: cwd(a)?,
        argv: None,
        focus: a.has("--focus"),
    })?;
    Ok(Some(json!({"tab": t.map(tab_id), "pane": made(p, t)})))
}

/// `--cwd`, made absolute against our own directory.
fn cwd(a: &Args) -> Result<Option<String>, Fail> {
    let Some(d) = a.get("--cwd") else {
        return Ok(None);
    };
    let p = std::env::current_dir()?.join(d);
    if !p.is_dir() {
        return Err(error(
            Code::NotFound,
            format!("no directory {}", p.display()),
        ));
    }
    Ok(Some(p.to_string_lossy().into_owned()))
}

pub fn run(a: &Args) -> Out {
    type_line(a, true)
}

pub fn send(a: &Args) -> Out {
    type_line(a, false)
}

/// `pane run` (`enter`) and `pane send`.
fn type_line(a: &Args, enter: bool) -> Out {
    let pane = a.pane()?;
    let [text] = &a.pos[..] else {
        return Err(usage("give the text as one argument (quote it)"));
    };
    let c = connect()?;
    check_pane(&c, pane)?;
    if enter && a.has("--wait") {
        return wait::run_and_wait(&c, pane, text, a.millis(120_000)?);
    }
    type_text(&c, pane, text, enter)?;
    Ok(Some(json!({"ok": true})))
}

/// Type `text` (pasted if it has several lines, so the shell takes it as
/// one), then Enter if `enter`.
pub fn type_text(c: &Client, pane: PaneId, text: &str, enter: bool) -> Result<(), Fail> {
    // The daemon waits for a pane just opened to print its prompt.
    match c.request(|req| ClientMsg::Type {
        req,
        pane,
        text: text.into(),
        enter,
    })? {
        Reply::Ok => Ok(()),
        other => Err(unexpected(other).into()),
    }
}

pub fn read(a: &Args) -> Out {
    let pane = a.pane()?;
    let source = match a.get("--source").unwrap_or("visible") {
        "visible" => ReadSource::Visible,
        "recent" => ReadSource::Recent,
        s => return Err(usage(format!("--source is visible or recent, not {s}"))),
    };
    let lines = a
        .get("--lines")
        .map(|n| n.parse().map_err(|_| usage("--lines takes a number")))
        .transpose()?;
    let text = text_of(&connect()?, pane, source, lines)?;
    println!("{text}");
    Ok(None)
}

/// The pane's text.
pub fn text_of(
    c: &Client,
    pane: PaneId,
    source: ReadSource,
    lines: Option<u32>,
) -> Result<String, Fail> {
    match c.request(|req| ClientMsg::Read {
        req,
        pane,
        source,
        lines,
    })? {
        Reply::Text { text } => Ok(text),
        Reply::Error { code, message } => Err(error(code, message)),
        other => Err(unexpected(other).into()),
    }
}

pub fn report(a: &Args) -> Out {
    let pane = a.pane()?;
    let agent = a
        .get("--agent")
        .filter(|s| !s.is_empty())
        .ok_or_else(|| usage("--agent NAME is required"))?
        .to_owned();
    let state = match a.get("--state").map(|s| (s, AgentState::parse(s))) {
        Some((_, Some(s))) if s != AgentState::Done => s,
        Some((s, _)) => {
            return Err(usage(format!(
                "--state is idle, working or blocked, not {s}"
            )));
        }
        None => return Err(usage("--state is required")),
    };
    let seq = a
        .get("--seq")
        .map(|n| n.parse().map_err(|_| usage("--seq takes a number")))
        .transpose()?;
    match connect()?.request(|req| ClientMsg::Report {
        req,
        pane,
        agent,
        state,
        seq,
    })? {
        Reply::Ok => Ok(Some(json!({"ok": true}))),
        Reply::Error {
            code: ErrorCode::Stale,
            ..
        } => Err(error(
            Code::Stale,
            "a report with a higher --seq came first",
        )),
        Reply::Error { code, message } => Err(error(code, message)),
        other => Err(unexpected(other).into()),
    }
}

pub fn release(a: &Args) -> Out {
    let pane = a.pane()?;
    match connect()?.request(|req| ClientMsg::Release { req, pane })? {
        Reply::Ok => Ok(Some(json!({"ok": true}))),
        Reply::Error { code, message } => Err(error(code, message)),
        other => Err(unexpected(other).into()),
    }
}

pub fn diff(a: &Args) -> Out {
    let pane = a.pane()?;
    if a.has("--view") {
        return view(pane);
    }
    let diff = match connect()?.request(|req| ClientMsg::Diff { req, pane })? {
        Reply::Diff { diff } => diff,
        Reply::Error { code, message } => return Err(error(code, message)),
        other => return Err(unexpected(other).into()),
    };
    if a.has("--stat") {
        let files: Vec<Value> = diff
            .files
            .iter()
            .map(|f| {
                json!({"path": f.path, "old_path": f.old_path, "status": f.status,
                       "added": f.added, "removed": f.removed, "binary": f.binary})
            })
            .collect();
        return Ok(Some(json!({"files": files, "truncated": diff.truncated})));
    }
    for f in &diff.files {
        match &f.patch {
            Some(p) => print!("{p}"),
            None if f.binary => println!("Binary file {} ({})", f.path, f.status),
            None => println!("{} ({}): too large to show", f.path, f.status),
        }
        if f.truncated {
            println!("[{}: cut at the size limit]", f.path);
        }
    }
    Ok(None)
}

#[cfg(unix)]
fn view(pane: PaneId) -> Out {
    let result = (|| {
        // Check the pane first, so a bad id fails before the screen changes.
        check_pane(&connect()?, pane)?;
        let socket = sys::paths::socket_path(cfg!(debug_assertions));
        crate::view::run(pane, |on_event| Client::connect(&socket, on_event))?;
        Ok(None)
    })();
    // The viewer usually runs alone in a split that closes when it exits:
    // say what went wrong and wait, or the split just flashes.
    if let Err(Fail::Error { message, .. }) = &result
        && std::io::IsTerminal::is_terminal(&std::io::stdin())
    {
        eprintln!("kibann: can't show the changes: {message}\r\n\r\nPress Enter to close.");
        let mut line = String::new();
        let _ = std::io::stdin().read_line(&mut line);
    }
    result
}

/// The viewer drives the terminal in raw mode, done for Unix only so far.
#[cfg(not(unix))]
fn view(_pane: PaneId) -> Out {
    Err(error(
        Code::Unsupported,
        "kibann pane view doesn't run on Windows yet",
    ))
}

pub fn focus(a: &Args) -> Out {
    let pane = a.pane()?;
    let (p, t) = connect()?.act(Action::Focus { pane })?;
    Ok(Some(json!({"pane": made(p, t)})))
}

pub fn close(a: &Args) -> Out {
    let pane = a.pane()?;
    connect()?.act(Action::Close { pane })?;
    Ok(Some(json!({"closed": pane_id(pane)})))
}
