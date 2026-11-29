//! Saving: a workspace file made from the panes on screen.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

use proto::layout::{Layout, PaneId, TabId};
use proto::wire::PaneInfo;

use super::*;
/// Write a workspace the user saved (from what is open), and trust it as
/// opened from `cwd`: opening it again needn't ask about its commands.
pub fn save(path: &Path, text: &str, cwd: &Path) -> io::Result<()> {
    sys::fs::write_whole(path, text)?;
    let f = Found {
        name: String::new(),
        origin: Origin::File,
        path: Some(path.to_owned()),
        text: text.to_owned(),
    };
    match parse(&f, cwd) {
        Ok(t) => trust(path, &t),
        Err(_) => Ok(()),
    }
}

/// Programs not worth starting again when a workspace is opened: pagers and
/// viewers, Kibann's own, and shells (a shell in a shell is just a shell).
const NOT_SAVED: &[&str] = &[
    "less",
    "more",
    "most",
    "man",
    "kibann",
    "kibannd",
    "sh",
    "bash",
    "zsh",
    "fish",
    "dash",
    "nu",
    "pwsh",
    "powershell",
    "cmd",
];

/// One argument as a POSIX shell reads it.
fn shell_word(a: &str) -> String {
    if !a.is_empty()
        && a.chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./:=@%+,".contains(c))
    {
        a.to_owned()
    } else {
        format!("'{}'", a.replace('\'', r"'\''"))
    }
}

/// `argv` as a POSIX shell command line.
pub fn shell_line(argv: &[String]) -> String {
    shell_words(argv)
}

pub(super) fn shell_words(argv: &[String]) -> String {
    argv.iter()
        .map(|a| shell_word(a))
        .collect::<Vec<_>>()
        .join(" ")
}

/// The command line that starts again what runs in `p`, if anything.
/// Programs by their name rather than their path; agents by their name
/// alone (what they were asked last isn't worth asking again).
pub fn saved_command(p: &PaneInfo) -> Option<String> {
    if let Some(agent) = &p.agent {
        return Some(agent.clone());
    }
    let argv = p.program.as_ref()?;
    let name = Path::new(argv.first()?)
        .file_name()?
        .to_string_lossy()
        .trim_start_matches('-')
        .to_owned();
    // `kibann watch` is worth starting again; its other commands (the
    // diff viewer) aren't.
    let watch =
        matches!(name.as_str(), "kibann" | "kibannd") && argv.get(1).is_some_and(|a| a == "watch");
    if watch {
        let mut words = vec!["kibann".to_owned()];
        words.extend(argv[1..].iter().cloned());
        return Some(shell_words(&words));
    }
    if name.is_empty() || NOT_SAVED.contains(&name.as_str()) {
        return None;
    }
    let mut words = vec![name];
    words.extend(argv[1..].iter().cloned());
    Some(shell_words(&words))
}

/// Whether `name` can be a workspace the user keeps (a file's name in
/// their workspaces folder).
pub fn is_name(name: &str) -> bool {
    !(name.is_empty() || name.starts_with('.') || name.contains(['/', '\\']))
}

/// Where the user's workspace `name` is kept; `None` with no home
/// directory.
pub fn user_file(name: &str) -> Option<PathBuf> {
    Some(sys::paths::workspaces_dir()?.join(format!("{name}.toml")))
}

/// What to save, and how.
pub struct SaveSpec<'a> {
    pub name: Option<&'a str>,
    /// Only this tab; else every tab.
    pub tab: Option<TabId>,
    /// Directories under this one are written relative to it.
    pub relative_to: Option<&'a Path>,
}

/// The tabs on screen as a workspace file.
pub fn snapshot(
    layout: &Layout,
    panes: &[PaneInfo],
    spec: &SaveSpec<'_>,
) -> Result<String, String> {
    let tabs: Vec<_> = layout
        .tabs
        .iter()
        .filter(|t| spec.tab.is_none_or(|id| t.id == id))
        .collect();
    if tabs.is_empty() {
        return Err(match spec.tab {
            Some(t) => format!("no tab t{t}"),
            None => "there are no tabs to save".into(),
        });
    }
    let info: HashMap<PaneId, SavePane> = panes
        .iter()
        .map(|p| {
            (
                p.id,
                SavePane {
                    cwd: p.cwd.clone(),
                    command: saved_command(p),
                },
            )
        })
        .collect();
    let save: Vec<SaveTab<'_>> = tabs
        .iter()
        .map(|t| SaveTab {
            title: t.title.as_deref(),
            tree: &t.tree,
            focused: t.focused,
        })
        .collect();
    let active = tabs
        .iter()
        .position(|t| Some(t.id) == layout.active)
        .unwrap_or(0);
    let home = sys::paths::home_dir();
    Ok(write(
        &save,
        &info,
        &SaveOptions {
            name: spec.name,
            active,
            relative_to: spec.relative_to,
            home: home.as_deref(),
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(program: Option<&[&str]>, agent: Option<&str>) -> PaneInfo {
        PaneInfo {
            id: 1,
            tab: 1,
            title: String::new(),
            cwd: None,
            agent: agent.map(str::to_owned),
            state: None,
            git: None,
            program: program.map(|p| p.iter().map(|s| (*s).to_owned()).collect()),
            shell: None,
        }
    }

    #[test]
    fn what_a_pane_saves_as() {
        assert_eq!(saved_command(&info(None, None)), None);
        assert_eq!(
            saved_command(&info(Some(&["/opt/homebrew/bin/htop", "-d", "10"]), None)).as_deref(),
            Some("htop -d 10")
        );
        assert_eq!(
            saved_command(&info(Some(&["npm", "run", "dev server", "it's"]), None)).as_deref(),
            Some(r"npm run 'dev server' 'it'\''s'")
        );
        assert_eq!(saved_command(&info(Some(&["less", "x"]), None)), None);
        assert_eq!(
            saved_command(&info(
                Some(&["/x/kibannd", "watch", "5", "--", "git", "status"]),
                None
            ))
            .as_deref(),
            Some("kibann watch 5 -- git status")
        );
        assert_eq!(
            saved_command(&info(
                Some(&["kibann", "pane", "diff", "p1", "--view"]),
                None
            )),
            None
        );
        assert_eq!(saved_command(&info(Some(&["-zsh"]), None)), None);
        assert_eq!(
            saved_command(&info(
                Some(&["node", "/x/claude-code/cli.js", "fix it"]),
                Some("claude")
            ))
            .as_deref(),
            Some("claude")
        );
    }
}
