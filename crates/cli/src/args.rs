//! The command table's types, and the parser and usage built from it.

use std::time::Duration;

use proto::layout::PaneId;

use crate::{COMMANDS, Code, Fail, Out, error, usage};

/// Whether a command is for a pane (P on the command line).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pane {
    No,
    Need,
    /// Without P, the calling pane.
    Optional,
}

/// A command: what it takes, what usage says about it, and what runs it.
pub struct Cmd {
    pub noun: &'static str,
    /// Empty for a command that is just its noun (`watch`).
    pub verb: &'static str,
    pub pane: Pane,
    /// The positional arguments after P, as usage shows them.
    pub args: &'static str,
    /// The options, each with the name of its value if it takes one.
    pub flags: &'static [(&'static str, Option<&'static str>)],
    /// How usage shows the options, where that isn't each in brackets in
    /// turn (alternatives, required ones). A line break continues the
    /// synopsis under the command's arguments.
    pub shown: Option<&'static str>,
    /// More ways to call it, as usage shows them: the line after noun and
    /// verb, and what it does.
    pub also: &'static [(&'static str, &'static str)],
    /// Takes its arguments as they are, none of them options.
    pub raw: bool,
    /// What it does, for usage, broken into lines.
    pub help: &'static str,
    pub run: fn(&Args) -> Out,
}

impl Cmd {
    pub const fn new(
        noun: &'static str,
        verb: &'static str,
        run: fn(&Args) -> Out,
        help: &'static str,
    ) -> Self {
        Self {
            noun,
            verb,
            pane: Pane::No,
            args: "",
            flags: &[],
            shown: None,
            also: &[],
            raw: false,
            help,
            run,
        }
    }

    pub const fn pane(mut self, pane: Pane) -> Self {
        self.pane = pane;
        self
    }

    pub const fn args(mut self, args: &'static str) -> Self {
        self.args = args;
        self
    }

    pub const fn flags(mut self, flags: &'static [(&'static str, Option<&'static str>)]) -> Self {
        self.flags = flags;
        self
    }

    pub const fn shown(mut self, shown: &'static str) -> Self {
        self.shown = Some(shown);
        self
    }

    pub const fn also(mut self, also: &'static [(&'static str, &'static str)]) -> Self {
        self.also = also;
        self
    }

    pub const fn raw(mut self) -> Self {
        self.raw = true;
        self
    }

    /// `noun verb`, or just the noun.
    fn name(&self) -> String {
        if self.verb.is_empty() {
            self.noun.to_owned()
        } else {
            format!("{} {}", self.noun, self.verb)
        }
    }

