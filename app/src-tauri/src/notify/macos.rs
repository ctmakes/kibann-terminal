//! User Notifications, with clicks through a delegate; `osascript` where it
//! can't be used.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use block2::{DynBlock, RcBlock};
use objc2::rc::Retained;
use objc2::runtime::{Bool, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{AllocAnyThread, DefinedClass, define_class, msg_send};
use objc2_foundation::{NSBundle, NSError, NSString};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNMutableNotificationContent, UNNotification,
    UNNotificationDefaultActionIdentifier, UNNotificationPresentationOptions,
    UNNotificationRequest, UNNotificationResponse, UNUserNotificationCenter,
    UNUserNotificationCenterDelegate,
};
use tauri::AppHandle;

struct Ivars {
    app: AppHandle,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and the
    // delegate doesn't implement Drop.
    #[unsafe(super(NSObject))]
    #[name = "KibannNotificationDelegate"]
    #[ivars = Ivars]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl UNUserNotificationCenterDelegate for Delegate {
        /// With the app in front: show it anyway, since it's about a
        /// pane the user isn't looking at (another tab, say).
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn will_present(
            &self,
            _center: &UNUserNotificationCenter,
            _notification: &UNNotification,
            done: &DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
        ) {
            done.call((
                UNNotificationPresentationOptions::Banner | UNNotificationPresentationOptions::List,
            ));
        }

        /// A click on the notification (not on Close).
        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn did_receive(
            &self,
            _center: &UNUserNotificationCenter,
            response: &UNNotificationResponse,
            done: &DynBlock<dyn Fn()>,
        ) {
            // SAFETY: an immutable string constant of the framework.
            let default = unsafe { UNNotificationDefaultActionIdentifier };
            if &*response.actionIdentifier() == default {
                let id = response.notification().request().identifier().to_string();
                if let Some(pane) = pane_of(&id) {
                    super::focus(&self.ivars().app, pane);
                }
            }
            done.call(());
        }
    }
);

/// The center's delegate is a weak reference: this keeps it alive.
struct Kept(#[allow(dead_code)] Retained<Delegate>);
// SAFETY: the delegate is only read (its AppHandle, which is Send and
// Sync) and the class isn't main-thread-only.
unsafe impl Send for Kept {}
unsafe impl Sync for Kept {}
static DELEGATE: OnceLock<Kept> = OnceLock::new();

/// User Notifications refused this app: the plugin shows them from then on.
static REFUSED: AtomicBool = AtomicBool::new(false);

/// User Notifications needs an app bundle; without one getting its
/// center throws.
fn bundled() -> bool {
    let b = NSBundle::mainBundle();
    b.bundleIdentifier().is_some() && b.bundlePath().to_string().ends_with(".app")
}

pub fn init(app: &AppHandle) {
    if !bundled() {
        return;
    }
    let this = Delegate::alloc().set_ivars(Ivars { app: app.clone() });
    // SAFETY: NSObject's init, on a freshly allocated object.
    let delegate: Retained<Delegate> = unsafe { msg_send![super(this), init] };
    UNUserNotificationCenter::currentNotificationCenter()
        .setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    let _ = DELEGATE.set(Kept(delegate));
}

/// Without User Notifications: through AppleScript, which needs no
/// bundle and reports no clicks. The texts go in as arguments, so
/// nothing in them is read as script.
fn show_script(title: &str, body: &str) {
    let mut script = std::process::Command::new("/usr/bin/osascript");
    script
        .args(["-e", "on run argv", "-e"])
        .arg("display notification (item 2 of argv) with title (item 1 of argv)")
        .args(["-e", "end run", title, body])
        .stdout(std::process::Stdio::null());
    // Waited for on a thread of its own, so no zombie is left.
    std::thread::spawn(move || {
        if let Err(e) = script.status() {
            eprintln!("kibann: notification: {e}");
        }
    });
}

pub fn show(pane: u32, title: String, body: String) {
    if DELEGATE.get().is_none() || REFUSED.load(Ordering::Relaxed) {
        return show_script(&title, &body);
    }
    let content = UNMutableNotificationContent::new();
    content.setTitle(&NSString::from_str(&title));
    content.setBody(&NSString::from_str(&body));
    let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
        &NSString::from_str(&identifier(pane)),
        &content,
        None,
    );
    let center = UNUserNotificationCenter::currentNotificationCenter();
    // The first time this asks the user; after that it answers at once
    // with what they chose (in System Settings, too).
    let asked = RcBlock::new(move |granted: Bool, error: *mut NSError| {
        if granted.as_bool() {
            UNUserNotificationCenter::currentNotificationCenter()
                .addNotificationRequest_withCompletionHandler(&request, None);
        } else if !error.is_null() {
            // Not the user's choice: User Notifications won't take this
            // app (unsigned, say).
            // SAFETY: non-null, valid for the call.
            let e = unsafe { &*error };
            eprintln!(
                "kibann: notifications: {}; showing them without clicks",
                e.localizedDescription()
            );
            REFUSED.store(true, Ordering::Relaxed);
            show_script(&title, &body);
        }
    });
    center.requestAuthorizationWithOptions_completionHandler(UNAuthorizationOptions::Alert, &asked);
}

/// The notification's identifier names its pane, so a newer one about the
/// same pane replaces the one before instead of adding to the list.
fn identifier(pane: u32) -> String {
    format!("pane-{pane}")
}

fn pane_of(identifier: &str) -> Option<u32> {
    identifier.strip_prefix("pane-")?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_identifier_names_the_pane() {
        assert_eq!(pane_of(&identifier(7)), Some(7));
        assert_eq!(pane_of(&identifier(u32::MAX)), Some(u32::MAX));
        assert_eq!(pane_of("pane-"), None);
        assert_eq!(pane_of("7"), None);
        assert_eq!(pane_of("other-7"), None);
    }
}
