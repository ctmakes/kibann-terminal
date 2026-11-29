//! The daemon with real shells, over a real socket.

#![cfg(unix)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use client::{Client, ClientEvent};
use daemon::server::{Daemon, SocketConfig, serve_socket};
use proto::ReadSource;
use proto::git::PaneDir;
use proto::layout::PaneId;
use proto::layout::{Action, Dir, Layout};
use proto::status::{AgentState, PaneStatus};
use proto::wire::{ClientMsg, ErrorCode, PROTOCOL_VERSION, Reply};
use proto::{Frame, InputEvent, Resize, TextScreen};

const SIZE: Resize = Resize {
    cols: 60,
    rows: 10,
    cell_w: 8,
    cell_h: 16,
};

/// A short socket path (macOS caps them at 104 bytes) in a fresh directory.
fn socket() -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let n = N.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir()
        .join(format!("kd{}-{n}", std::process::id()))
        .join("s.sock")
}

fn start(socket: &Path, idle: Duration) -> (Arc<Daemon>, JoinHandle<std::io::Result<()>>) {
    let d = Daemon::new("test-build");
    let cfg = SocketConfig {
        socket: socket.to_path_buf(),
        idle_exit: idle,
    };
    let dd = d.clone();
    let h = thread::spawn(move || serve_socket(&dd, &cfg));
    // Generous: a loaded machine (CI) can take seconds.
    let deadline = Instant::now() + Duration::from_secs(10);
    while !socket.exists() {
        if h.is_finished() {
            panic!("the daemon ended: {:?}", h.join().unwrap());
        }
        assert!(Instant::now() < deadline, "daemon didn't start");
        thread::sleep(Duration::from_millis(10));
    }
    (d, h)
}

#[derive(Debug)]
enum Ev {
    Frame(PaneId, Box<Frame>),
    Layout(Layout),
    Status(BTreeMap<PaneId, PaneStatus>),
    Git(BTreeMap<PaneId, PaneDir>),
    Disconnected,
}

fn events() -> (impl FnMut(ClientEvent<'_>) + Send + 'static, Receiver<Ev>) {
    let (tx, rx) = channel();
    let f = move |e: ClientEvent<'_>| {
        let _ = tx.send(match e {
            ClientEvent::Frame { pane, json } => Ev::Frame(
                pane,
                Box::new(serde_json::from_str(json).expect("frame json")),
            ),
            ClientEvent::Layout(l) => Ev::Layout(l),
            ClientEvent::Status(s) => Ev::Status(s),
            ClientEvent::Git(g) => Ev::Git(g),
            ClientEvent::Disconnected => Ev::Disconnected,
        });
    };
    (f, rx)
}

fn sh(c: &Client, script: Option<&str>) -> PaneId {
    let argv = match script {
        Some(s) => vec!["/bin/sh".into(), "-c".into(), s.into()],
        None => vec!["/bin/sh".into()],
    };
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

/// The next layout event, skipping frames.
fn next_layout(rx: &Receiver<Ev>) -> Layout {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(left) {
            Ok(Ev::Layout(l)) => return l,
            Ok(_) => {}
            Err(_) => panic!("no layout event"),
        }
    }
}

fn read(c: &Client, pane: PaneId, source: ReadSource) -> String {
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

fn status(c: &Client, pane: PaneId, mark: Option<&str>) -> Reply {
    c.request(|req| ClientMsg::Status {
        req,
        pane,
        mark: mark.map(String::from),
    })
    .unwrap()
}

/// Poll until `f` holds.
fn eventually(what: &str, mut f: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !f() {
        assert!(Instant::now() < deadline, "never: {what}");
        thread::sleep(Duration::from_millis(20));
    }
}

fn type_text(c: &Client, session: PaneId, text: &str) {
    c.send(&ClientMsg::Input {
        pane: session,
        event: InputEvent::Text { data: text.into() },
    })
    .unwrap();
}

/// Apply frames for `session` (acking them, as the app does) until the
/// screen shows `needle`.
fn wait_for(c: &Client, rx: &Receiver<Ev>, session: PaneId, needle: &str) -> TextScreen {
    let mut screen = TextScreen::default();
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(Ev::Frame(s, f)) if s == session => {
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
            _ => {}
        }
    }
    panic!("never saw {needle:?}; screen: {:#?}", screen.lines());
}

#[test]
fn spawn_type_and_see_the_output() {
    let path = socket();
    let (d, h) = start(&path, Duration::from_secs(60));
    let (f, rx) = events();
    let c = Client::connect(&path, f).unwrap();
    let hello = c.hello().unwrap();
    assert_eq!(
        (hello.version, hello.build.as_str()),
        (PROTOCOL_VERSION, "test-build")
    );
    assert!(hello.busy.is_empty(), "no panes, nothing running");
    let s = sh(&c, None);
    c.send(&ClientMsg::Attach { pane: s }).unwrap();
    type_text(&c, s, "echo hi-$((40+2))\r");
    wait_for(&c, &rx, s, "hi-42");
    d.shutdown();
    h.join().unwrap().unwrap();
    assert!(!path.exists(), "socket removed on exit");
}

