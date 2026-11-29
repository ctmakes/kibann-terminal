//! System notifications: an agent waits or finished, in a pane the user
//! isn't looking at. A click on one brings the window forward and shows the
//! pane (its id is in the notification).
//!
//! macOS talks to User Notifications itself. The notification plugin there
//! goes through the old `NSUserNotification` API and, to report clicks,
//! keeps a thread and a main-thread timer per notification until it leaves
//! Notification Center; each timer asks the notification server for the
//! whole list twice a second and waits for the answer, so notifications the
//! user never clears pile up until the window stops responding. Here clicks
//! arrive through a delegate and nothing polls. Where User Notifications
//! can't be used (a binary outside an app bundle, as with `tauri dev`, or
//! an app it refuses, as an unsigned one may be) `osascript` shows them,
//! with no click reporting. Linux asks the notification server on the
//! session bus; Windows goes through the notification plugin.

use tauri::{AppHandle, Emitter};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;

/// Show the pane a clicked notification is about. A pane closed since
/// does nothing.
fn focus(app: &AppHandle, pane: u32) {
    crate::window::show(app);
    let _ = app.emit(crate::event::FOCUS_PANE, pane);
}

/// Through the plugin.
#[cfg(windows)]
fn show_plugin(app: &AppHandle, pane: u32, title: String, body: String) {
    use tauri_plugin_notification::NotificationExt;
    let r = app
        .notification()
        .builder()
        .id(i32::try_from(pane).unwrap_or(0))
        .title(title)
        .body(body)
        .show();
    if let Err(e) = r {
        eprintln!("kibann: notification: {e}");
    }
}

/// Get ready to report clicks (at startup).
pub fn init(app: &AppHandle) {
    #[cfg(target_os = "macos")]
    macos::init(app);
    #[cfg(target_os = "linux")]
    linux::init(app);
    #[cfg(windows)]
    {
        use tauri_plugin_notification::NotificationExt;
        let handle = app.clone();
        let _ = app.notification().on_action(move |done| {
            if done.action_id() != "tap" {
                return;
            }
            if let Some(n) = done.notification()
                && let Ok(pane) = u32::try_from(n.id())
            {
                focus(&handle, pane);
            }
        });
    }
}

/// Tell the user `title` / `body` about `pane`.
pub fn show(app: &AppHandle, pane: u32, title: String, body: String) {
    #[cfg(target_os = "macos")]
    {
        let _ = app;
        macos::show(pane, title, body);
    }
    #[cfg(target_os = "linux")]
    {
        let _ = app;
        linux::show(pane, title, body);
    }
    #[cfg(windows)]
    show_plugin(app, pane, title, body);
}
