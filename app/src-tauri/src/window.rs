//! The one window: shown again from the tray icon, the Dock, a
//! notification or a second launch; hidden to keep running.

use tauri::{AppHandle, Emitter, Manager};

/// Bring the window back (from the icon, the Dock or a notification).
pub fn show(app: &AppHandle) {
    if cfg!(debug_assertions) {
        eprintln!("kibann: window shown");
    }
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
    // An empty window (its last pane was closed) opens a shell.
    let _ = app.emit(crate::event::WINDOW_SHOWN, ());
}

/// Close the window but keep running (Cmd+Q on macOS).
#[cfg(target_os = "macos")]
pub fn hide(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let r = w.hide();
        if cfg!(debug_assertions) {
            eprintln!(
                "kibann: window hidden: {r:?}, visible now: {:?}",
                w.is_visible()
            );
        }
    }
}