/// `kibann` first in a new pane's argv is the daemon's own (`KIBANN_BIN`),
/// wherever the asker runs; `Type` reaches the program once it printed.
#[test]
fn kibann_in_argv_is_the_daemons_own() {
    let path = socket();
    let (d, h) = start(&path, Duration::from_secs(60));
    d.set_pane_env(daemon::server::PaneEnv {
        bin: Some("/bin/sh".into()),
        ..Default::default()
    });
    let (f, rx) = events();
    let c = Client::connect(&path, f).unwrap();
    let script = "echo own-$((1+1)); exec cat";
    let (p, _) = c
        .act(Action::NewTab {
            near: None,
            cwd: None,
            argv: Some(vec!["kibann".into(), "-c".into(), script.into()]),
            focus: true,
        })
        .unwrap();
    let p = p.unwrap();
    c.send(&ClientMsg::Resize {
        pane: p,
        size: SIZE,
    })
    .unwrap();
    c.send(&ClientMsg::Attach { pane: p }).unwrap();
    wait_for(&c, &rx, p, "own-2");
    let typed = c.request(|req| ClientMsg::Type {
        req,
        pane: p,
        text: "typed-in".into(),
        enter: true,
    });
    assert_eq!(typed.unwrap(), Reply::Ok);
    wait_for(&c, &rx, p, "typed-in");
    d.shutdown();
    h.join().unwrap().unwrap();
}

#[test]
fn two_clients_see_the_same_pane() {
    let path = socket();
    let (d, h) = start(&path, Duration::from_secs(60));
    let (f, rx) = events();
    let a = Client::connect(&path, f).unwrap();
    let (f, rx2) = events();
    let b = Client::connect(&path, f).unwrap();
    let s = sh(&a, None);
    a.send(&ClientMsg::Attach { pane: s }).unwrap();
    b.send(&ClientMsg::Attach { pane: s }).unwrap();
    type_text(&a, s, "echo both-$((2+2))\r");
    wait_for(&a, &rx, s, "both-4");
    wait_for(&b, &rx2, s, "both-4");
    // One leaving doesn't stop the other's frames.
    drop(b);
    type_text(&a, s, "echo still-$((3+3))\r");
    wait_for(&a, &rx, s, "still-6");
    d.shutdown();
    h.join().unwrap().unwrap();
}

#[test]
fn sessions_keep_running_while_detached() {
    let path = socket();
    let (d, h) = start(&path, Duration::from_secs(60));
    let s = {
        let (f, rx) = events();
        let c = Client::connect(&path, f).unwrap();
        let s = sh(&c, None);
        c.send(&ClientMsg::Attach { pane: s }).unwrap();
        type_text(&c, s, "sleep 0.3; echo later-$((1+1))\r");
        wait_for(&c, &rx, s, "sleep 0.3");
        s
        // The client goes away here, before the output.
    };
    thread::sleep(Duration::from_millis(700));
    let (f, rx) = events();
    let c = Client::connect(&path, f).unwrap();
    assert_eq!(c.layout().unwrap().panes(), vec![s]);
    c.send(&ClientMsg::Attach { pane: s }).unwrap();
    wait_for(&c, &rx, s, "later-2");
    d.shutdown();
    h.join().unwrap().unwrap();
}

#[test]
fn a_program_that_ends_at_once_leaves_no_pane() {
    let path = socket();
    let (d, h) = start(&path, Duration::from_secs(60));
    let (f, _rx) = events();
    let c = Client::connect(&path, f).unwrap();
    // However soon it ends, before or after the pane is placed.
    for _ in 0..5 {
        c.act(Action::NewTab {
            near: None,
            cwd: None,
            argv: Some(vec!["/usr/bin/true".into()]),
            focus: true,
        })
        .unwrap();
    }
    eventually("the panes went", || c.layout().unwrap().panes().is_empty());
    d.shutdown();
    h.join().unwrap().unwrap();
}

#[test]
fn a_shell_that_exits_takes_its_pane_with_it() {
    let path = socket();
    let (d, h) = start(&path, Duration::from_secs(60));
    let (f, rx) = events();
    let c = Client::connect(&path, f).unwrap();
    let keep = sh(&c, None);
    assert_eq!(c.watch().unwrap().panes(), vec![keep]);
    assert_eq!(next_layout(&rx).panes(), vec![keep]); // the same, as an event
    let s = sh(&c, Some("sleep 0.2; exit 3"));
    assert_eq!(next_layout(&rx).panes(), vec![keep, s]);
    // Nobody watches its frames; the exit still closes the pane.
    assert_eq!(next_layout(&rx).panes(), vec![keep]);
    assert_eq!(d.live_sessions(), 1);
    assert_eq!(
        status(&c, s, None),
        Reply::Status {
            ended: true,
            code: Some(3),
            mark: None,
            agent: None,
        }
    );
    d.shutdown();
    h.join().unwrap().unwrap();
}

