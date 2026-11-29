//! `kibann`: the command line agents use to open panes, type into them, read
//! them and wait on them. A thin client of the daemon's socket.
//!
//! Output is JSON on stdout (`pane read` prints the text itself). Errors are
//! `{"error": {"code", "message"}}` on stderr with exit code 1; a malformed
//! command line prints usage and exits 2.

mod args;
mod keys;
mod pane;
mod screen;
mod skill;
mod wait;
mod watch;
mod workspace;

pub mod view;

use std::ffi::OsString;
use std::io;

use proto::layout::{Layout, PaneId, TabId};
use proto::wire::{ErrorCode, PROTOCOL_VERSION};
use serde_json::{Value, json};

use args::Cmd;
use args::Pane::{Need, Optional};
use client::Client;

/// Every command, in the order usage lists them.
static COMMANDS: &[Cmd] = &[
    Cmd::new(
        "pane",
        "list",
        pane::list,
        "every pane: id, tab, title, directory, focused,\n\
         agent and its state, git checkout",
    ),
    Cmd::new(
        "pane",
        "current",
        pane::current,
        "the pane this shell runs in",
    ),
    Cmd::new(
        "pane",
        "split",
        pane::split,
        "a new shell next to P (default: this pane)",
    )
    .pane(Optional)
    .flags(&[
        ("--direction", Some("right|down")),
        ("--cwd", Some("DIR")),
        ("--focus", None),
    ]),
    Cmd::new("tab", "new", pane::tab_new, "a new tab")
        .flags(&[("--cwd", Some("DIR")), ("--focus", None)]),
    Cmd::new(
        "pane",
        "run",
        pane::run,
        "type TEXT and Enter; --wait waits for the\n\
         command to finish and returns its exit code",
    )
    .pane(Need)
    .args("TEXT")
    .flags(&[("--wait", None), ("--timeout", Some("MS"))]),
    Cmd::new("pane", "send", pane::send, "type TEXT without Enter")
        .pane(Need)
        .args("TEXT"),
    Cmd::new(
        "pane",
        "keys",
        keys::press,
        "press keys: enter, esc, tab, up, ctrl+c, ...",
    )
    .pane(Need)
    .args("KEY..."),
    Cmd::new("pane", "read", pane::read, "print the pane's text")
        .pane(Need)
        .flags(&[("--source", Some("visible|recent")), ("--lines", Some("N"))]),
    Cmd::new(
        "pane",
        "wait",
        wait::wait,
        "wait for text to appear, the shell to exit,\n\
         or P's agent to be idle|working|blocked|done",
    )
    .pane(Need)
    .flags(&[
        ("--match", Some("TEXT")),
        ("--regex", Some("RE")),
        ("--exit", None),
        ("--until", Some("STATE[,STATE]")),
        ("--timeout", Some("MS")),
    ])
    .shown("(--match TEXT | --regex RE | --exit | --until STATE[,STATE])\n[--timeout MS]"),
    Cmd::new(
        "pane",
        "report",
        pane::report,
        "say what the agent in P is doing (beats\n\
         what its screen shows)",
    )
    .pane(Optional)
    .flags(&[
        ("--agent", Some("NAME")),
        ("--state", Some("idle|working|blocked")),
        ("--seq", Some("N")),
    ])
    .shown("--agent NAME --state idle|working|blocked [--seq N]"),
    Cmd::new("pane", "release", pane::release, "forget P's report").pane(Optional),
    Cmd::new(
        "pane",
        "diff",
        pane::diff,
        "P's uncommitted changes as a patch; with\n\
         --stat the files as JSON; with --view a\n\
         full-screen viewer that follows changes",
    )
    .pane(Optional)
    .flags(&[("--stat", None), ("--view", None)])
    .shown("[--stat|--view]"),
    Cmd::new("pane", "focus", pane::focus, "focus P and show its tab").pane(Need),
    Cmd::new("pane", "close", pane::close, "end P's shell").pane(Need),
    Cmd::new(
        "workspace",
        "list",
        workspace::list,
        "the workspaces: the project's, yours, built-in",
    ),
    Cmd::new(
        "workspace",
        "check",
        workspace::check,
        "read a workspace without opening it: what it\n\
         runs, or every problem in it",
    )
    .args("[NAME|FILE]"),
    Cmd::new(
        "workspace",
        "open",
        workspace::open,
        "open a workspace's tabs (no NAME: the\n\
         project's .kibann/workspace.toml); --yes runs\n\
         a file's commands without asking",
    )
    .args("[NAME|FILE]")
    .flags(&[("--yes", None)]),
    Cmd::new(
        "workspace",
        "save",
        workspace::save,
        "write the window (or tab T) as a workspace,\n\
         to your workspaces folder or FILE",
    )
    .args("NAME")
    .flags(&[
        ("--tab", Some("T")),
        ("--to", Some("FILE")),
        ("--relative", None),
        ("--force", None),
        ("--from", Some("WS")),
    ])
    .shown("[--tab T] [--to FILE] [--relative] [--force]")
    .also(&[(
        "NAME --from WS",
        "copy a workspace (a built-in one) to edit",
    )]),
    Cmd::new(
        "screen",
        "list",
        screen::list,
        "the screens: yours, then built-in",
    ),
    Cmd::new(
        "screen",
        "check",
        screen::check,
        "read a screen and its parts without showing\n\
         it: what they may do, or every problem",
    )
    .args("[NAME]"),
    Cmd::new(
        "screen",
        "use",
        screen::use_screen,
        "show NAME in the window (the config's screen)",
    )
    .args("NAME"),
    Cmd::new(
        "screen",
        "new",
        screen::new,
        "a screen of yours to edit: a copy of SCREEN\n\
         (default: the default one)",
    )
    .args("NAME")
    .flags(&[("--from", Some("SCREEN")), ("--force", None)]),
    Cmd::new(
        "screen",
        "parts",
        screen::parts,
        "every part a screen can show",
    ),
    Cmd::new(
        "screen",
        "part",
        screen::part,
        "a part of yours to edit: a copy of PART, or\n\
         a page to start from",
    )
    .args("NAME")
    .flags(&[("--from", Some("PART")), ("--force", None)]),
    Cmd::new(
        "screen",
        "api",
        screen::api,
        "kibann.d.ts: what a part's page can use",
    ),
    Cmd::new(
        "watch",
        "",
        watch::run,
        "run CMD every SECS seconds, like watch",
    )
    .args("SECS -- CMD...")
    .raw(),
    Cmd::new(
        "skill",
        "show",
        skill::show,
        "the guide for agents (or another)",
    )
    .args("[workspaces|screens]"),
    Cmd::new(
        "skill",
        "install",
        skill::install,
        "install them: ~/.claude/skills/ (Claude\n\
         Code, OpenCode), and ~/.agents/skills/\n\
         when Codex is installed (Codex)",
    )
    .flags(&[("--claude", None), ("--codex", None), ("--opencode", None)])
    .shown("[--claude|--codex|--opencode]"),
];

