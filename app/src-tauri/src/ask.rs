//! Questions for the user, shown by the page in its own modal rather than
//! in native dialogs: whether to restart the terminal service, quit and
//! end the shells, run a workspace's commands, allow a part. One that comes
//! before the page listens (at startup) waits until the page asks for it.
//! Nothing blocks while a question is open.

use std::sync::Mutex;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};

/// A question, as the page shows it.
#[derive(Debug, Clone, Serialize, ts_rs::TS)]
#[ts(export)]
pub struct Ask {
    pub id: u32,
    pub title: String,
    pub message: String,
    pub kind: AskKind,
    /// The button that says yes.
    pub ok: String,
    /// The one that says no; `None` for a notice with one button.
    pub cancel: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, ts_rs::TS)]
#[serde(rename_all = "lowercase")]
#[ts(export, rename = "AskKind")]
pub enum AskKind {
    Info,
    Warning,
    Error,
}

type Answer = Box<dyn FnOnce(&AppHandle, bool) + Send>;

/// The questions not answered yet.
#[derive(Default)]
pub struct Asks {
    next: Mutex<u32>,
    open: Mutex<Vec<(Ask, Answer)>>,
}

/// Ask; `answer` gets the reply (no for a window closed without one).
pub fn ask(
    app: &AppHandle,
    kind: AskKind,
    title: impl Into<String>,
    message: impl Into<String>,
    buttons: (&str, Option<&str>),
    answer: impl FnOnce(&AppHandle, bool) + Send + 'static,
) {
    let asks = app.state::<Asks>();
    let id = {
        let mut n = asks.next.lock().unwrap();
        *n += 1;
        *n
    };
    let q = Ask {
        id,
        title: title.into(),
        message: message.into(),
        kind,
        ok: buttons.0.to_owned(),
        cancel: buttons.1.map(str::to_owned),
    };
    asks.open
        .lock()
        .unwrap()
        .push((q.clone(), Box::new(answer)));
    crate::window::show(app);
    let _ = app.emit(crate::event::ASK, q);
}

/// [`ask`], waiting for the answer.
pub async fn ask_await(
    app: &AppHandle,
    kind: AskKind,
    title: impl Into<String>,
    message: impl Into<String>,
    buttons: (&str, Option<&str>),
) -> bool {
    let (tx, rx) = std::sync::mpsc::channel();
    ask(app, kind, title, message, buttons, move |_, yes| {
        let _ = tx.send(yes);
    });
    tauri::async_runtime::spawn_blocking(move || rx.recv().unwrap_or(false))
        .await
        .unwrap_or(false)
}

/// The questions waiting, oldest first (the page asks when it loads).
#[tauri::command]
pub fn ask_pending(asks: State<'_, Asks>) -> Vec<Ask> {
    asks.open
        .lock()
        .unwrap()
        .iter()
        .map(|(q, _)| q.clone())
        .collect()
}

/// The user's answer to question `id`.
#[tauri::command]
pub fn ask_answer(app: AppHandle, asks: State<'_, Asks>, id: u32, yes: bool) {
    let answer = {
        let mut open = asks.open.lock().unwrap();
        let Some(i) = open.iter().position(|(q, _)| q.id == id) else {
            return;
        };
        open.remove(i).1
    };
    answer(&app, yes);
}
