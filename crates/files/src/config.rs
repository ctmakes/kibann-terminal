//! The config file: `~/.config/kibann/config` (or `$XDG_CONFIG_HOME/kibann`,
//! or `$KIBANN_CONFIG_DIR`), Ghostty syntax. Read and written the same way
//! by the app and the CLI: edits keep the other lines and replace the file
//! whole, so a reader never sees half of one.
//!
//!
//! ```text
//! theme = light:Kibann Light,dark:Nord   # or one name for both
//! font-family = Berkeley Mono
//! font-family = Symbols Nerd Font   # repeated: fallbacks, in order
//! font-size = 13
//! agent-notifications = false
//! keybind = super+shift+d=new_split:down   # repeated; see app/src/workspace/keybinds.ts
//! restore-layout = false
//! sidebar-preview = false
//! screen = board
//! ```

use std::path::PathBuf;

use proto::theme::{DEFAULT_DARK, DEFAULT_LIGHT, entries};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// The smallest and largest font size (CSS px), for the file and for zoom.
pub const FONT_SIZE_MIN: f64 = 6.0;
pub const FONT_SIZE_MAX: f64 = 72.0;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Settings {
    /// Fonts to try first, in order; the bundled font and system fallbacks
    /// come after them. Empty: the bundled font.
    pub font_family: Vec<String>,
    /// CSS px; `None`: the default.
    pub font_size: Option<f64>,
    /// Tell the user (a system notification) when an agent in a pane they
    /// aren't looking at waits for them or finishes.
    pub agent_notifications: bool,
    /// `keybind` lines' values in order (`trigger=action`, or `clear`),
    /// read by the app, which owns the shortcuts.
    pub keybind: Vec<String>,
    /// Reopen the tabs and splits (with fresh shells) after the sessions
    /// ended, as after a restart.
    pub restore_layout: bool,
    /// Keep running with the window closed, behind an icon in the menu
    /// bar, so agents can still notify. Off: closing the window quits the
    /// app (the shells keep running in the daemon either way).
    pub menu_bar_icon: bool,
    /// Hovering a pane's row in the sidebar shows the pane beside it.
    pub sidebar_preview: bool,
    /// The screen the window shows (`screens/NAME/`).
    pub screen: String,
    /// The theme for each appearance. The app resolves and sends the
    /// theme itself, so the web view doesn't get the choice.
    #[serde(skip)]
    #[ts(skip)]
    pub theme: ThemeChoice,
}

/// The screen shown when the config names none.
pub const DEFAULT_SCREEN: &str = "default";

/// Whether `name` can name a screen or a part: lowercase letters, digits
/// and dashes, starting with a letter or digit.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 48
        && !name.starts_with('-')
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            font_family: Vec::new(),
            font_size: None,
            agent_notifications: true,
            keybind: Vec::new(),
            restore_layout: true,
            menu_bar_icon: true,
            sidebar_preview: true,
            screen: DEFAULT_SCREEN.to_owned(),
            theme: ThemeChoice::default(),
        }
    }
}

impl Settings {
    /// The settings in a config file's text, and a message for each line
    /// that couldn't be used (the rest still apply). Other keys are left to
    /// their readers.
    pub fn parse(text: &str) -> (Self, Vec<String>) {
        let mut s = Self::default();
        let mut errors = Vec::new();
        for (n, k, v) in entries(text).flatten() {
            let bad = |what: &str| format!("line {n}: bad {what}: {v}");
            match k {
                // An empty value clears the list, as in Ghostty.
                "font-family" if v.is_empty() => s.font_family.clear(),
                "font-family" => {
                    if v.contains([';', '{', '}']) {
                        errors.push(bad("font-family"));
                    } else {
                        s.font_family.push(v.to_owned());
                    }
                }
                "font-size" => match v.parse::<f64>() {
                    Ok(x) if (FONT_SIZE_MIN..=FONT_SIZE_MAX).contains(&x) => s.font_size = Some(x),
                    _ => errors.push(bad("font-size")),
                },
                "agent-notifications" => match v {
                    "true" => s.agent_notifications = true,
                    "false" => s.agent_notifications = false,
                    _ => errors.push(bad("agent-notifications (true or false)")),
                },
                "keybind" if !v.is_empty() => s.keybind.push(v.to_owned()),
                "restore-layout" => match v {
                    "true" => s.restore_layout = true,
                    "false" => s.restore_layout = false,
                    _ => errors.push(bad("restore-layout (true or false)")),
                },
                "menu-bar-icon" => match v {
                    "true" => s.menu_bar_icon = true,
                    "false" => s.menu_bar_icon = false,
                    _ => errors.push(bad("menu-bar-icon (true or false)")),
                },
                "sidebar-preview" => match v {
                    "true" => s.sidebar_preview = true,
                    "false" => s.sidebar_preview = false,
                    _ => errors.push(bad("sidebar-preview (true or false)")),
                },
                "screen" if valid_name(v) => s.screen = v.to_owned(),
                "screen" => errors.push(bad("screen (a name: lowercase letters, digits, dashes)")),
                // The last valid line wins, as in Ghostty.
                "theme" => match ThemeChoice::parse(v) {
                    Some(c) => s.theme = c,
                    None => errors.push(bad("theme")),
                },
                _ => {}
            }
        }
        (s, errors)
    }
}

