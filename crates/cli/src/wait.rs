//! `kibann pane wait`, and `pane run --wait`: waiting for text, for the
//! shell to exit, for an agent's state or for a command to finish.

use std::time::{Duration, Instant};

use proto::ReadSource;
use proto::layout::PaneId;
use proto::status::{AgentState, PaneStatus};
use proto::wire::{ClientMsg, Reply};
use serde_json::json;

use client::{Client, unexpected};

use crate::args::Args;
use crate::pane::{text_of, type_text};
use crate::{Code, Fail, Out, connect, error, pane_id, usage};

struct Status {
    ended: bool,
    code: Option<u32>,
    /// The code printed with the mark asked for.
    mark: Option<i32>,
    agent: Option<PaneStatus>,
}

fn status(c: &Client, pane: PaneId, mark: Option<&str>) -> Result<Status, Fail> {
    match c.request(|req| ClientMsg::Status {
        req,
        pane,
        mark: mark.map(String::from),
    })? {
        Reply::Status {
            ended,
            code,
            mark,
            agent,
        } => Ok(Status {
            ended,
            code,
            mark,
            agent,
        }),
        Reply::Error { code, message } => Err(error(code, message)),
        other => Err(unexpected(other).into()),
    }
}

const POLL: Duration = Duration::from_millis(100);

fn timed_out(what: &str, timeout: Duration) -> Fail {
    error(
        Code::Timeout,
        format!("{what} within {} ms", timeout.as_millis()),
    )
}

/// What to type after a command so the shell prints `mark` and the
/// command's exit code when it finishes ([`proto::MARK_OSC`]), in the
/// language of `shell` (a POSIX shell unless it's fish or PowerShell).
/// `None` for cmd, which can't print the escape.
fn mark_suffix(shell: Option<&str>, mark: &str) -> Option<String> {
    let osc = proto::MARK_OSC;
    let name = shell.map(sys::process::program_name).unwrap_or_default();
    Some(match name.as_str() {
        "fish" => format!("; printf '\\e]{osc};{mark};%d\\a' $status"),
        // $? is whether the command worked; $LASTEXITCODE the code of the
        // last program (stale after a failing cmdlet, hence 1 then).
        "pwsh" | "powershell" => format!(
            "; $k=$?; $c=$LASTEXITCODE; [Console]::Write(\"$([char]27)]{osc};{mark};$(if ($k) {{0}} elseif ($c) {{$c}} else {{1}})$([char]7)\")"
        ),
        "cmd" => return None,
        _ => format!("; printf '\\033]{osc};{mark};%d\\007' $?"),
    })
}

/// Type the command with a suffix that prints a mark and its exit code
/// when it finishes, and wait for the mark.
pub fn run_and_wait(c: &Client, pane: PaneId, text: &str, timeout: Duration) -> Out {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .subsec_nanos();
    let mark = format!("k{}x{nanos:x}", std::process::id());
    let shell = c
        .panes()?
        .into_iter()
        .find(|p| p.id == pane)
        .and_then(|p| p.shell);
    let suffix = mark_suffix(shell.as_deref(), &mark).ok_or_else(|| {
        error(
            Code::Unsupported,
            "--wait needs a POSIX shell, fish or PowerShell in the pane, not cmd",
        )
    })?;
    let line = format!("{text}{suffix}");
    type_text(c, pane, &line, true)?;
    let deadline = Instant::now() + timeout;
    loop {
        let Status {
            ended,
            code,
            mark: got,
            ..
        } = status(c, pane, Some(&mark))?;
        if let Some(code) = got {
            return Ok(Some(json!({"exit_code": code})));
        }
        if ended {
            return Err(error(
                Code::Ended,
                format!("the shell exited (code {code:?}) before the command finished"),
            ));
        }
        if Instant::now() >= deadline {
            return Err(timed_out("the command didn't finish", timeout));
        }
        std::thread::sleep(POLL);
    }
}

pub fn wait(a: &Args) -> Out {
    let pane = a.pane()?;
    let c = connect()?;
    let timeout = a.millis(120_000)?;
    let deadline = Instant::now() + timeout;
    let regex = a
        .get("--regex")
        .map(regex::Regex::new)
        .transpose()
        .map_err(|e| usage(format!("bad --regex: {e}")))?;
    let text = a.get("--match");
    if let Some(until) = a.get("--until") {
        let want = until
            .split(',')
            .map(|s| {
                AgentState::parse(s.trim()).ok_or_else(|| {
                    usage(format!(
                        "--until takes idle, working, blocked or done, not {s}"
                    ))
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        loop {
            let s = status(&c, pane, None)?;
            if s.ended {
                return Err(error(
                    Code::Ended,
                    format!("pane {} ended (code {:?})", pane_id(pane), s.code),
                ));
            }
            if let Some(agent) = s.agent.filter(|a| want.contains(&a.state)) {
                return Ok(Some(
                    json!({"agent": agent.agent, "state": agent.state.name()}),
                ));
            }
            if Instant::now() >= deadline {
                return Err(timed_out(&format!("not {until}"), timeout));
            }
            std::thread::sleep(POLL);
        }
    }
    if a.has("--exit") {
        loop {
            let Status { ended, code, .. } = status(&c, pane, None)?;
            if ended {
                return Ok(Some(json!({"exit_code": code})));
            }
            if Instant::now() >= deadline {
                return Err(timed_out("the shell didn't exit", timeout));
            }
            std::thread::sleep(POLL);
        }
    }
    if text.is_none() && regex.is_none() {
        return Err(usage(
            "wait for what? --match TEXT, --regex RE, --exit or --until STATE",
        ));
    }
    loop {
        let screen = match text_of(&c, pane, ReadSource::Recent, None) {
            Ok(s) => s,
            // The pane went away (its shell exited).
            Err(_) => {
                return Err(error(
                    Code::Ended,
                    format!("pane {} ended before a match", pane_id(pane)),
                ));
            }
        };
        let found = screen.lines().rev().find(|l| match (&regex, text) {
            (Some(r), _) => r.is_match(l),
            (None, Some(t)) => l.contains(t),
            (None, None) => false,
        });
        if let Some(line) = found {
            return Ok(Some(json!({"matched": line})));
        }
        if Instant::now() >= deadline {
            return Err(timed_out("no match", timeout));
        }
        std::thread::sleep(POLL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_in_each_shell() {
        let m = |sh| mark_suffix(sh, "M").unwrap();
        let posix = "; printf '\\033]7770;M;%d\\007' $?";
        assert_eq!(m(None), posix);
        assert_eq!(m(Some("zsh")), posix);
        assert_eq!(m(Some("-bash")), posix);
        assert_eq!(m(Some("fish")), "; printf '\\e]7770;M;%d\\a' $status");
        let pwsh = m(Some(r"C:\Program Files\PowerShell\7\PWSH.EXE"));
        assert!(pwsh.starts_with("; $k=$?; $c=$LASTEXITCODE; [Console]::Write("));
        assert!(pwsh.contains("]7770;M;"));
        assert_eq!(m(Some("powershell")), pwsh);
        assert_eq!(mark_suffix(Some("cmd.exe"), "M"), None);
    }
}