/// Is this a CLI invocation (as opposed to the app or the daemon)?
pub fn is_command(first: Option<&OsString>) -> bool {
    first.and_then(|a| a.to_str()).is_some_and(|a| {
        matches!(a, "help" | "--help" | "-h") || COMMANDS.iter().any(|c| c.noun == a)
    })
}

/// What went wrong, as `error.code` in the JSON on stderr. The daemon's
/// codes ([`ErrorCode`]) pass through as they are. The agent guide
/// (`skills/kibann/SKILL.md`) lists them all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Code {
    /// Talking to the daemon failed, or it said something unexpected.
    Daemon,
    /// No daemon is listening on the socket.
    NotRunning,
    /// The daemon speaks another protocol version.
    Version,
    /// `--current` (or no P) outside a kibann pane.
    NoPane,
    NotFound,
    Invalid,
    Stale,
    NoRepo,
    Failed,
    Unsupported,
    /// A code from a newer daemon this build doesn't know.
    Other,
    Timeout,
    /// The pane's shell exited first.
    Ended,
    /// The file is there already (`--force` replaces it).
    Exists,
    /// A workspace runs commands nobody has agreed to (`--yes`).
    Untrusted,
    /// The user said no.
    Declined,
    /// The daemon couldn't open a workspace.
    Open,
    NoHome,
    NoCwd,
}

