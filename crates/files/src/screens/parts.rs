//! Parts: reading a part's manifest, listing them, and what each may do.

use std::io;
use std::path::Path;

use super::*;

/// The part `name`'s manifest and where it is.
pub fn part(name: &str) -> Result<(PartManifest, Origin), String> {
    if !valid_name(name) {
        return Err(format!(
            "{name:?} can't be a part's name (lowercase letters, digits and dashes)"
        ));
    }
    if NATIVE_PARTS.iter().any(|(n, _)| *n == name) {
        return Err(format!("{name} is drawn by Kibann, not a page"));
    }
    let (text, origin, file) =
        if let Some(d) = user_folder(sys::paths::parts_dir(), name, "part.json") {
            let file = d.join("part.json");
            let text =
                std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
            (text, Origin::User(d), file.to_string_lossy().into_owned())
        } else if let Some(t) = builtin_text(&format!("parts/{name}/part.json")) {
            (
                t.to_owned(),
                Origin::Builtin,
                format!("part {name} (built in)"),
            )
        } else {
            return Err(format!(
                "no part named {name} (kibann screen parts lists them)"
            ));
        };
    let m: PartManifest = serde_json::from_str(&text).map_err(|e| {
        let msg = e.to_string();
        let msg = msg.rfind(" at line ").map_or(&*msg, |i| &msg[..i]);
        format!("{file}:{}:{}: {msg}", e.line(), e.column())
    })?;
    for p in &m.permissions.exec {
        if !valid_program(p) {
            return Err(format!(
                "{file}: exec lists {p:?}; name programs (git), not paths or commands"
            ));
        }
    }
    for h in &m.permissions.net {
        if !valid_host(h) {
            return Err(format!(
                "{file}: net lists {h:?}; name hosts (api.github.com, *.example.com)"
            ));
        }
    }
    let has_page = match &origin {
        Origin::User(d) => d.join("index.html").is_file(),
        Origin::Builtin => builtin_file(&format!("parts/{name}/index.html")).is_some(),
    };
    if !has_page {
        return Err(format!("part {name} has no index.html"));
    }
    Ok((m, origin))
}

/// Every part: Kibann's own, the user's, then the built-in web parts they
/// don't replace. `(name, about, builtin)`.
pub fn list_parts() -> Vec<(String, Option<String>, bool)> {
    let mut out: Vec<(String, Option<String>, bool)> = NATIVE_PARTS
        .iter()
        .map(|(n, a)| ((*n).to_owned(), Some((*a).to_owned()), true))
        .collect();
    let mut seen = HashSet::new();
    if let Some(dir) = sys::paths::parts_dir()
        && let Ok(entries) = std::fs::read_dir(&dir)
    {
        let mut names: Vec<String> = entries
            .flatten()
            .filter(|e| e.path().join("part.json").is_file())
            .filter_map(|e| e.file_name().to_str().map(str::to_owned))
            .filter(|n| valid_name(n))
            .collect();
        names.sort();
        for n in names {
            let about = part(&n).ok().and_then(|(m, _)| m.about);
            seen.insert(n.clone());
            out.push((n, about, false));
        }
    }
    for n in builtin_names("parts", "part.json") {
        if !seen.contains(n) {
            let about = part(n).ok().and_then(|(m, _)| m.about);
            out.push((n.to_owned(), about, true));
        }
    }
    out
}

fn valid_program(p: &str) -> bool {
    !p.is_empty()
        && p.len() <= 64
        && p.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '+'))
        && !p.starts_with('.')
}

fn valid_host(h: &str) -> bool {
    let h = h.strip_prefix("*.").unwrap_or(h);
    !h.is_empty()
        && h.len() <= 253
        && h.contains('.')
        && h.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.')
}

/// What the part may do: everything its manifest asks for when it's
/// Kibann's or the user agreed to exactly those permissions, else nothing.
pub fn granted(origin: &Origin, m: &PartManifest) -> Permissions {
    if m.permissions.is_empty() || needs_asking(origin, m).is_none() {
        m.permissions.clone()
    } else {
        Permissions::default()
    }
}

/// What to ask before the part may do what it asks for: one line each.
/// `None` when nothing needs asking (it asks for nothing, it's built in,
/// or the user agreed to exactly these).
pub fn needs_asking(origin: &Origin, m: &PartManifest) -> Option<Vec<String>> {
    let Origin::User(dir) = origin else {
        return None;
    };
    if m.permissions.is_empty() {
        return None;
    }
    let agreed = sys::paths::trusted_file()
        .is_some_and(|store| crate::trust::part_agreed(&store, dir, &m.permissions));
    if agreed {
        return None;
    }
    Some(m.permissions.describe())
}

/// Remember that the part in `dir` may do what `m` asks.
pub fn trust(dir: &Path, m: &PartManifest) -> io::Result<()> {
    match sys::paths::trusted_file() {
        Some(store) => crate::trust::agree_part(&store, dir, &m.permissions),
        None => Ok(()),
    }
}
