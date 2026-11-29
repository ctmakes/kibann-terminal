//! The daemon with a POSIX shell in its panes: scripts, job control,
//! agents, git.

#![cfg(unix)]

mod common;

use std::path::Path;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use client::{Client, ClientEvent};
use common::*;
use proto::ReadSource;
use proto::TextScreen;
use proto::git::PaneDir;
use proto::layout::{Action, Dir, PaneId};
use proto::status::AgentState;
use proto::wire::{ClientMsg, ErrorCode, PROTOCOL_VERSION, Reply};

/// A new tab running `script` in a POSIX shell.
fn sh_c(c: &Client, script: &str) -> PaneId {
    new_tab(c, vec!["/bin/sh".into(), "-c".into(), script.into()])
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
fn sessions_keep_running_while_detached() {
    let path = socket();
    let (d, h) = start(&path, Duration::from_secs(60));
    let s = {
        let (f, rx) = events();
        let c = Client::connect(&path, f).unwrap();
        let s = shell(&c);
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
    let keep = shell(&c);
    assert_eq!(c.watch().unwrap().panes(), vec![keep]);
    assert_eq!(next_layout(&rx).panes(), vec![keep]); // the same, as an event
    let s = sh_c(&c, "sleep 0.2; exit 3");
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
fn panes_can_be_read_and_marks_seen() {
    let path = socket();
    let (d, h) = start(&path, Duration::from_secs(60));
    let (f, _rx) = events();
    let c = Client::connect(&path, f).unwrap();
    let s = shell(&c);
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
fn a_client_that_stops_reading_stalls_nobody() {
    let path = socket();
    let (d, h) = start(&path, Duration::from_secs(60));
    // This client's callback blocks on its first frame, so it stops reading.
    let gate = Arc::new(Mutex::new(()));
    let held = gate.lock().unwrap();
    let g = gate.clone();
    let stuck = Client::connect(&path, move |_e: ClientEvent| {
        drop(g.lock());
    })
    .unwrap();
    let flood = sh_c(&stuck, "while :; do echo flood flood flood flood; done");
    stuck.send(&ClientMsg::Attach { pane: flood }).unwrap();
    // Acks keep the flood's frames coming, to fill the socket and the outbox.
    for seq in 1..200 {
        stuck.send(&ClientMsg::Ack { pane: flood, seq }).unwrap();
    }

    let (f, rx) = events();
    let c = Client::connect(&path, f).unwrap();
    let s = shell(&c);
    c.send(&ClientMsg::Attach { pane: s }).unwrap();
    type_text(&c, s, "echo fine-$((2+3))\r");
    wait_for(&c, &rx, s, "fine-5");
    drop(held);
    d.shutdown();
    h.join().unwrap().unwrap();
}

#[test]
fn a_stale_socket_is_replaced() {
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
    assert!(path.exists());

    d.shutdown();
    h.join().unwrap().unwrap();
}

/// Median time from a typed character to the frame that shows it.
/// Apply and ack frames for `s` until a line ends with `marker`.
fn shows(
    c: &Client,
    rx: &Receiver<ClientEvent>,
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
        if let Some(f) = frame_for(&ev, s) {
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

fn echo_latency(c: &Client, rx: &Receiver<ClientEvent>, s: PaneId) -> Duration {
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
            if let Some(f) = frame_for(&ev, s) {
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
    let s = shell(&c);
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
fn next_status(rx: &Receiver<ClientEvent>, pane: PaneId, state: Option<AgentState>) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(left) {
            Ok(ClientEvent::Status(m)) if m.get(&pane).map(|s| s.state) == state => return,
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
    let first = shell(&tool);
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
    let first = shell(&app);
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
fn next_git(rx: &Receiver<ClientEvent>, pane: PaneId, what: &str, f: impl Fn(&PaneDir) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(left) {
            Ok(ClientEvent::Git(m)) if m.get(&pane).is_some_and(&f) => return,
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

#[test]
fn stopping_saves_the_layout_and_says_what_was_running() {
    let path = socket();
    let file = path.parent().unwrap().join("state").join("layout.json");
    let (d, h) = start(&path, Duration::from_secs(60));
    // A delay no test waits out: only the stop writes the file.
    d.save_layout_to(file.clone(), Duration::from_secs(600));
    let (f, _rx) = events();
    let c = Client::connect(&path, f).unwrap();
    let first = shell(&c);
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
    let first = shell(&c);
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
