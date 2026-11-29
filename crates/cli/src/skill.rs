//! `kibann skill ...`: the guides for agents, printed or installed where
//! each agent reads skills.

use serde_json::json;

use crate::args::Args;
use crate::{Code, Out, error, usage};

/// The agent guide, installed by `kibann skill install`.
const SKILL: &str = include_str!("../../../skills/kibann/SKILL.md");
/// The guide to workspace files, installed beside it.
const SKILL_WORKSPACES: &str = include_str!("../../../skills/kibann-workspaces/SKILL.md");

/// The guide to screens and parts.
const SKILL_SCREENS: &str = include_str!("../../../skills/kibann-screens/SKILL.md");

/// Every skill `kibann skill install` writes, by folder name.
const SKILLS: &[(&str, &str)] = &[
    ("kibann", SKILL),
    ("kibann-workspaces", SKILL_WORKSPACES),
    ("kibann-screens", SKILL_SCREENS),
];

pub fn show(a: &Args) -> Out {
    match a.pos.first().map(String::as_str) {
        None => print!("{SKILL}"),
        Some("workspaces") => print!("{SKILL_WORKSPACES}"),
        Some("screens") => print!("{SKILL_SCREENS}"),
        Some(o) => {
            return Err(usage(format!(
                "no skill {o}; there's workspaces and screens"
            )));
        }
    }
    Ok(None)
}

/// Where each agent reads skills, under `$HOME`, and who reads it.
/// OpenCode reads Claude Code's folder; Codex reads `~/.agents/skills`.
const SKILL_DIRS: &[(&str, &str, &[&str])] = &[
    ("claude", ".claude/skills", &["Claude Code", "OpenCode"]),
    ("codex", ".agents/skills", &["Codex"]),
];

/// The skill folders to write: the agents named with `--claude`, `--codex`
/// or `--opencode`, else Claude Code's folder (read by OpenCode too) and
/// Codex's when Codex is installed.
fn skill_targets(a: &Args, has_codex: bool) -> Vec<&'static str> {
    let named: Vec<&str> = [
        ("--claude", "claude"),
        ("--opencode", "claude"),
        ("--codex", "codex"),
    ]
    .iter()
    .filter(|(flag, _)| a.has(flag))
    .map(|&(_, dir)| dir)
    .collect();
    let mut want = if named.is_empty() {
        let mut all = vec!["claude"];
        if has_codex {
            all.push("codex");
        }
        all
    } else {
        named
    };
    want.dedup();
    want
}

/// Is `program` on `PATH`?
fn on_path(program: &str) -> bool {
    sys::paths::on_path(program).is_some()
}

pub fn install(a: &Args) -> Out {
    let home = sys::paths::home_dir()
        .ok_or_else(|| error(Code::NoHome, "the home directory isn't set"))?;
    let has_codex = on_path("codex") || home.join(".codex").is_dir();
    let mut installed = Vec::new();
    for key in skill_targets(a, has_codex) {
        let (_, rel, readers) = SKILL_DIRS.iter().find(|(k, ..)| *k == key).unwrap();
        for (name, text) in SKILLS {
            let dir = home.join(rel).join(name);
            std::fs::create_dir_all(&dir)?;
            let path = dir.join("SKILL.md");
            std::fs::write(&path, text)?;
            installed.push(json!({"path": path, "read_by": readers}));
        }
    }
    Ok(Some(json!({"installed": installed})))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::parse_line;

    #[test]
    fn skill_folders() {
        let parse = |v: &[&str]| parse_line(&[&["skill", "install"], v].concat()).unwrap();
        assert_eq!(skill_targets(&parse(&[]), false), ["claude"]);
        assert_eq!(skill_targets(&parse(&[]), true), ["claude", "codex"]);
        assert_eq!(skill_targets(&parse(&["--codex"]), false), ["codex"]);
        assert_eq!(skill_targets(&parse(&["--opencode"]), true), ["claude"]);
        assert_eq!(
            skill_targets(&parse(&["--claude", "--opencode"]), true),
            ["claude"]
        );
    }
}