/// The keys Settings (the app's modal) may write. `theme` has its own
/// writer, and `keybind` is only edited by hand.
pub const SETTABLE: &[&str] = &[
    "agent-notifications",
    "menu-bar-icon",
    "restore-layout",
    "sidebar-preview",
    "screen",
    "font-family",
    "font-size",
];

/// Whether `values` can be written for `key` (a key Settings may write,
/// values the parser takes as they are).
pub fn check_values(key: &str, values: &[String]) -> Result<(), String> {
    if !SETTABLE.contains(&key) {
        return Err(format!("{key} can't be set here"));
    }
    if values.len() > 1 && key != "font-family" {
        return Err(format!("{key} takes one value"));
    }
    for v in values {
        if v.trim().is_empty() || v.trim() != v || v.contains(['\n', '\r', '"']) || v.contains(" #")
        {
            return Err(format!("bad {key}: {v:?}"));
        }
    }
    let text: String = values.iter().map(|v| format!("{key} = {v}\n")).collect();
    match Settings::parse(&text).1.into_iter().next() {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

/// `text` (a config file) with `key`'s lines replaced by `values`, one line
/// each, where the first of them was (or at the end). Everything else, and
/// comments, stay as they were. No values removes the key: its default.
pub fn set_config_values(text: &str, key: &str, values: &[String]) -> String {
    let mut out = Vec::new();
    let mut done = false;
    let new = || values.iter().map(|v| format!("{key} = {v}"));
    for l in text.lines() {
        let t = l.trim();
        let ours = !t.starts_with('#') && t.split_once('=').is_some_and(|(k, _)| k.trim() == key);
        if !ours {
            out.push(l.to_owned());
        } else if !done {
            out.extend(new());
            done = true;
        }
    }
    if !done {
        out.extend(new());
    }
    let mut s = out.join("\n");
    if !s.is_empty() {
        s.push('\n');
    }
    s
}

/// Which theme to use: one for both appearances, or one for each.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThemeChoice {
    pub light: String,
    pub dark: String,
}

impl Default for ThemeChoice {
    fn default() -> Self {
        Self {
            light: DEFAULT_LIGHT.into(),
            dark: DEFAULT_DARK.into(),
        }
    }
}

impl ThemeChoice {
    /// The value of a `theme =` line: `NAME` or `light:NAME,dark:NAME` (in
    /// either order; a side left out keeps the default).
    pub fn parse(value: &str) -> Option<Self> {
        let value = value.trim();
        if value.is_empty() {
            return None;
        }
        let has_sides = value
            .split(',')
            .any(|p| p.trim_start().starts_with("light:") || p.trim_start().starts_with("dark:"));
        if !has_sides {
            return Some(Self {
                light: value.into(),
                dark: value.into(),
            });
        }
        let mut c = Self::default();
        for part in value.split(',') {
            let part = part.trim();
            if let Some(n) = part.strip_prefix("light:") {
                c.light = n.trim().into();
            } else {
                c.dark = part.strip_prefix("dark:")?.trim().into();
            }
        }
        Some(c)
    }

    /// The value for a `theme =` line.
    pub fn to_value(&self) -> String {
        if self.light == self.dark {
            self.dark.clone()
        } else {
            format!("light:{},dark:{}", self.light, self.dark)
        }
    }

    pub fn for_appearance(&self, dark: bool) -> &str {
        if dark { &self.dark } else { &self.light }
    }
}

/// `text` with its `theme` line set to `choice`, keeping every other line
/// and comment; the line is added at the end if there is none.
pub fn set_config_theme(text: &str, choice: &ThemeChoice) -> String {
    set_config_values(text, "theme", &[choice.to_value()])
}

/// Where the config file and the user's themes live.
pub fn config_dir() -> Option<PathBuf> {
    sys::paths::config_dir()
}

pub fn config_file() -> Option<PathBuf> {
    config_dir().map(|d| d.join("config"))
}

fn text() -> String {
    config_file()
        .and_then(|f| std::fs::read_to_string(f).ok())
        .unwrap_or_default()
}

/// The config file's settings (the defaults without a file), and its
/// problems.
pub fn read_settings() -> (Settings, Vec<String>) {
    Settings::parse(&text())
}

/// Save `choice` to the config file, keeping its other lines.
pub fn save_choice(choice: &ThemeChoice) -> Result<(), String> {
    edit(|old| set_config_theme(old, choice))
}

/// Set `key` to `values` in the config file (Settings), keeping its other
/// lines. Only the keys Settings shows, with values the parser takes.
pub fn save_values(key: &str, values: &[String]) -> Result<(), String> {
    check_values(key, values)?;
    edit(|old| set_config_values(old, key, values))
}

/// Rewrite the config file with `change`, made if missing.
fn edit(change: impl FnOnce(&str) -> String) -> Result<(), String> {
    let file = config_file().ok_or("no home directory")?;
    let old = std::fs::read_to_string(&file).unwrap_or_default();
    sys::fs::write_whole(&file, &change(&old)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: &[&str]) -> Vec<String> {
        x.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn setting_values_keeps_the_rest() {
        let file = "# mine\nfont-family = A\ntheme = Nord\n# font-family = old\nfont-family = B # icons\nfont-size = 12\n";
        assert_eq!(
            set_config_values(file, "font-family", &v(&["X", "Y Mono"])),
            "# mine\nfont-family = X\nfont-family = Y Mono\ntheme = Nord\n# font-family = old\nfont-size = 12\n"
        );
        assert_eq!(
            set_config_values(file, "font-size", &v(&["14"])),
            "# mine\nfont-family = A\ntheme = Nord\n# font-family = old\nfont-family = B # icons\nfont-size = 14\n"
        );
        // A key not there yet goes at the end; none removes it.
        assert_eq!(
            set_config_values("theme = Nord", "menu-bar-icon", &v(&["false"])),
            "theme = Nord\nmenu-bar-icon = false\n"
        );
        assert_eq!(
            set_config_values(file, "font-family", &[]),
            "# mine\ntheme = Nord\n# font-family = old\nfont-size = 12\n"
        );
        assert_eq!(
            set_config_values("", "font-size", &v(&["13"])),
            "font-size = 13\n"
        );
        assert_eq!(set_config_values("", "font-size", &[]), "");
        // The result reads back as what was set.
        let (s, e) = Settings::parse(&set_config_values(
            file,
            "font-family",
            &v(&["X", "Y Mono"]),
        ));
        assert!(e.is_empty());
        assert_eq!(s.font_family, ["X", "Y Mono"]);
    }

    #[test]
    fn only_settable_keys_and_good_values() {
        assert!(check_values("menu-bar-icon", &v(&["false"])).is_ok());
        assert!(check_values("font-family", &v(&["JetBrains Mono", "Symbols Nerd Font"])).is_ok());
        assert!(check_values("font-size", &v(&["13.5"])).is_ok());
        assert!(check_values("font-size", &[]).is_ok());
        assert!(check_values("keybind", &v(&["clear"])).is_err());
        assert!(check_values("theme", &v(&["Nord"])).is_err());
        assert!(check_values("menu-bar-icon", &v(&["yes"])).is_err());
        assert!(check_values("font-size", &v(&["500"])).is_err());
        assert!(check_values("font-size", &v(&["12", "13"])).is_err());
        assert!(check_values("font-family", &v(&["A\nkeybind = clear"])).is_err());
        assert!(check_values("font-family", &v(&["A # b"])).is_err());
        assert!(check_values("font-family", &v(&[" "])).is_err());
    }

    #[test]
    fn parses_fonts_and_switches() {
        let (s, e) = Settings::parse(
            "# mine\ntheme = Nord\nfont-family = \"Berkeley Mono\"\nfont-family = Symbols Nerd Font # icons\nfont-size = 13.5\nagent-notifications = false\nkeybind = clear\nkeybind = super+d=new_split:down # mine\nrestore-layout = false\nmenu-bar-icon = false\nsidebar-preview = false\n",
        );
        assert!(e.is_empty(), "{e:?}");
        assert_eq!(s.font_family, ["Berkeley Mono", "Symbols Nerd Font"]);
        assert_eq!(s.font_size, Some(13.5));
        assert!(!s.agent_notifications);
        assert_eq!(s.keybind, ["clear", "super+d=new_split:down"]);
        assert!(!s.restore_layout);
        assert!(!s.menu_bar_icon);
        assert!(!s.sidebar_preview);
    }

    #[test]
    fn defaults_and_bad_lines() {
        assert_eq!(Settings::parse("").0, Settings::default());
        let (s, e) = Settings::parse(
            "font-size = huge\nfont-size = 200\nfont-family = A\nfont-family =\nfont-family = x{y}\nagent-notifications = yes\n",
        );
        assert_eq!(
            s,
            Settings::default(),
            "bad lines change nothing; empty clears"
        );
        assert_eq!(e.len(), 4, "{e:?}");
        assert!(e[0].starts_with("line 1: bad font-size"));
    }

    #[test]
    fn the_theme() {
        let text = "# mine\nfont-size = 13\ntheme = Nord\n# theme = old\ntheme = dark:Dracula\n";
        let (s, e) = Settings::parse(text);
        assert_eq!(
            (s.theme.light.as_str(), s.theme.dark.as_str()),
            ("Kibann Light", "Dracula")
        );
        assert!(e.is_empty());
        let (s, e) = Settings::parse("theme = Nord\ntheme = dark:X,purple:Y\n");
        assert_eq!(s.theme.dark, "Nord", "a bad line keeps the last good one");
        assert_eq!(e, ["line 2: bad theme: dark:X,purple:Y"]);
        // Read as every other key is: quotes and a comment after the value.
        let (s, e) = Settings::parse("theme = \"Nord\" # cold\n");
        assert_eq!(s.theme.dark, "Nord");
        assert!(e.is_empty());
    }

    #[test]
    fn theme_choices() {
        let both = ThemeChoice::parse("Dracula").unwrap();
        assert_eq!(
            (both.light.as_str(), both.dark.as_str()),
            ("Dracula", "Dracula")
        );
        assert_eq!(both.to_value(), "Dracula");
        let c = ThemeChoice::parse(" dark:Nord , light:Solarized Light ").unwrap();
        assert_eq!(c.for_appearance(true), "Nord");
        assert_eq!(c.for_appearance(false), "Solarized Light");
        assert_eq!(c.to_value(), "light:Solarized Light,dark:Nord");
        let one = ThemeChoice::parse("dark:Nord").unwrap();
        assert_eq!(one.light, DEFAULT_LIGHT);
        assert!(ThemeChoice::parse("dark:Nord,blue:X").is_none());
        assert!(ThemeChoice::parse("  ").is_none());
    }

    #[test]
    fn config_lines() {
        let text = "# mine\nfont-size = 13\ntheme = Nord\n# theme = old\ntheme = dark:Dracula\n";
        let choice = ThemeChoice {
            light: "A".into(),
            dark: "B".into(),
        };
        assert_eq!(
            set_config_theme(text, &choice),
            "# mine\nfont-size = 13\ntheme = light:A,dark:B\n# theme = old\n"
        );
        assert_eq!(set_config_theme("", &choice), "theme = light:A,dark:B\n");
        assert_eq!(
            set_config_theme("x = 1", &choice),
            "x = 1\ntheme = light:A,dark:B\n"
        );
    }
}
