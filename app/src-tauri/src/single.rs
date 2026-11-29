//! One copy of the app per user (Linux and Windows; macOS does this
//! itself): the first holds `<socket>.app`, beside the daemon's socket, and
//! a later one connects there, which shows the first's window, and ends.
//! Its own endpoint, not the daemon's: several apps may view one daemon.

use std::path::PathBuf;
use std::time::Duration;

use sys::endpoint::{Listener, connect};
use tauri::AppHandle;

pub enum Instance {
    /// This is the first: it listens (`None` where it can't, and runs
    /// anyway).
    First(Option<Listener>),
    /// Another copy runs, and was asked to show its window.
    Other,
}

fn path() -> PathBuf {
    let mut p = sys::paths::socket_path(cfg!(debug_assertions)).into_os_string();
    p.push(".app");
    p.into()
}

/// Become the one copy, or hand over to it.
pub fn take() -> Instance {
    let path = path();
    match Listener::bind(&path) {
        Ok(l) => Instance::First(Some(l)),
        Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => match connect(&path) {
            Ok(_) => Instance::Other,
            // Held but not answering: it's ending. Run without.
            Err(_) => Instance::First(None),
        },
        Err(e) => {
            eprintln!("kibann: single instance: {e}");
            Instance::First(None)
        }
    }
}

/// Show the window whenever another copy starts.
pub fn listen(app: &AppHandle, listener: Option<Listener>) {
    let Some(listener) = listener else {
        return;
    };
    let app = app.clone();
    std::thread::spawn(move || {
        loop {
            match listener.accept(Duration::from_secs(3600)) {
                Ok(Some(_)) => {
                    let app2 = app.clone();
                    let _ = app.run_on_main_thread(move || crate::window::show(&app2));
                }
                Ok(None) => {}
                Err(e) => {
                    eprintln!("kibann: single instance: {e}");
                    return;
                }
            }
        }
    });
}
