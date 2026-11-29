//! The link to the daemon: the one connection, which pane's channel each
//! frame goes to, reconnecting when the service ends, and the commands
//! that pass the page's messages on.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use client::{Client, ClientEvent};
use proto::layout::{Action, PaneId};
use proto::wire::{ClientMsg, Reply};
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::{AppHandle, Emitter, Manager, State};

use crate::looks::send_theme;
use crate::{event, service};

/// Where each attached session's frames go.
pub(crate) type Channels = Arc<Mutex<HashMap<PaneId, Channel>>>;

/// The connection to the daemon, which owns the sessions. None while there
/// is no service to use (see [`service`]).
#[derive(Default)]
pub(crate) struct Term {
    pub(crate) link: std::sync::RwLock<Option<Arc<Client>>>,
    pub(crate) channels: Channels,
    /// Connections made so far: each one's events know its number.
    pub(crate) made: AtomicU64,
    /// The number of the connection in use, 0 for none. Only its end means
    /// the service went away (not a replaced service's, nor a failed try's).
    pub(crate) live: AtomicU64,
}

impl Term {
    pub(crate) fn client(&self) -> Result<Arc<Client>, String> {
        self.link
            .read()
            .unwrap()
            .clone()
            .ok_or_else(|| "no terminal service".to_owned())
    }

    /// Use `client`, the connection [`events`] was last asked to handle.
    pub(crate) fn set(&self, client: Client) {
        *self.link.write().unwrap() = Some(Arc::new(client));
        self.live
            .store(self.made.load(Ordering::SeqCst), Ordering::SeqCst);
    }

    pub(crate) fn send(&self, msg: ClientMsg) -> Result<(), String> {
        self.client()?.send(&msg).map_err(|e| e.to_string())
    }
}

/// The handler for each new connection's events (see [`on_event`]).
pub(crate) fn events(app: &AppHandle) -> impl Fn() -> Box<dyn FnMut(ClientEvent) + Send> + use<> {
    let app = app.clone();
    move || {
        let term = app.state::<Term>();
        let me = term.made.fetch_add(1, Ordering::SeqCst) + 1;
        Box::new(on_event(app.clone(), term.channels.clone(), me))
    }
}

/// Frames go to their pane's channel as the JSON the daemon sent, without
/// being decoded here; layouts become `layout` events. `me`: this
/// connection's number (see [`Term::live`]).
pub(crate) fn on_event(
    app: AppHandle,
    channels: Channels,
    me: u64,
) -> impl FnMut(ClientEvent) + Send + 'static {
    move |event| match event {
        ClientEvent::Frame { pane, json } => {
            if let Some(ch) = channels.lock().unwrap().get(&pane) {
                let _ = ch.send(InvokeResponseBody::Json(json));
            }
        }
        ClientEvent::Layout(layout) => {
            let _ = app.emit(event::LAYOUT, layout);
        }
        ClientEvent::Status(panes) => {
            let _ = app.emit(event::AGENT_STATUS, panes);
        }
        ClientEvent::Git(panes) => {
            let _ = app.emit(event::PANE_GIT, panes);
        }
        // The daemon went away, and its shells with it: no panes are left.
        // The page clears them (without quitting, as when the last pane
        // closes), and a new service starts.
        ClientEvent::Disconnected => {
            let term = app.state::<Term>();
            if term
                .live
                .compare_exchange(me, 0, Ordering::SeqCst, Ordering::SeqCst)
                .is_err()
            {
                return;
            }
            *term.link.write().unwrap() = None;
            let _ = app.emit(event::SERVICE_LOST, ());
            let _ = app.emit(
                event::AGENT_STATUS,
                std::collections::BTreeMap::<u32, proto::status::PaneStatus>::new(),
            );
            let _ = app.emit(
                event::PANE_GIT,
                std::collections::BTreeMap::<u32, proto::git::PaneDir>::new(),
            );
            reconnect(app.clone());
        }
    }
}

/// Connect to a service again, starting one, sooner at first and then
/// every few seconds. Then bring back the saved tabs (or open one), as at
/// launch, and tell the page (`service-back`, with the panes reopened).
pub(crate) fn reconnect(app: AppHandle) {
    std::thread::spawn(move || {
        let mut wait = Duration::from_millis(200);
        loop {
            std::thread::sleep(wait);
            let c = match service::connect(&app) {
                Ok(service::Connected::Ready(c) | service::Connected::Older(c, _)) => c,
                Ok(service::Connected::Unusable(busy)) => {
                    service::offer_restart(&app, &busy);
                    return;
                }
                Err(e) => {
                    eprintln!("kibann: no terminal service yet: {e}");
                    wait = (wait * 2).min(Duration::from_secs(5));
                    continue;
                }
            };
            send_theme(&app, &c);
            let restored = reopen(&app, &c);
            app.state::<Term>().set(c);
            let _ = app.emit(event::SERVICE_BACK, restored);
            return;
        }
    });
}

/// With no panes open, the saved tabs and splits (if restore-layout is on),
/// else one new tab; then watch the layout. How many panes came back.
fn reopen(app: &AppHandle, c: &Client) -> u32 {
    let restored = if crate::config::restores_layout(app) {
        c.restore().map_or(0, |(_, panes)| panes)
    } else {
        0
    };
    if let Ok(layout) = c.watch()
        && layout.tabs.is_empty()
    {
        let _ = c.act(Action::NewTab {
            near: None,
            cwd: None,
            argv: None,
            focus: true,
        });
    }
    restored
}

/// Send `id`'s frames to `channel`, starting with a full frame.
#[tauri::command]
pub async fn term_attach(
    state: State<'_, Term>,
    id: PaneId,
    channel: Channel,
) -> Result<(), String> {
    state.channels.lock().unwrap().insert(id, channel);
    state.send(ClientMsg::Attach { pane: id })
}

/// The pane left the layout: stop sending its frames.
#[tauri::command]
pub async fn term_release(state: State<'_, Term>, id: PaneId) -> Result<(), String> {
    state.channels.lock().unwrap().remove(&id);
    state.send(ClientMsg::Detach { pane: id })
}

/// Send the daemon a message that gets no reply (input, sizes, acks,
/// what the user looks at), as the page made it. Not async: in the order
/// the page sent them.
#[tauri::command]
pub fn daemon_send(state: State<'_, Term>, msg: ClientMsg) -> Result<(), String> {
    if msg.req().is_some() {
        return Err("a request goes by daemon_request".into());
    }
    state.send(msg)
}

/// Ask the daemon, with the request as the page made it (its `req` is
/// set here); the reply, or its error as the error.
#[tauri::command]
pub async fn daemon_request(state: State<'_, Term>, mut msg: ClientMsg) -> Result<Reply, String> {
    if msg.req().is_none() {
        return Err("not a request: send it with daemon_send".into());
    }
    // Dev builds log every layout action, to see what a shortcut or click
    // sent.
    if cfg!(debug_assertions)
        && let ClientMsg::Act { action, .. } = &msg
    {
        eprintln!("kibann: layout action {action:?}");
    }
    let reply = state.client()?.request(|req| {
        if let Some(r) = msg.req_mut() {
            *r = req;
        }
        msg
    });
    match reply.map_err(|e| e.to_string())? {
        Reply::Error { message, .. } => Err(message),
        r => Ok(r),
    }
}
