//! Leaving the app: closing to the menu bar or tray (the shells keep
//! running in the daemon), quitting, or quitting and ending every shell.

// Windows has no tray yet, so no Quit that ends the shells.
#![cfg_attr(windows, allow(dead_code))]

use std::sync::Mutex;

use proto::wire::ClientMsg;
use tauri::{AppHandle, Manager};

use crate::link::Term;

/// Close the window and keep running where the menu-bar icon is on
/// (macOS; showing it again opens a shell), else quit: the last pane
/// closed, or Cmd+Q.
pub fn close_or_quit(app: &AppHandle) {
    #[cfg(target_os = "macos")]
    if crate::tray::enabled(app) {
        crate::window::hide(app);
        return;
    }
    app.exit(0);
}

/// End every shell and the daemon, then quit.
pub fn end_everything(app: &AppHandle) {
    if let Some(t) = app.try_state::<Term>() {
        let _ = t.send(ClientMsg::Shutdown);
    }
    app.exit(0);
}

/// Ask first when shells would end, then end everything (the tray menu's
/// Quit, and the app menu's).
pub fn ask_then_end(app: &AppHandle) {
    let open = app
        .try_state::<crate::link::Term>()
        .and_then(|t| t.client().ok()?.layout().ok())
        .map_or(0, |l| l.panes().len());
    if open == 0 {
        end_everything(app);
        return;
    }
    crate::ask::ask(
        app,
        crate::ask::AskKind::Warning,
        "Quit Kibann Terminal?",
        quit_text(open, restores(app)),
        ("Quit", Some("Cancel")),
        |app, quit| {
            if quit {
                end_everything(app);
            }
        },
    );
}

/// Whether the next start reopens the tabs and splits (`restore-layout`).
fn restores(app: &AppHandle) -> bool {
    app.state::<Mutex<files::config::Settings>>()
        .lock()
        .unwrap()
        .restore_layout
}

fn quit_text(open: usize, restores: bool) -> String {
    let what = if open == 1 {
        "This ends the open terminal and everything running in it".to_owned()
    } else {
        format!("This ends the {open} open terminals and everything running in them")
    };
    let next = if restores {
        "Next time, the tabs and splits reopen with fresh shells."
    } else {
        "Next time starts with a fresh shell."
    };
    format!(
        "{what}, including Claude Code sessions.\n\n{next} To keep the shells running, {KEEP} instead."
    )
}

/// How to leave and keep the shells.
const KEEP: &str = if cfg!(target_os = "macos") {
    "close the window or press ⌘Q"
} else {
    "close the window"
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quitting_says_what_ends() {
        assert_eq!(
            quit_text(1, true),
            "This ends the open terminal and everything running in it, including Claude Code \
             sessions.\n\nNext time, the tabs and splits reopen with fresh shells. To keep the \
             shells running, "
                .to_owned()
                + KEEP
                + " instead."
        );
        assert!(
            quit_text(3, false)
                .starts_with("This ends the 3 open terminals and everything running in them,")
        );
        assert!(quit_text(3, false).contains("Next time starts with a fresh shell."));
    }
}
