//! The desktop's notification server, on the session bus
//! (`org.freedesktop.Notifications`). A newer notification about a pane
//! replaces the one before; a click on one (its default action) shows the
//! pane.

use std::collections::HashMap;
use std::sync::Mutex;

use gio::glib::{ToVariant, Variant};
use tauri::AppHandle;

use crate::platform::{bus, call};

const DEST: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";

/// The server's id of the notification shown for each pane.
static SHOWN: Mutex<Option<HashMap<u32, u32>>> = Mutex::new(None);

fn shown<R>(f: impl FnOnce(&mut HashMap<u32, u32>) -> R) -> R {
    f(SHOWN
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_default())
}

/// Hear clicks. On the main thread: the bus calls back on the thread
/// that subscribed, through its main loop.
pub fn init(app: &AppHandle) {
    let Some(bus) = bus() else {
        return;
    };
    let app = app.clone();
    bus.signal_subscribe(
        Some(DEST),
        Some(DEST),
        Some("ActionInvoked"),
        Some(PATH),
        None,
        gio::DBusSignalFlags::NONE,
        move |_bus, _sender, _path, _iface, _signal, args| {
            let Some((id, action)) = args.get::<(u32, String)>() else {
                return;
            };
            let pane = shown(|s| s.iter().find(|(_, n)| **n == id).map(|(p, _)| *p));
            if action == "default"
                && let Some(pane) = pane
            {
                super::focus(&app, pane);
            }
        },
    );
}

pub fn show(pane: u32, title: String, body: String) {
    let replaces = shown(|s| s.get(&pane).copied()).unwrap_or(0);
    // The default action is a click on the notification itself.
    let actions = vec!["default", "Show"];
    let hints: HashMap<&str, Variant> = HashMap::new();
    let args = (
        "Kibann",
        replaces,
        "",
        title.as_str(),
        body.as_str(),
        actions,
        hints,
        -1i32,
    );
    match call(DEST, PATH, DEST, "Notify", args.to_variant(), "(u)") {
        Ok(v) => {
            if let Some((id,)) = v.get::<(u32,)>() {
                shown(|s| s.insert(pane, id));
            }
        }
        Err(e) => eprintln!("kibann: notification: {e}"),
    }
}