impl Code {
    fn as_str(self) -> &'static str {
        match self {
            Self::Daemon => "daemon",
            Self::NotRunning => "not_running",
            Self::Version => "version",
            Self::NoPane => "no_pane",
            Self::NotFound => "not_found",
            Self::Invalid => "invalid",
            Self::Stale => "stale",
            Self::NoRepo => "no_repo",
            Self::Failed => "failed",
            Self::Unsupported => "unsupported",
            Self::Other => "other",
            Self::Timeout => "timeout",
            Self::Ended => "ended",
            Self::Exists => "exists",
            Self::Untrusted => "untrusted",
            Self::Declined => "declined",
            Self::Open => "open",
            Self::NoHome => "no_home",
            Self::NoCwd => "no_cwd",
        }
    }
}

impl From<ErrorCode> for Code {
    fn from(c: ErrorCode) -> Self {
        match c {
            ErrorCode::NotFound => Self::NotFound,
            ErrorCode::Invalid => Self::Invalid,
            ErrorCode::Stale => Self::Stale,
            ErrorCode::NoRepo => Self::NoRepo,
            ErrorCode::Failed => Self::Failed,
            ErrorCode::Unsupported => Self::Unsupported,
            ErrorCode::Other => Self::Other,
        }
    }
}

/// A failed command: usage (exit 2) or an error (exit 1).
#[derive(Debug)]
enum Fail {
    Usage(String),
    Error { code: Code, message: String },
}

impl From<io::Error> for Fail {
    fn from(e: io::Error) -> Self {
        Fail::Error {
            code: Code::Daemon,
            message: e.to_string(),
        }
    }
}

fn usage(m: impl Into<String>) -> Fail {
    Fail::Usage(m.into())
}

fn error(code: impl Into<Code>, m: impl Into<String>) -> Fail {
    Fail::Error {
        code: code.into(),
        message: m.into(),
    }
}

type Out = Result<Option<Value>, Fail>;

/// Run the command line `args` (after the program name). Returns the exit code.
pub fn run(args: Vec<OsString>) -> i32 {
    let args: Vec<String> = args
        .into_iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    match dispatch(&args) {
        Ok(Some(v)) => {
            println!("{v}");
            0
        }
        Ok(None) => 0,
        Err(Fail::Usage(m)) => {
            if !m.is_empty() {
                eprintln!("kibann: {m}\n");
            }
            eprintln!("{}", args::usage_text());
            2
        }
        Err(Fail::Error { code, message }) => {
            eprintln!(
                "{}",
                json!({"error": {"code": code.as_str(), "message": message}})
            );
            1
        }
    }
}

fn dispatch(args: &[String]) -> Out {
    if matches!(
        args.first().map(String::as_str),
        None | Some("help" | "--help" | "-h")
    ) {
        return Err(usage(""));
    }
    let (cmd, a) = args::parse(args)?;
    (cmd.run)(&a)
}

fn pane_id(p: PaneId) -> String {
    format!("p{p}")
}

fn tab_id(t: TabId) -> String {
    format!("t{t}")
}

fn made(p: Option<PaneId>, t: Option<TabId>) -> Value {
    json!({"id": p.map(pane_id), "tab": t.map(tab_id)})
}

fn connect() -> Result<Client, Fail> {
    let socket = sys::paths::socket_path(cfg!(debug_assertions));
    let client = Client::connect(&socket, |_| {}).map_err(|e| {
        error(
            Code::NotRunning,
            format!(
                "kibann isn't running (no daemon at {}: {e})",
                socket.display()
            ),
        )
    })?;
    let version = client.hello()?.version;
    if version != PROTOCOL_VERSION {
        return Err(error(
            Code::Version,
            format!(
                "the terminal service is from another version of Kibann (protocol {version}, \
                 this command {PROTOCOL_VERSION}); open Kibann to restart it"
            ),
        ));
    }
    Ok(client)
}

/// Fails unless `pane` is in the layout.
fn check_pane(c: &Client, pane: PaneId) -> Result<Layout, Fail> {
    let layout = c.layout()?;
    if layout.tab_of(pane).is_none() {
        return Err(error(Code::NotFound, format!("no pane {}", pane_id(pane))));
    }
    Ok(layout)
}