#[test]
fn layout_changes_reach_the_watcher_but_its_own_focus_changes_dont() {
    let path = socket();
    let (d, h) = start(&path, Duration::from_secs(60));
    let (f, app_rx) = events();
    let app = Client::connect(&path, f).unwrap();
    let first = sh(&app, None);
    let layout = app.watch().unwrap();
    assert_eq!(layout.tabs.len(), 1);
    assert_eq!(next_layout(&app_rx), layout);
    let tab = layout.tabs[0].id;

    // An agent splits next to the first pane without taking focus.
    let (f, _rx) = events();
    let agent = Client::connect(&path, f).unwrap();
    let (p, t) = agent
        .act(Action::Split {
            pane: first,
            dir: Dir::Row,
            cwd: None,
            argv: Some(vec!["/bin/sh".into()]),
            focus: false,
        })
        .unwrap();
    assert_eq!(t, Some(tab));
    let p = p.unwrap();
    let l = next_layout(&app_rx);
    assert_eq!(l.panes(), vec![first, p]);
    assert_eq!(l.tabs[0].focused, first);

    // The app's own click on the new pane isn't echoed back...
    app.act(Action::Focus { pane: p }).unwrap();
    // ...but the agent's focus change is.
    agent.act(Action::Focus { pane: first }).unwrap();
    let l = next_layout(&app_rx);
    assert_eq!(l.tabs[0].focused, first);

    // Errors for panes that aren't there.
    assert!(agent.act(Action::Close { pane: 99 }).is_err());
    assert!(
        agent
            .act(Action::Split {
                pane: 99,
                dir: Dir::Row,
                cwd: None,
                argv: None,
                focus: false
            })
            .is_err()
    );
    agent.act(Action::Close { pane: p }).unwrap();
    assert_eq!(next_layout(&app_rx).panes(), vec![first]);
    d.shutdown();
    h.join().unwrap().unwrap();
}

#[test]
fn panes_can_be_read_and_marks_seen() {
    let path = socket();
    let (d, h) = start(&path, Duration::from_secs(60));
    let (f, _rx) = events();
    let c = Client::connect(&path, f).unwrap();
    let s = sh(&c, None);
    type_text(
        &c,
        s,
        "printf 'a-%s\\n' 1 2; printf '\\033]7770;m1;%d\\007' 5\r",
    );
    eventually("the mark", || {
        status(&c, s, Some("m1"))
            == Reply::Status {
                ended: false,
                code: None,
                mark: Some(5),
                agent: None,
            }
    });
    let text = read(&c, s, ReadSource::Visible);
    assert!(text.contains("a-1\na-2"), "{text}");
    assert_eq!(
        status(&c, s, Some("m2")),
        Reply::Status {
            ended: false,
            code: None,
            mark: None,
            agent: None,
        }
    );
    assert!(matches!(status(&c, 99, None), Reply::Error { .. }));
    d.shutdown();
    h.join().unwrap().unwrap();
}

#[test]
fn the_daemon_exits_when_nothing_is_left() {
    let path = socket();
    let (_d, h) = start(&path, Duration::from_millis(300));
    {
        let (f, _rx) = events();
        let c = Client::connect(&path, f).unwrap();
        let s = sh(&c, None);
        c.act(Action::Close { pane: s }).unwrap();
    }
    let start = Instant::now();
    h.join().unwrap().unwrap();
    assert!(start.elapsed() < Duration::from_secs(3));
    assert!(!path.exists());
}

#[test]
fn a_client_that_stops_reading_stalls_nobody() {
    let path = socket();
    let (d, h) = start(&path, Duration::from_secs(60));
    // This client's callback blocks on its first frame, so it stops reading.
    let gate = Arc::new(Mutex::new(()));
    let held = gate.lock().unwrap();
    let g = gate.clone();
    let stuck = Client::connect(&path, move |_e: ClientEvent<'_>| {
        drop(g.lock());
    })
    .unwrap();
    let flood = sh(
        &stuck,
        Some("while :; do echo flood flood flood flood; done"),
    );
    stuck.send(&ClientMsg::Attach { pane: flood }).unwrap();
    // Acks keep the flood's frames coming, to fill the socket and the outbox.
    for seq in 1..200 {
        stuck.send(&ClientMsg::Ack { pane: flood, seq }).unwrap();
    }

    let (f, rx) = events();
    let c = Client::connect(&path, f).unwrap();
    let s = sh(&c, None);
    c.send(&ClientMsg::Attach { pane: s }).unwrap();
    type_text(&c, s, "echo fine-$((2+3))\r");
    wait_for(&c, &rx, s, "fine-5");
    drop(held);
    d.shutdown();
    h.join().unwrap().unwrap();
}

#[test]
fn stale_sockets_are_replaced_and_live_ones_kept() {
    let path = socket();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    // Left behind by a daemon that died.
    drop(std::os::unix::net::UnixListener::bind(&path).unwrap());
    let (d, h) = start(&path, Duration::from_secs(60));
    // The old file was already there, so wait until the new daemon answers.
    // Until then a connection can even succeed and then end: a `fork` in
    // another test may have taken a copy of the old listener before it
    // was closed.
    let deadline = Instant::now() + Duration::from_secs(2);
    let _c = loop {
        let (f, _rx) = events();
        match Client::connect(&path, f).and_then(|c| c.hello().map(|_| c)) {
            Ok(c) => break c,
            Err(_) if Instant::now() < deadline => thread::sleep(Duration::from_millis(10)),
            Err(e) => panic!("{e}"),
        }
    };

    // A second daemon on the same socket refuses to start.
    let other = Daemon::new("other");
    let cfg = SocketConfig {
        socket: path.clone(),
        idle_exit: Duration::from_secs(1),
    };
    let e = serve_socket(&other, &cfg).unwrap_err();
    assert_eq!(e.kind(), std::io::ErrorKind::AddrInUse);
    assert!(path.exists());

    d.shutdown();
    h.join().unwrap().unwrap();
}

