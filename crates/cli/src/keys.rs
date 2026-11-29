//! `kibann pane keys`: key names like `enter` or `ctrl+c`, pressed in a pane.

use proto::wire::ClientMsg;
use proto::{InputEvent, KeyAction, mods};
use serde_json::json;

use crate::args::Args;
use crate::{Fail, Out, check_pane, connect, usage};

pub fn press(a: &Args) -> Out {
    let pane = a.pane()?;
    if a.pos.is_empty() {
        return Err(usage("which keys?"));
    }
    let events = a
        .pos
        .iter()
        .map(|k| key_events(k))
        .collect::<Result<Vec<_>, _>>()?;
    let c = connect()?;
    check_pane(&c, pane)?;
    for event in events.into_iter().flatten() {
        c.send(&ClientMsg::Input { pane, event })?;
    }
    Ok(Some(json!({"ok": true})))
}

/// Press and release of a key like `enter`, `ctrl+c` or `shift+tab`.
fn key_events(spec: &str) -> Result<Vec<InputEvent>, Fail> {
    let lower = spec.to_ascii_lowercase();
    let mut parts: Vec<&str> = lower.split('+').collect();
    let name = parts.pop().unwrap_or_default();
    let mut m = 0u16;
    for p in parts {
        m |= match p {
            "ctrl" | "control" => mods::CTRL,
            "alt" | "opt" | "option" => mods::ALT,
            "shift" => mods::SHIFT,
            "cmd" | "super" | "meta" => mods::SUPER,
            _ => return Err(usage(format!("unknown modifier in {spec}"))),
        };
    }
    fn named(
        code: &str,
        key: &str,
        text: Option<&'static str>,
    ) -> (String, String, Option<&'static str>) {
        (code.to_owned(), key.to_owned(), text)
    }
    let (code, key, text) = match name {
        "enter" | "return" => named("Enter", "Enter", Some("\r")),
        "esc" | "escape" => named("Escape", "Escape", None),
        "tab" => named("Tab", "Tab", Some("\t")),
        "backspace" => named("Backspace", "Backspace", None),
        "delete" | "del" => named("Delete", "Delete", None),
        "space" => named("Space", " ", Some(" ")),
        "up" => named("ArrowUp", "ArrowUp", None),
        "down" => named("ArrowDown", "ArrowDown", None),
        "left" => named("ArrowLeft", "ArrowLeft", None),
        "right" => named("ArrowRight", "ArrowRight", None),
        "home" => named("Home", "Home", None),
        "end" => named("End", "End", None),
        "pageup" => named("PageUp", "PageUp", None),
        "pagedown" => named("PageDown", "PageDown", None),
        n if n.len() > 1
            && n.starts_with('f')
            && n[1..].parse::<u8>().is_ok_and(|i| (1..=12).contains(&i)) =>
        {
            let f = format!("F{}", &n[1..]);
            (f.clone(), f, None)
        }
        n if n.len() == 1 && n.as_bytes()[0].is_ascii_alphanumeric() => {
            let c = n.as_bytes()[0] as char;
            let code = if c.is_ascii_digit() {
                format!("Digit{c}")
            } else {
                format!("Key{}", c.to_ascii_uppercase())
            };
            let key = if m & mods::SHIFT != 0 {
                c.to_ascii_uppercase().to_string()
            } else {
                c.to_string()
            };
            let plain = m & (mods::CTRL | mods::ALT | mods::SUPER) == 0;
            let text = plain.then(|| key.clone());
            return Ok(press_release(code, key.clone(), text, m));
        }
        _ => return Err(usage(format!("unknown key {spec}"))),
    };
    let plain = m & (mods::CTRL | mods::ALT | mods::SUPER) == 0;
    Ok(press_release(
        code,
        key,
        text.filter(|_| plain).map(String::from),
        m,
    ))
}

fn press_release(code: String, key: String, text: Option<String>, m: u16) -> Vec<InputEvent> {
    let ev = |action, text| InputEvent::Key {
        action,
        code: code.clone(),
        key: key.clone(),
        text,
        mods: m,
        composing: false,
    };
    vec![ev(KeyAction::Press, text), ev(KeyAction::Release, None)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys() {
        let ev = key_events("ctrl+c").unwrap();
        assert!(matches!(
            &ev[0],
            InputEvent::Key { code, text: None, mods: m, action: KeyAction::Press, .. }
                if code == "KeyC" && *m == mods::CTRL
        ));
        let ev = key_events("Enter").unwrap();
        assert!(matches!(&ev[0], InputEvent::Key { text: Some(t), .. } if t == "\r"));
        assert!(key_events("f5").is_ok());
        assert!(key_events("hyper+x").is_err());
        assert!(key_events("nope").is_err());
    }
}
