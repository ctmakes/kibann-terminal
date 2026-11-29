//! `kibann screen ...`: the screens and parts the window can show.

use serde_json::{Value, json};

use crate::args::Args;
use crate::{Code, Fail, Out, error, usage};

/// A new part's page (`kibann screen part NAME`).
const PART_PAGE: &str = include_str!("../../../parts/template.html");

pub fn list(_: &Args) -> Out {
    Ok(Some(json!({"screens": files::screens::list()})))
}

fn one_name<'a>(a: &'a Args, what: &str) -> Result<&'a str, Fail> {
    match a.pos.as_slice() {
        [n] => Ok(n),
        [] => Err(usage(format!("give the {what} a name"))),
        _ => Err(usage(format!("give one {what} name"))),
    }
}

pub fn check(a: &Args) -> Out {
    let name = match a.pos.as_slice() {
        [] => current_screen(),
        [n] => n.clone(),
        _ => return Err(usage("give one screen name")),
    };
    let (screen, origin) = files::screens::read(&name).map_err(|e| error(Code::Invalid, e))?;
    let parts: Vec<Value> = files::screens::parts_of(&screen)
        .into_iter()
        .filter_map(|p| {
            let (m, o) = files::screens::part(&p).ok()?;
            let path = match &o {
                files::screens::Origin::User(d) => Some(d.clone()),
                files::screens::Origin::Builtin => None,
            };
            Some(json!({
                "name": p,
                "about": m.about,
                "builtin": path.is_none(),
                "path": path,
                "permissions": m.permissions,
                "asks": files::screens::needs_asking(&o, &m).unwrap_or_default(),
            }))
        })
        .collect();
    let path = match origin {
        files::screens::Origin::User(d) => Some(d.join("screen.json")),
        files::screens::Origin::Builtin => None,
    };
    Ok(Some(json!({
        "name": name,
        "about": screen.about,
        "builtin": path.is_none(),
        "path": path,
        "parts": parts,
    })))
}

/// The config file's `screen`, or the default.
fn current_screen() -> String {
    files::config::read_settings().0.screen
}

pub fn use_screen(a: &Args) -> Out {
    let name = one_name(a, "screen")?;
    files::screens::read(name).map_err(|e| error(Code::Invalid, e))?;
    let file = files::config::config_file()
        .ok_or_else(|| error(Code::NoHome, "no home directory for the config file"))?;
    let values: Vec<String> = if name == files::config::DEFAULT_SCREEN {
        Vec::new()
    } else {
        vec![name.to_owned()]
    };
    files::config::save_values("screen", &values).map_err(|e| error(Code::Invalid, e))?;
    Ok(Some(json!({"screen": name, "config": file})))
}

pub fn new(a: &Args) -> Out {
    let name = one_name(a, "screen")?;
    let from = a.get("--from").unwrap_or(files::config::DEFAULT_SCREEN);
    let dir =
        files::screens::copy(from, name, a.has("--force")).map_err(|e| error(Code::Invalid, e))?;
    Ok(Some(
        json!({"screen": name, "path": dir.join("screen.json")}),
    ))
}

pub fn parts(_: &Args) -> Out {
    let parts: Vec<Value> = files::screens::list_parts()
        .into_iter()
        .map(|(name, about, builtin)| json!({"name": name, "about": about, "builtin": builtin}))
        .collect();
    Ok(Some(json!({"parts": parts})))
}

pub fn part(a: &Args) -> Out {
    let name = one_name(a, "part")?;
    let dir = match a.get("--from") {
        Some(from) => files::screens::copy_part(from, name, a.has("--force"))
            .map_err(|e| error(Code::Invalid, e))?,
        None => {
            if !files::config::valid_name(name)
                || files::screens::NATIVE_PARTS.iter().any(|(n, _)| *n == name)
            {
                return Err(error(
                    Code::Invalid,
                    format!("{name:?} can't be a part's name"),
                ));
            }
            let dir = sys::paths::parts_dir()
                .ok_or_else(|| error(Code::NoHome, "no home directory for the parts folder"))?
                .join(name);
            if dir.join("part.json").exists() && !a.has("--force") {
                return Err(error(
                    Code::Exists,
                    format!(
                        "{} exists (--force replaces it)",
                        dir.join("part.json").display()
                    ),
                ));
            }
            std::fs::create_dir_all(&dir)?;
            std::fs::write(
                dir.join("part.json"),
                "{\n  \"about\": \"What this part shows\",\n  \"permissions\": {}\n}\n",
            )?;
            std::fs::write(dir.join("index.html"), PART_PAGE)?;
            dir
        }
    };
    Ok(Some(json!({"part": name, "path": dir})))
}

pub fn api(_: &Args) -> Out {
    print!(
        "{}",
        String::from_utf8_lossy(
            files::screens::builtin_file("parts/kibann.d.ts").unwrap_or_default()
        )
    );
    Ok(None)
}