    /// Whether option `name` is the command's, and the name of its value
    /// if it takes one.
    fn flag(&self, name: &str) -> Option<Option<&'static str>> {
        if name == "--current" && self.pane != Pane::No {
            return Some(None);
        }
        self.flags.iter().find(|(n, _)| *n == name).map(|(_, v)| *v)
    }

    /// The command's first line in usage, without what it does.
    fn synopsis(&self) -> String {
        let pane = match self.pane {
            Pane::No => "",
            Pane::Need => "P",
            Pane::Optional => "[P]",
        };
        let flags = match self.shown {
            Some(s) => s.to_owned(),
            None => self
                .flags
                .iter()
                .map(|(n, v)| match v {
                    Some(v) => format!("[{n} {v}]"),
                    None => format!("[{n}]"),
                })
                .collect::<Vec<_>>()
                .join(" "),
        };
        [self.name().as_str(), pane, self.args, &flags]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// The column usage shows what each command does at.
const HELP_COLUMN: usize = 36;

/// Usage: every command in the table, then what P is.
pub fn usage_text() -> String {
    let mut out = String::from("usage: kibann <command>\n\n");
    for c in COMMANDS {
        entry(&mut out, c, &c.synopsis(), c.help);
        for (line, help) in c.also {
            entry(&mut out, c, &format!("{} {line}", c.name()), help);
        }
    }
    out.push_str(
        "\nP is a pane id like p3, or --current (this pane, from $KIBANN_PANE).\n\
         Without P where one is optional, the calling pane is used.",
    );
    out
}

/// One usage entry: the synopsis, and what it does from [`HELP_COLUMN`],
/// beside the synopsis's last line if there's room.
fn entry(out: &mut String, c: &Cmd, synopsis: &str, help: &str) {
    let under = " ".repeat(2 + c.name().len() + 1);
    let mut lines: Vec<String> = synopsis
        .split('\n')
        .enumerate()
        .map(|(i, l)| format!("{}{l}", if i == 0 { "  " } else { &under }))
        .collect();
    let mut help = help.lines();
    if let Some(last) = lines.last_mut()
        && last.len() + 2 <= HELP_COLUMN
        && let Some(h) = help.next()
    {
        *last = format!("{last:HELP_COLUMN$}{h}");
    }
    for l in lines {
        out.push_str(&l);
        out.push('\n');
    }
    for h in help {
        out.push_str(&format!("{:HELP_COLUMN$}{h}\n", ""));
    }
}

/// A command line, parsed for its command.
pub struct Args {
    /// The positional arguments, P taken out.
    pub pos: Vec<String>,
    flags: Vec<(String, Option<String>)>,
    /// Whether and how the command takes P.
    takes: Pane,
    /// P as given, if it was.
    pane: Option<String>,
}

/// The command `args` names, and its arguments parsed. Options not the
/// command's are a usage error.
pub fn parse(args: &[String]) -> Result<(&'static Cmd, Args), Fail> {
    let (cmd, rest) = find(args)?;
    Ok((cmd, Args::parse(cmd, rest)?))
}

/// The command `args` names, and the arguments after its name.
fn find(args: &[String]) -> Result<(&'static Cmd, &[String]), Fail> {
    let noun = args.first().map(String::as_str).unwrap_or_default();
    let verb = args.get(1).map(String::as_str);
    if let Some(c) = COMMANDS
        .iter()
        .find(|c| c.noun == noun && c.verb.is_empty())
    {
        return Ok((c, &args[1..]));
    }
    COMMANDS
        .iter()
        .find(|c| c.noun == noun && Some(c.verb) == verb)
        .map(|c| (c, &args[2..]))
        .ok_or_else(|| {
            usage(format!(
                "unknown command: {noun}{}",
                verb.map(|v| format!(" {v}")).unwrap_or_default()
            ))
        })
}

impl Args {
    fn parse(cmd: &Cmd, args: &[String]) -> Result<Self, Fail> {
        let mut a = Self {
            pos: Vec::new(),
            flags: Vec::new(),
            takes: cmd.pane,
            pane: None,
        };
        if cmd.raw {
            a.pos = args.to_vec();
            return Ok(a);
        }
        let mut it = args.iter();
        while let Some(arg) = it.next() {
            if arg == "--" {
                a.pos.extend(it.by_ref().cloned());
                continue;
            }
            if !arg.starts_with("--") {
                a.pos.push(arg.clone());
                continue;
            }
            let (k, v) = match arg.split_once('=') {
                Some((k, v)) => (k, Some(v.to_owned())),
                None => (arg.as_str(), None),
            };
            let Some(valued) = cmd.flag(k) else {
                return Err(usage(format!("unknown option {k}")));
            };
            let v = match (v, valued) {
                (None, Some(_)) => Some(
                    it.next()
                        .ok_or_else(|| usage(format!("{k} needs a value")))?
                        .clone(),
                ),
                (v, _) => v,
            };
            a.flags.push((k.to_owned(), v));
        }
        if cmd.pane != Pane::No
            && !a.has("--current")
            && a.pos
                .first()
                .is_some_and(|p| p.starts_with('p') || p.parse::<u32>().is_ok())
        {
            a.pane = Some(a.pos.remove(0));
        }
        Ok(a)
    }

    pub fn has(&self, name: &str) -> bool {
        self.flags.iter().any(|(k, _)| k == name)
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        self.flags
            .iter()
            .rev()
            .find(|(k, _)| k == name)
            .and_then(|(_, v)| v.as_deref())
    }

    pub fn millis(&self, default: u64) -> Result<Duration, Fail> {
        match self.get("--timeout") {
            Some(v) => v
                .parse()
                .map(Duration::from_millis)
                .map_err(|_| usage("--timeout takes milliseconds")),
            None => Ok(Duration::from_millis(default)),
        }
    }

    /// The pane the command is for: P, `--current`, or the calling pane
    /// where P is optional.
    pub fn pane(&self) -> Result<PaneId, Fail> {
        if self.has("--current") {
            return current_pane();
        }
        match &self.pane {
            Some(p) => parse_pane(p),
            None if self.takes == Pane::Optional => current_pane(),
            None => Err(usage("which pane? give an id like p3, or --current")),
        }
    }
}

/// `p3` or `3`.
pub fn parse_pane(s: &str) -> Result<PaneId, Fail> {
    s.strip_prefix('p')
        .unwrap_or(s)
        .parse()
        .map_err(|_| usage(format!("not a pane id: {s}")))
}

pub fn current_pane() -> Result<PaneId, Fail> {
    let p = std::env::var("KIBANN_PANE").map_err(|_| {
        error(
            Code::NoPane,
            "not in a kibann pane ($KIBANN_PANE is not set)",
        )
    })?;
    parse_pane(&p)
}

#[cfg(test)]
pub fn parse_line(v: &[&str]) -> Result<Args, Fail> {
    let v: Vec<String> = v.iter().map(|s| s.to_string()).collect();
    parse(&v).map(|(_, a)| a)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments() {
        let a = parse_line(&["pane", "split", "p3", "--direction", "down", "--focus"]).unwrap();
        assert_eq!(a.pane().unwrap(), 3);
        assert_eq!(a.get("--direction"), Some("down"));
        assert!(a.has("--focus"));
        let a = parse_line(&["pane", "run", "12", "echo hi", "--timeout=50"]).unwrap();
        assert_eq!(a.pane().unwrap(), 12);
        assert_eq!(a.pos, vec!["echo hi"]);
        assert_eq!(a.millis(1).unwrap(), Duration::from_millis(50));
        assert!(parse_line(&["pane", "read", "p1", "--lines"]).is_err());
        let a = parse_line(&["watch", "2", "ls", "--color"]).unwrap();
        assert_eq!(a.pos, vec!["2", "ls", "--color"]);
    }

    #[test]
    fn only_the_commands_options() {
        let bad = |v: &[&str]| matches!(parse_line(v), Err(Fail::Usage(_)));
        assert!(bad(&["pane", "send", "p1", "x", "--wait"]));
        assert!(bad(&["pane", "list", "--all"]));
        assert!(bad(&["pane", "close", "p1", "--force"]));
        assert!(bad(&["skill", "show", "--claude"]));
        assert!(bad(&["workspace", "list", "--current"]));
        assert!(bad(&["pane", "nope"]));
        assert!(!bad(&["pane", "close", "--current"]));
    }

    /// Usage names each command's options, and only those.
    #[test]
    fn usage_matches_the_table() {
        for c in COMMANDS {
            assert!(!c.help.is_empty(), "{}", c.name());
            let mut text = c.synopsis();
            for (line, _) in c.also {
                text.push_str(&format!(" {line}"));
            }
            let named: Vec<&str> = text
                .split(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '-'))
                .filter(|w| w.starts_with("--") && w.len() > 2)
                .collect();
            for w in &named {
                assert!(c.flag(w).is_some(), "{}: usage shows {w}", c.name());
            }
            for (f, _) in c.flags {
                assert!(named.contains(f), "{}: usage hides {f}", c.name());
            }
            let same = COMMANDS
                .iter()
                .filter(|o| o.noun == c.noun && o.verb == c.verb)
                .count();
            assert_eq!(same, 1, "{} twice", c.name());
        }
    }
}