#[test]
fn clients_racing_to_start_share_one_daemon() {
    let path = socket();
    let exe = PathBuf::from(env!("CARGO_BIN_EXE_kibannd"));
    let command = vec![exe.into_os_string()];
    let clients: Vec<_> = (0..3)
        .map(|_| {
            let (path, command) = (path.clone(), command.clone());
            thread::spawn(move || {
                let (f, rx) = events();
                (Client::connect_or_start(&path, &command, f).unwrap(), rx)
            })
        })
        .collect();
    let clients: Vec<_> = clients.into_iter().map(|t| t.join().unwrap()).collect();
    let builds: Vec<_> = clients
        .iter()
        .map(|(c, _)| c.hello().unwrap().build)
        .collect();
    assert_eq!(builds[0], daemon::BUILD);
    assert!(builds.iter().all(|b| *b == builds[0]));

    let s = sh(&clients[0].0, None);
    for (c, _) in &clients {
        assert_eq!(c.layout().unwrap().panes(), vec![s]);
    }
    clients[0].0.send(&ClientMsg::Shutdown).unwrap();
    // Every client sees the daemon go.
    for (_, rx) in &clients {
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(Ev::Disconnected) => break,
                _ => assert!(Instant::now() < deadline, "still connected"),
            }
        }
    }
    let deadline = Instant::now() + Duration::from_secs(3);
    while path.exists() {
        assert!(Instant::now() < deadline, "socket left behind");
        thread::sleep(Duration::from_millis(20));
    }
}

/// Median time from a typed character to the frame that shows it.
/// Apply and ack frames for `s` until a line ends with `marker`.
fn shows(
    c: &Client,
    rx: &Receiver<Ev>,
    s: PaneId,
    screen: &mut TextScreen,
    marker: &str,
    sample: usize,
) {
    let t = Instant::now();
    loop {
        let ev = rx.recv_timeout(Duration::from_secs(2)).unwrap_or_else(|_| {
            panic!(
                "no echo of {marker} after {:?} (sample {sample}); the screen:\n{}",
                t.elapsed(),
                screen.lines().join("\n")
            )
        });
        if let Ev::Frame(id, f) = ev
            && id == s
        {
            c.send(&ClientMsg::Ack {
                pane: s,
                seq: f.seq,
            })
            .unwrap();
            screen.apply(&f);
            if screen.lines().iter().any(|r| r.ends_with(marker)) {
                return;
            }
        }
    }
}

fn echo_latency(c: &Client, rx: &Receiver<Ev>, s: PaneId) -> Duration {
    c.send(&ClientMsg::Attach { pane: s }).unwrap();
    type_text(c, s, "stty -icanon; echo ready\r");
    let mut screen = wait_for(c, rx, s, "ready");
    let mut times = Vec::new();
    for i in 0..30 {
        thread::sleep(Duration::from_millis(30)); // past the frame throttle
        // Frames still coming (the prompt after the last line, on a slow
        // machine) are acked and applied too: dropping them unacked stops
        // the session sending at two outstanding, and nothing would echo.
        while let Ok(ev) = rx.try_recv() {
            if let Ev::Frame(id, f) = ev
                && id == s
            {
                c.send(&ClientMsg::Ack {
                    pane: s,
                    seq: f.seq,
                })
                .unwrap();
                screen.apply(&f);
            }
        }
        // A comment: run as a command, `cc` or `dd` would print (or read)
        // after the next marker's echo, and its line would never end with it.
        // The `#` goes first, untimed: one typed character echoes in one
        // write, while several can come back in two, the second waiting for
        // the next frame slot (16 ms), which measures the pacing, not the
        // socket.
        type_text(c, s, "#");
        shows(c, rx, s, &mut screen, "#", i);
        thread::sleep(Duration::from_millis(30)); // past the frame throttle
        let ch = char::from(b'a' + (i % 26) as u8);
        let t = Instant::now();
        type_text(c, s, &ch.to_string());
        shows(c, rx, s, &mut screen, &format!("#{ch}"), i);
        times.push(t.elapsed());
        type_text(c, s, "\r");
    }
    times.sort();
    times[times.len() / 2]
}

#[test]
fn the_socket_adds_little_latency() {
    let path = socket();
    let (d, h) = start(&path, Duration::from_secs(60));
    let (f, rx) = events();
    let c = Client::connect(&path, f).unwrap();
    let s = sh(&c, None);
    let median = echo_latency(&c, &rx, s);
    eprintln!("echo latency over the socket: {median:?}");
    // The session paces frames to one per 16 ms slot; the socket itself
    // should add next to nothing on top (a busy CI machine gets slack).
    assert!(median < Duration::from_millis(40), "echo took {median:?}");
    d.shutdown();
    h.join().unwrap().unwrap();
}

/// The agent state the daemon reports for `pane`.
fn agent_state(c: &Client, pane: PaneId) -> Option<AgentState> {
    match status(c, pane, None) {
        Reply::Status { agent, .. } => agent.map(|a| a.state),
        other => panic!("{other:?}"),
    }
}

