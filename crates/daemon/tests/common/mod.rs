//! What the daemon's tests share: a daemon on a fresh socket, a client
//! whose events arrive on a channel, a shell in a pane.

#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use client::{Client, ClientEvent};
use daemon::server::{Daemon, SocketConfig, serve_in_background};
use proto::layout::{Action, Layout, PaneId};
use proto::wire::{ClientMsg, Reply};
use proto::{Frame, InputEvent, ReadSource, Resize, TextScreen};

pub const SIZE: Resize = Resize {
    cols: 60,
    rows: 10,
    cell_w: 8,
    cell_h: 16,
};

/// A short socket path (macOS caps them at 104 bytes) in a fresh directory.
pub fn socket() -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let n = N.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir()
        .join(format!("kd{}-{n}", std::process::id()))
        .join("s.sock")
}

/// A daemon serving `socket`, ready for clients.
pub fn start(socket: &Path, idle: Duration) -> (Arc<Daemon>, JoinHandle<std::io::Result<()>>) {
    let d = Daemon::new("test-build");
    let cfg = SocketConfig {
        socket: socket.to_path_buf(),
        idle_exit: idle,
    };
    let h = serve_in_background(&d, cfg).expect("the daemon listens");
    (d, h)
}

pub fn events() -> (
    impl FnMut(ClientEvent) + Send + 'static,
    Receiver<ClientEvent>,
) {
    let (tx, rx) = channel();
    (move |e| drop(tx.send(e)), rx)
}

/// `ev` decoded, if it is a frame for `pane`.
pub fn frame_for(ev: &ClientEvent, pane: PaneId) -> Option<Frame> {
    match ev {
        ClientEvent::Frame { pane: p, json } if *p == pane => {
            Some(serde_json::from_str(json).expect("frame json"))
        }
        _ => None,
    }
}

/// What the tests run in a pane: a POSIX shell, or cmd on Windows.
pub fn shell_argv() -> Vec<String> {
    if cfg!(windows) {
        vec!["cmd.exe".into(), "/d".into(), "/q".into()]
    } else {
        vec!["/bin/sh".into()]
    }
}

/// A new tab running `argv`, at the tests' size.
pub fn new_tab(c: &Client, argv: Vec<String>) -> PaneId {
    let (pane, _) = c
        .act(Action::NewTab {
            near: None,
            cwd: None,
            argv: Some(argv),
            focus: true,
        })
        .expect("new tab");
    let pane = pane.unwrap();
    c.send(&ClientMsg::Resize { pane, size: SIZE }).unwrap();
    pane
}

/// A new tab with the tests' shell in it.
pub fn shell(c: &Client) -> PaneId {
    new_tab(c, shell_argv())
}

/// A line that has the shell print `word` and something only the shell
/// knows, so the typed line alone doesn't match; and what it prints.
pub fn echo(word: &str) -> (String, String) {
    if cfg!(windows) {
        (format!("echo {word}-%OS%\r"), format!("{word}-Windows_NT"))
    } else {
        (format!("echo {word}-$((40+2))\r"), format!("{word}-42"))
    }
}

/// The next layout event, skipping frames.
pub fn next_layout(rx: &Receiver<ClientEvent>) -> Layout {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(left) {
            Ok(ClientEvent::Layout(l)) => return l,
            Ok(_) => {}
            Err(_) => panic!("no layout event"),
        }
    }
}

pub fn read(c: &Client, pane: PaneId, source: ReadSource) -> String {
    match c
        .request(|req| ClientMsg::Read {
            req,
            pane,
            source,
            lines: None,
        })
        .unwrap()
    {
        Reply::Text { text } => text,
        other => panic!("{other:?}"),
    }
}

pub fn status(c: &Client, pane: PaneId, mark: Option<&str>) -> Reply {
    c.request(|req| ClientMsg::Status {
        req,
        pane,
        mark: mark.map(String::from),
    })
    .unwrap()
}

/// Poll until `f` holds.
pub fn eventually(what: &str, mut f: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !f() {
        assert!(Instant::now() < deadline, "never: {what}");
        thread::sleep(Duration::from_millis(20));
    }
}

pub fn type_text(c: &Client, session: PaneId, text: &str) {
    c.send(&ClientMsg::Input {
        pane: session,
        event: InputEvent::Text { data: text.into() },
    })
    .unwrap();
}

/// Apply frames for `session` (acking them, as the app does) until the
/// screen shows `needle`.
pub fn wait_for(
    c: &Client,
    rx: &Receiver<ClientEvent>,
    session: PaneId,
    needle: &str,
) -> TextScreen {
    let mut screen = TextScreen::default();
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if let Ok(ev) = rx.recv_timeout(Duration::from_millis(100))
            && let Some(f) = frame_for(&ev, session)
        {
            screen.apply(&f);
            c.send(&ClientMsg::Ack {
                pane: session,
                seq: f.seq,
            })
            .unwrap();
            if screen.contains(needle) {
                return screen;
            }
        }
    }
    panic!("never saw {needle:?}; screen: {:#?}", screen.lines());
}

/// The next frame for `session` whose default background is `bg`.
pub fn frame_with_bg(c: &Client, rx: &Receiver<ClientEvent>, session: PaneId, bg: u32) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if let Ok(ev) = rx.recv_timeout(Duration::from_millis(100))
            && let Some(f) = frame_for(&ev, session)
        {
            c.send(&ClientMsg::Ack {
                pane: session,
                seq: f.seq,
            })
            .unwrap();
            if f.default_bg == bg {
                assert!(f.full, "a theme change redraws everything");
                return;
            }
        }
    }
    panic!("no frame with background {bg:06x} for p{session}");
}
