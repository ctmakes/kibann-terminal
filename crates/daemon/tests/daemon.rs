//! The daemon with real shells, over a real socket (a named pipe on
//! Windows). Those that need a POSIX shell are in `unix.rs`.

mod common;

use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

use client::{Client, ClientEvent};
use common::*;
use daemon::server::{Daemon, SocketConfig, serve_socket};
use proto::layout::{Action, Dir};
use proto::wire::{ClientMsg, PROTOCOL_VERSION, Reply};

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
    let s = shell(&c);
    c.send(&ClientMsg::Attach { pane: s }).unwrap();
    let (line, shown) = echo("hi");
    type_text(&c, s, &line);
    wait_for(&c, &rx, s, &shown);
    d.shutdown();
    h.join().unwrap().unwrap();
    assert!(!path.exists(), "socket removed on exit");
}

#[test]
fn two_clients_see_the_same_pane() {
    let path = socket();
    let (d, h) = start(&path, Duration::from_secs(60));
    let (f, rx) = events();
    let a = Client::connect(&path, f).unwrap();
    let (f, rx2) = events();
    let b = Client::connect(&path, f).unwrap();
    let s = shell(&a);
    a.send(&ClientMsg::Attach { pane: s }).unwrap();
    b.send(&ClientMsg::Attach { pane: s }).unwrap();
    let (line, shown) = echo("both");
    type_text(&a, s, &line);
    wait_for(&a, &rx, s, &shown);
    wait_for(&b, &rx2, s, &shown);
    // One leaving doesn't stop the other's frames.
    drop(b);
    let (line, shown) = echo("still");
    type_text(&a, s, &line);
    wait_for(&a, &rx, s, &shown);
    d.shutdown();
    h.join().unwrap().unwrap();
}

#[test]
fn layout_changes_reach_the_watcher_but_its_own_focus_changes_dont() {
    let path = socket();
    let (d, h) = start(&path, Duration::from_secs(60));
    let (f, app_rx) = events();
    let app = Client::connect(&path, f).unwrap();
    let first = shell(&app);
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
            argv: Some(shell_argv()),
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
fn the_daemon_exits_when_nothing_is_left() {
    let path = socket();
    let (_d, h) = start(&path, Duration::from_millis(300));
    {
        let (f, _rx) = events();
        let c = Client::connect(&path, f).unwrap();
        let s = shell(&c);
        c.act(Action::Close { pane: s }).unwrap();
    }
    let start = Instant::now();
    h.join().unwrap().unwrap();
    assert!(start.elapsed() < Duration::from_secs(3));
    assert!(!path.exists());
}

#[test]
fn a_second_daemon_on_a_live_socket_gives_up() {
    let path = socket();
    let (d, h) = start(&path, Duration::from_secs(60));
    let other = Daemon::new("other");
    let cfg = SocketConfig {
        socket: path.clone(),
        idle_exit: Duration::from_secs(1),
    };
    let e = serve_socket(&other, &cfg).unwrap_err();
    assert_eq!(e.kind(), std::io::ErrorKind::AddrInUse);
    assert!(client::lock_held(&path));
    // The first one still answers.
    let c = Client::connect(&path, |_| {}).unwrap();
    assert_eq!(c.hello().unwrap().build, "test-build");
    drop(c);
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

    let s = shell(&clients[0].0);
    for (c, _) in &clients {
        assert_eq!(c.layout().unwrap().panes(), vec![s]);
    }
    clients[0].0.send(&ClientMsg::Shutdown).unwrap();
    // Every client sees the daemon go.
    for (_, rx) in &clients {
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(ClientEvent::Disconnected) => break,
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

#[test]
fn a_theme_reaches_every_session_and_new_ones() {
    let path = socket();
    let (d, h) = start(&path, Duration::from_secs(60));
    let (f, rx) = events();
    let c = Client::connect(&path, f).unwrap();
    let a = shell(&c);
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

    let b = shell(&c);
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
    let a = shell(&c);
    c.send(&ClientMsg::Attach { pane: a }).unwrap();
    frame_with_bg(&c, &rx, a, 0xffffff);
    d.shutdown();
    h.join().unwrap().unwrap();
}