/// Wait for a status event giving `pane` this state.
fn next_status(rx: &Receiver<Ev>, pane: PaneId, state: Option<AgentState>) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(left) {
            Ok(Ev::Status(m)) if m.get(&pane).map(|s| s.state) == state => return,
            Ok(_) => {}
            Err(_) => panic!("no status event with p{pane} {state:?}"),
        }
    }
}

#[test]
fn a_client_that_says_nothing_looks_at_nothing() {
    let path = socket();
    let dir = path.parent().unwrap().join("bin");
    std::fs::create_dir_all(&dir).unwrap();
    std::os::unix::fs::symlink("/bin/sh", dir.join("claude")).unwrap();
    std::fs::write(
        dir.join("agent.sh"),
        "printf '\\033]0;\\342\\240\\213 Working\\007'; echo busy; read x\n\
         printf '\\033]0;\\342\\234\\263 Claude Code\\007'; echo finished; read y\n",
    )
    .unwrap();
    let (d, h) = start(&path, Duration::from_secs(60));
    let (f, rx) = events();
    // The diff viewer, say, with the app closed.
    let tool = Client::connect(&path, f).unwrap();
    let first = sh(&tool, None);
    tool.watch().unwrap();
    let script = format!(
        "set -m; {0}/claude {0}/agent.sh; exec /bin/sh",
        dir.display()
    );
    let (p, _) = tool
        .act(Action::Split {
            pane: first,
            dir: Dir::Row,
            cwd: None,
            argv: Some(vec!["/bin/sh".into(), "-c".into(), script]),
            focus: true,
        })
        .unwrap();
    let p = p.unwrap();
    next_status(&rx, p, Some(AgentState::Working));
    // It finishes in the focused pane, but nobody is looking: done.
    type_text(&tool, p, "\r");
    next_status(&rx, p, Some(AgentState::Done));
    // Until someone does (the app's window coming back, say).
    tool.looking(Some(p)).unwrap();
    next_status(&rx, p, Some(AgentState::Idle));
    d.shutdown();
    h.join().unwrap().unwrap();
}

#[test]
fn agents_are_detected_and_done_while_unseen() {
    let path = socket();
    // A fake Claude Code: a shell named `claude` that sets the title the
    // way Claude does (spinner while working, ✳ when idle).
    let dir = path.parent().unwrap().join("bin");
    std::fs::create_dir_all(&dir).unwrap();
    std::os::unix::fs::symlink("/bin/sh", dir.join("claude")).unwrap();
    std::fs::write(
        dir.join("agent.sh"),
        "printf '\\033]0;\\342\\240\\213 Working\\007'; echo busy; read x\n\
         printf '\\033]0;\\342\\234\\263 Claude Code\\007'; echo finished; read y\n",
    )
    .unwrap();
    let (d, h) = start(&path, Duration::from_secs(60));
    let (f, rx) = events();
    let app = Client::connect(&path, f).unwrap();
    let first = sh(&app, None);
    app.watch().unwrap();
    app.looking(Some(first)).unwrap();

    let script = format!(
        "set -m; {0}/claude {0}/agent.sh; exec /bin/sh",
        dir.display()
    );
    let (p, _) = app
        .act(Action::Split {
            pane: first,
            dir: Dir::Row,
            cwd: None,
            argv: Some(vec!["/bin/sh".into(), "-c".into(), script]),
            focus: false,
        })
        .unwrap();
    let p = p.unwrap();
    next_status(&rx, p, Some(AgentState::Working));
    assert_eq!(agent_state(&app, first), None, "a plain shell has none");
    let panes = app.panes().unwrap();
    let info = panes.iter().find(|i| i.id == p).unwrap();
    assert_eq!(info.agent.as_deref(), Some("claude"));
    assert_eq!(info.state, Some(AgentState::Working));

    // It finishes while the user looks at the other pane: done, until they
    // focus it.
    type_text(&app, p, "\r");
    next_status(&rx, p, Some(AgentState::Done));
    app.act(Action::Focus { pane: p }).unwrap();
    app.looking(Some(p)).unwrap();
    next_status(&rx, p, Some(AgentState::Idle));

    // A report beats the screen; an older one is dropped; release undoes it.
    let report = |state, seq| {
        app.request(|req| ClientMsg::Report {
            req,
            pane: p,
            agent: "bot".into(),
            state,
            seq: Some(seq),
        })
        .unwrap()
    };
    assert_eq!(report(AgentState::Blocked, 2), Reply::Ok);
    next_status(&rx, p, Some(AgentState::Blocked));
    assert!(matches!(
        report(AgentState::Working, 1),
        Reply::Error { .. }
    ));
    assert_eq!(agent_state(&app, p), Some(AgentState::Blocked));
    assert!(matches!(report(AgentState::Done, 3), Reply::Error { .. }));
    assert_eq!(
        app.request(|req| ClientMsg::Release { req, pane: p })
            .unwrap(),
        Reply::Ok
    );
    next_status(&rx, p, Some(AgentState::Idle));

    // The agent exits to the shell: no status.
    type_text(&app, p, "\r");
    next_status(&rx, p, None);
    d.shutdown();
    h.join().unwrap().unwrap();
}

