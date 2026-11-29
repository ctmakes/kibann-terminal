//! `xdg-open`, and the session bus (through gio, which GTK already links):
//! the file manager, the tray watcher, notifications.

use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::process::Command;
use std::sync::OnceLock;

use gio::DBusConnection;
use gio::glib::{Variant, VariantTy};
use gio::prelude::*;

/// The session bus; `None` without one (no desktop session).
pub fn bus() -> Option<&'static DBusConnection> {
    static BUS: OnceLock<Option<DBusConnection>> = OnceLock::new();
    BUS.get_or_init(|| gio::bus_get_sync(gio::BusType::Session, None::<&gio::Cancellable>).ok())
        .as_ref()
}

/// Call `method` of `iface` at `dest`/`path` and wait for the answer.
pub fn call(
    dest: &str,
    path: &str,
    iface: &str,
    method: &str,
    args: Variant,
    reply: &str,
) -> io::Result<Variant> {
    let bus = bus().ok_or_else(|| io::Error::other("no session bus"))?;
    bus.call_sync(
        Some(dest),
        path,
        iface,
        method,
        Some(&args),
        Some(VariantTy::new(reply).map_err(io::Error::other)?),
        gio::DBusCallFlags::NONE,
        5000,
        None::<&gio::Cancellable>,
    )
    .map_err(io::Error::other)
}

/// `xdg-open target`, reaped on a thread of its own (it can wait for the
/// app it starts).
fn xdg_open(target: &std::ffi::OsStr) -> io::Result<()> {
    let mut child = Command::new("xdg-open").arg(target).spawn()?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// In the browser, mail app and so on.
pub fn open_url(url: &str) -> io::Result<()> {
    xdg_open(url.as_ref())
}

/// With the file's default app (the file manager for a folder).
pub fn open_path(path: &Path) -> io::Result<()> {
    xdg_open(path.as_os_str())
}

/// In the text editor: what opens the file (a file with no extension is
/// plain text to xdg-open).
pub fn edit(path: &Path) -> io::Result<()> {
    open_path(path)
}

/// Selected in the file manager, not opened; its folder opened where the
/// file manager can't select.
pub fn reveal(path: &Path) -> io::Result<()> {
    let shown = call(
        "org.freedesktop.FileManager1",
        "/org/freedesktop/FileManager1",
        "org.freedesktop.FileManager1",
        "ShowItems",
        (vec![file_uri(path)], "").to_variant(),
        "()",
    );
    if shown.is_ok() {
        return Ok(());
    }
    open_path(path.parent().unwrap_or(path))
}

/// `file://` and the path, percent-escaped.
fn file_uri(path: &Path) -> String {
    let mut s = String::from("file://");
    for &b in path.as_os_str().as_bytes() {
        if b.is_ascii_alphanumeric() || b"/-._~".contains(&b) {
            s.push(b as char);
        } else {
            s.push_str(&format!("%{b:02X}"));
        }
    }
    s
}

/// Whether the desktop shows tray icons: something owns the
/// StatusNotifierWatcher name on the session bus (KDE, GNOME with the
/// AppIndicator extension, XFCE, Cinnamon, …). Asked each time, as the
/// tray can come and go; unknown counts as no.
pub fn has_tray() -> bool {
    call(
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "NameHasOwner",
        ("org.kde.StatusNotifierWatcher",).to_variant(),
        "(b)",
    )
    .ok()
    .and_then(|v| v.get::<(bool,)>())
    .is_some_and(|(owned,)| owned)
}

#[cfg(test)]
mod tests {
    #[test]
    fn file_uris_are_escaped() {
        assert_eq!(
            super::file_uri("/a b/ü#.txt".as_ref()),
            "file:///a%20b/%C3%BC%23.txt"
        );
    }
}