/// Wait for a git event in which `pane`'s place satisfies `f`.
fn next_git(rx: &Receiver<Ev>, pane: PaneId, what: &str, f: impl Fn(&PaneDir) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(left) {
            Ok(Ev::Git(m)) if m.get(&pane).is_some_and(&f) => return,
            Ok(_) => {}
            Err(_) => panic!("never: {what}"),
        }
    }
}

fn git(dir: &Path, args: &[&str]) {
    let ok = std::process::Command::new("git")
        .current_dir(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args([
            "-c",
            "commit.gpgsign=false",
            "-c",
            "init.defaultBranch=main",
        ])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap()
        .status
        .success();
    assert!(ok, "git {args:?}");
}

#[test]
fn panes_know_their_checkout() {
    let path = socket();
    let repo = path.parent().unwrap().join("proj");
    std::fs::create_dir_all(&repo).unwrap();
    let repo = repo.canonicalize().unwrap();
    git(&repo, &["init", "-q"]);
    std::fs::write(repo.join("a.txt"), "one\n").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-qm", "first"]);

    let (d, h) = start(&path, Duration::from_secs(60));
    let (f, rx) = events();
    let app = Client::connect(&path, f).unwrap();
    app.watch().unwrap();
    let (p, _) = app
        .act(Action::NewTab {
            near: None,
            cwd: Some(repo.to_string_lossy().into_owned()),
            argv: Some(vec!["/bin/sh".into()]),
            focus: true,
        })
        .unwrap();
    let p = p.unwrap();
    next_git(&rx, p, "the branch", |d| {
        d.git
            .as_ref()
            .is_some_and(|g| g.branch.as_deref() == Some("main") && g.repo == "proj")
    });

    // Edits show up from file events alone.
    std::fs::write(repo.join("b.txt"), "new\n").unwrap();
    next_git(&rx, p, "one change", |d| {
        d.git.as_ref().is_some_and(|g| g.changed == 1)
    });

    // A second pane in the repo shares the checkout.
    let (q, _) = app
        .act(Action::Split {
            pane: p,
            dir: Dir::Row,
            cwd: None,
            argv: Some(vec!["/bin/sh".into()]),
            focus: false,
        })
        .unwrap();
    let q = q.unwrap();
    next_git(&rx, q, "the second pane", |d| d.git.is_some());
    assert_eq!(d.checkouts_watched(), 1);
    let panes = app.panes().unwrap();
    assert!(
        panes
            .iter()
            .all(|i| i.git.as_ref().is_some_and(|g| g.changed == 1))
    );

    // Leaving the repo, and closing the other pane, stops watching it.
    type_text(&app, p, "cd /\r");
    next_git(&rx, p, "left the repo", |d| {
        d.git.is_none() && d.shown == "/"
    });
    app.act(Action::Close { pane: q }).unwrap();
    eventually("no checkouts watched", || d.checkouts_watched() == 0);
    d.shutdown();
    h.join().unwrap().unwrap();
}

#[test]
fn git_init_in_place_shows_up() {
    let path = socket();
    let dir = path.parent().unwrap().join("fresh");
    std::fs::create_dir_all(&dir).unwrap();
    let dir = dir.canonicalize().unwrap();

    let (d, h) = start(&path, Duration::from_secs(60));
    let (f, rx) = events();
    let app = Client::connect(&path, f).unwrap();
    app.watch().unwrap();
    let (p, _) = app
        .act(Action::NewTab {
            near: None,
            cwd: Some(dir.to_string_lossy().into_owned()),
            argv: Some(vec!["/bin/sh".into()]),
            focus: true,
        })
        .unwrap();
    let p = p.unwrap();
    next_git(&rx, p, "the directory", |d| {
        d.git.is_none() && d.dir == dir.to_string_lossy()
    });

    // Same directory, now a repository: found once the prompt is back.
    std::fs::write(dir.join("a.txt"), "one\n").unwrap();
    type_text(
        &app,
        p,
        "GIT_CONFIG_GLOBAL=/dev/null git -c init.defaultBranch=main init -q\r",
    );
    next_git(&rx, p, "the new repository", |d| {
        d.git
            .as_ref()
            .is_some_and(|g| g.branch.as_deref() == Some("main") && g.changed == 1)
    });
    d.shutdown();
    h.join().unwrap().unwrap();
}

/// The next frame for `session` whose default background is `bg`.
fn frame_with_bg(c: &Client, rx: &Receiver<Ev>, session: PaneId, bg: u32) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if let Ok(Ev::Frame(s, f)) = rx.recv_timeout(Duration::from_millis(100))
            && s == session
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

#[test]
fn a_theme_reaches_every_session_and_new_ones() {
    let path = socket();
    let (d, h) = start(&path, Duration::from_secs(60));
    let (f, rx) = events();
    let c = Client::connect(&path, f).unwrap();
    let a = sh(&c, None);
    c.send(&ClientMsg::Attach { pane: a }).unwrap();
    frame_with_bg(&c, &rx, a, 0x000000);

    let light = proto::theme::Theme::kibann_light();
    let r = c
        .request(|req| ClientMsg::SetTheme {
            req,
            theme: light.clone(),
        })
        .unwrap();
    assert!(matches!(r, Reply::Ok), "{r:?}");
    frame_with_bg(&c, &rx, a, 0xffffff);

    let b = sh(&c, None);
    c.send(&ClientMsg::Attach { pane: b }).unwrap();
    frame_with_bg(&c, &rx, b, 0xffffff);
    d.shutdown();
    h.join().unwrap().unwrap();
}

#[test]
fn the_theme_outlives_the_daemon() {
    let path = socket();
    let file = path.parent().unwrap().join("state").join("layout.json");
    let (d, h) = start(&path, Duration::from_secs(60));
    d.save_layout_to(file.clone(), Duration::from_millis(50));
    let (f, _rx) = events();
    let c = Client::connect(&path, f).unwrap();
    let light = proto::theme::Theme::kibann_light();
    c.request(|req| ClientMsg::SetTheme {
        req,
        theme: light.clone(),
    })
    .unwrap();
    c.stop(&path).unwrap();
    h.join().unwrap().unwrap();
    drop(d);

    // The next one starts in it, before any client says.
    let (d, h) = start(&path, Duration::from_secs(60));
    d.save_layout_to(file, Duration::from_millis(50));
    let (f, rx) = events();
    let c = Client::connect(&path, f).unwrap();
    let a = sh(&c, None);
    c.send(&ClientMsg::Attach { pane: a }).unwrap();
    frame_with_bg(&c, &rx, a, 0xffffff);
    d.shutdown();
    h.join().unwrap().unwrap();
}

#[test]
fn stopping_saves_the_layout_and_says_what_was_running() {
    let path = socket();
    let file = path.parent().unwrap().join("state").join("layout.json");
    let (d, h) = start(&path, Duration::from_secs(60));
    // A delay no test waits out: only the stop writes the file.
    d.save_layout_to(file.clone(), Duration::from_secs(600));
    let (f, _rx) = events();
    let c = Client::connect(&path, f).unwrap();
    let first = sh(&c, None);
    // The shell's own child, in front: what a stop would end.
    type_text(&c, first, "set -m; sleep 30\r");
    eventually("sleep counts as busy", || {
        c.hello().unwrap().busy == ["sleep"]
    });
    assert!(client::lock_held(&path));
    c.stop(&path).unwrap();
    assert!(!client::lock_held(&path), "gone once stop returns");
    h.join().unwrap().unwrap();
    assert!(d.is_shut_down());
    assert_eq!(
        daemon::saved::load(&file).map(|s| s.workspace.panes()),
        Some(1)
    );
}

#[test]
fn the_layout_comes_back_after_the_sessions_ended() {
    let path = socket();
    let dir = path.parent().unwrap().join("work");
    std::fs::create_dir_all(&dir).unwrap();
    let dir = dir.canonicalize().unwrap();
    let file = path.parent().unwrap().join("state").join("layout.json");

    let (d, h) = start(&path, Duration::from_secs(60));
    d.save_layout_to(file.clone(), Duration::from_millis(100));
    let (f, _rx) = events();
    let c = Client::connect(&path, f).unwrap();
    // Nothing saved yet: nothing to restore.
    assert_eq!(c.restore().unwrap(), (0, 0));
    let (a, _) = c
        .act(Action::NewTab {
            near: None,
            cwd: Some(dir.to_string_lossy().into_owned()),
            argv: Some(vec!["/bin/sh".into()]),
            focus: true,
        })
        .unwrap();
    let (b, _) = c
        .act(Action::Split {
            pane: a.unwrap(),
            dir: Dir::Row,
            cwd: None,
            argv: Some(vec!["/bin/sh".into()]),
            focus: true,
        })
        .unwrap();
    c.act(Action::NewTab {
        near: None,
        cwd: None,
        argv: Some(vec!["/bin/sh".into()]),
        focus: false,
    })
    .unwrap();
    // Restoring with panes open does nothing.
    assert_eq!(c.restore().unwrap(), (0, 0));
    let want = dir.to_string_lossy().into_owned();
    eventually("the layout saved with the directory", || {
        daemon::saved::load(&file)
            .is_some_and(|s| s.workspace.panes() == 3 && dirs(&s.workspace).contains(&want))
    });
    // Ending everything on purpose keeps the file as it was.
    drop(c);
    d.shutdown();
    h.join().unwrap().unwrap();
    thread::sleep(Duration::from_millis(300));
    assert_eq!(
        daemon::saved::load(&file).map(|s| s.workspace.panes()),
        Some(3)
    );

    let (d, h) = start(&path, Duration::from_secs(60));
    d.save_layout_to(file.clone(), Duration::from_millis(100));
    let (f, rx) = events();
    let c = Client::connect(&path, f).unwrap();
    assert!(c.watch().unwrap().tabs.is_empty());
    assert!(next_layout(&rx).tabs.is_empty()); // the same, as an event
    assert_eq!(c.restore().unwrap(), (2, 3));
    let l = next_layout(&rx);
    assert_eq!(l.tabs.len(), 2);
    assert_eq!(l.tabs[0].tree.panes().len(), 2);
    assert_eq!(l.active, Some(l.tabs[0].id), "the shown tab is shown again");
    assert_eq!(
        l.tabs[0].focused,
        l.tabs[0].tree.panes()[1],
        "and its focused pane"
    );
    let _ = b;
    let first = l.tabs[0].tree.panes()[0];
    eventually("the first pane starts in its directory", || {
        let Ok(panes) = c.panes() else {
            return false;
        };
        panes
            .iter()
            .any(|p| p.id == first && p.cwd.as_deref() == Some(want.as_str()))
    });
    d.shutdown();
    h.join().unwrap().unwrap();
}

#[test]
fn a_layout_opens_in_one_go() {
    use proto::layout::{Run, Workspace, WorkspaceTab, WorkspaceTree};
    let path = socket();
    let (d, h) = start(&path, Duration::from_secs(60));
    let (f, app_rx) = events();
    let c = Client::connect(&path, f).unwrap();
    let first = sh(&c, None);
    c.watch().unwrap();
    next_layout(&app_rx);
    let dir = std::env::temp_dir().canonicalize().unwrap();
    let cwd = dir.to_string_lossy().into_owned();
    let workspace = Workspace {
        name: Some("t".into()),
        tabs: vec![
            WorkspaceTab {
                title: None,
                tree: WorkspaceTree::Split {
                    dir: Dir::Row,
                    ratio: 0.7,
                    a: Box::new(WorkspaceTree::Leaf {
                        cwd: cwd.clone(),
                        run: Some(Run::Type {
                            commands: vec!["echo layout-$((40+2))".into()],
                            missing: None,
                        }),
                    }),
                    b: Box::new(WorkspaceTree::Leaf {
                        cwd: cwd.clone(),
                        run: Some(Run::Exec {
                            argv: vec!["/bin/sh".into()],
                        }),
                    }),
                },
                focused: 1,
            },
            WorkspaceTab {
                title: Some("two".into()),
                tree: WorkspaceTree::Leaf {
                    cwd: cwd.clone(),
                    run: Some(Run::Type {
                        commands: vec!["no-such-prog-kibann".into()],
                        missing: Some("install it".into()),
                    }),
                },
                focused: 0,
            },
        ],
        active: 1,
    };
    let (pane, tab) = c.act(Action::OpenWorkspace { workspace }).unwrap();
    let l = next_layout(&app_rx);
    assert_eq!(l.tabs.len(), 3);
    let (one, two) = (&l.tabs[1], &l.tabs[2]);
    assert_eq!(l.active, Some(two.id));
    assert_eq!(tab, Some(two.id));
    assert_eq!(pane, Some(two.focused));
    assert_eq!(two.title.as_deref(), Some("two"));
    assert_eq!(one.title, None);
    let panes = one.tree.panes();
    assert_eq!(one.focused, panes[1]);
    assert!(
        matches!(one.tree, proto::layout::Tree::Split { ratio, .. } if (ratio - 0.7).abs() < 1e-9)
    );
    assert!(!panes.contains(&first));

    eventually("the typed command ran", || {
        read(&c, panes[0], ReadSource::Visible).contains("layout-42")
    });
    eventually("the note", || {
        read(&c, two.focused, ReadSource::Visible)
            .contains("kibann: no-such-prog-kibann isn't installed: install it")
    });
    // The pane list says what runs where: the exec'd shell is the pane's
    // own shell, so nothing.
    eventually("the panes' directories", || match c.panes() {
        Ok(list) => list
            .iter()
            .filter(|p| panes.contains(&p.id))
            .all(|p| p.cwd.as_deref() == Some(cwd.as_str())),
        _ => false,
    });
    d.shutdown();
    h.join().unwrap().unwrap();
}

/// A request this daemon doesn't know (from a newer app) gets an error,
/// and the client stays connected: dropping it would take its panes away.
#[test]
fn an_unknown_request_is_answered_not_fatal() {
    use proto::wire::{ServerMsg, read_msg, write_msg};
    use std::os::unix::net::UnixStream;
    let path = socket();
    let (d, h) = start(&path, Duration::from_secs(60));
    let mut s = UnixStream::connect(&path).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut r = s.try_clone().unwrap();
    let next_reply = |r: &mut UnixStream| loop {
        match read_msg::<_, ServerMsg<serde_json::Value>>(r)
            .unwrap()
            .unwrap()
        {
            ServerMsg::Reply { req, reply } => return (req, reply),
            _ => continue,
        }
    };
    write_msg(
        &mut s,
        &serde_json::json!({"t": "act", "req": 7, "action": {"t": "from_the_future"}}),
    )
    .unwrap();
    let (req, reply) = next_reply(&mut r);
    assert_eq!(req, 7);
    assert!(
        matches!(&reply, Reply::Error { code: ErrorCode::Unsupported, message } if message.contains("restart it")),
        "{reply:?}"
    );
    // Still connected: the next request is answered.
    write_msg(
        &mut s,
        &ClientMsg::Hello {
            req: 8,
            version: PROTOCOL_VERSION,
        },
    )
    .unwrap();
    let (req, reply) = next_reply(&mut r);
    assert_eq!(req, 8);
    assert!(matches!(reply, Reply::Hello { .. }), "{reply:?}");
    d.shutdown();
    h.join().unwrap().unwrap();
}

/// Every pane's directory in a saved workspace.
fn dirs(w: &proto::layout::Workspace) -> Vec<String> {
    w.tabs
        .iter()
        .flat_map(|t| t.tree.leaves())
        .filter_map(|l| match l {
            proto::layout::WorkspaceTree::Leaf { cwd, .. } => Some(cwd.clone()),
            _ => None,
        })
        .collect()
}
