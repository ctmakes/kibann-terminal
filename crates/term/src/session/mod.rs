//! A running terminal: shell on a PTY, emulator thread, frame pacing.
//!
//! Threads:
//! - **session**: owns the [`Emulator`]. Handles control messages (input,
//!   resize, acks) before PTY output, so typing never waits behind a flood
//!   of output, and publishes what queries need ([`Session::title`] and
//!   the like) after each pass, so they don't wait on it at all.
//! - **reader**: PTY output to the session thread.
//! - **writer**: bytes from the session thread to the PTY, so a program that
//!   stops reading input can't stall the emulator.
//! - **waiter**: reports the child's exit status.
//!
//! Frames go to any number of views (the app, a phone), paced by
//! [`crate::pacer`]. The screen state (size, scroll, selection, search,
//! hover) is the session's: the views share it, and the last resize wins.

use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use proto::status::AgentState;
use proto::{Frame, InputEvent, ReadSource, Resize};

use crate::cast::{CastWriter, Header};
pub use crate::pacer::{FRAME_INTERVAL, FrameSink, ViewId};
use crate::pty;

mod queue;
mod run;
mod shell;

use run::Recorder;
use shell::Shell;

/// What a session reports to its owner (see [`Session::on_event`]).
#[derive(Debug)]
pub enum Event {
    /// The shell exited, with its exit code when known.
    Exited(Option<u32>),
    /// What runs in the foreground changed (see [`Foreground`]).
    Foreground(Foreground),
}

/// What runs in the pane and where, as far as agent status and git
/// context care.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Foreground {
    /// A known agent (its name, `claude`) and its state, read from its
    /// title and screen.
    pub agent: Option<(String, AgentState)>,
    /// The shell itself is in the foreground (nothing runs in it).
    pub at_shell: bool,
    /// The working directory, as [`Session::cwd`] finds it.
    pub cwd: Option<PathBuf>,
    /// Lines entered so far (Enter, or a newline typed or pasted). A
    /// quick command can start and end between two looks at the
    /// foreground; this still tells that one ran.
    pub entered: u64,
}

/// How often at most to look at what runs in the pane (the foreground
/// program, its directory, an agent's state on screen) while output
/// arrives. The first output after a quiet spell gets a look at once, and
/// one more look follows when output stops.
const LOOK_INTERVAL: Duration = Duration::from_millis(250);

pub type Sink = Box<dyn FnMut(Event) + Send>;

/// What the session thread is told, before any queued output.
enum Msg {
    ChildExited(Option<u32>),
    Input(InputEvent),
    Resize(Resize),
    Ack(ViewId, u64),
    RequestFull(ViewId),
    Theme(proto::theme::Theme),
    Events(Sink),
    View(ViewId, FrameSink),
    Unview(ViewId),
    Show(Vec<u8>),
    Read(ReadSource, Option<usize>, Sender<String>),
    Shutdown,
}

/// What the session thread last saw, for queries that shouldn't wait on
/// it.
#[derive(Default)]
struct Seen {
    title: String,
    /// The directory the shell reported (OSC 7), else the one the OS gave
    /// at the last look.
    cwd: Option<PathBuf>,
    /// The foreground program, when it isn't the shell, at the last look.
    program: Option<Vec<String>>,
    /// Marks seen in the output (see [`crate::read::MarkScanner`]), oldest
    /// first, at most [`MAX_MARKS`].
    marks: VecDeque<(String, i32)>,
}
type Shared = Arc<Mutex<Seen>>;
const MAX_MARKS: usize = 64;

fn seen(shared: &Shared) -> std::sync::MutexGuard<'_, Seen> {
    shared.lock().unwrap_or_else(|e| e.into_inner())
}

/// What to run. Defaults to the user's login shell.
#[derive(Default)]
pub struct Spawn {
    /// Program and arguments; `None` runs the default shell.
    pub argv: Option<Vec<String>>,
    pub cwd: Option<std::path::PathBuf>,
    pub env: Vec<(String, String)>,
}

/// Handle to a session. Dropping it kills the shell and stops the threads.
pub struct Session {
    tx: queue::Sender,
    seen: Shared,
    thread: Option<JoinHandle<()>>,
    killer: Option<pty::Killer>,
    /// The name of the program the session started (its shell).
    shell: Option<String>,
}

impl Session {
    /// Start a shell on a new PTY.
    pub fn spawn(spawn: Spawn, size: Resize) -> io::Result<Self> {
        let mut cmd = pty::Command::new(spawn.argv.as_deref());
        for (k, v) in &spawn.env {
            cmd.env(k, v);
        }
        if let Some(dir) = &spawn.cwd {
            cmd.cwd(dir);
        }
        let pty::Spawned {
            pty,
            mut child,
            reader,
            writer,
        } = pty::spawn(&cmd, size)?;
        let killer = child.killer();
        let pid = child.pid().and_then(|p| i32::try_from(p).ok());
        // Started (exec'd) by now.
        let shell = pid.and_then(sys::process::name);

        let (inbox, tx, output) = queue::new();
        spawn_reader(reader, output)?;
        {
            let tx = tx.clone();
            thread::Builder::new()
                .name("term-waiter".into())
                .spawn(move || tx.send(Msg::ChildExited(child.wait())))?;
        }
        let pty_writer = spawn_writer(writer)?;
        // Until the first look, the directory it started in.
        let dir = spawn
            .cwd
            .filter(|d| d.is_dir())
            .or_else(sys::paths::home_dir);
        let seen = Shared::new(Mutex::new(Seen {
            cwd: dir,
            ..Seen::default()
        }));
        let run = run::Run {
            inbox,
            size,
            pty: pty_writer,
            shell: Some(Shell { pty, pid }),
            report_exit: true,
            rec: debug_recorder(size),
            shared: seen.clone(),
        };
        let thread = thread::Builder::new()
            .name("term-session".into())
            .spawn(move || run::run(run))?;
        Ok(Self {
            tx,
            seen,
            thread: Some(thread),
            killer: Some(killer),
            shell,
        })
    }

    /// A session over caller-provided I/O, for tests and replay: `output`
    /// plays the role of the PTY, and bytes for the PTY go to `input`.
    pub fn with_io(
        size: Resize,
        output: impl Read + Send + 'static,
        input: impl Write + Send + 'static,
    ) -> io::Result<Self> {
        let (inbox, tx, out) = queue::new();
        spawn_reader(Box::new(output), out)?;
        let seen = Shared::default();
        let run = run::Run {
            inbox,
            size,
            pty: spawn_writer(Box::new(input))?,
            shell: None,
            report_exit: false,
            rec: None,
            shared: seen.clone(),
        };
        let thread = thread::Builder::new()
            .name("term-session".into())
            .spawn(move || run::run(run))?;
        Ok(Self {
            tx,
            seen,
            thread: Some(thread),
            killer: None,
            shell: None,
        })
    }

    /// Report the exit and foreground changes to `sink` (replacing any
    /// earlier one). An exit before there is one waits for it.
    pub fn on_event(&self, sink: impl FnMut(Event) + Send + 'static) {
        self.send(Msg::Events(Box::new(sink)));
    }

    /// Send frames to `sink` as view `id`, starting with a full frame.
    /// Replaces an earlier view with the same id (a reloaded frontend).
    pub fn view(&self, id: ViewId, sink: impl FnMut(Frame) + Send + 'static) {
        self.send(Msg::View(id, Box::new(sink)));
    }

    /// Stop sending frames to view `id`.
    pub fn unview(&self, id: ViewId) {
        self.send(Msg::Unview(id));
    }

    pub fn input(&self, e: InputEvent) {
        self.send(Msg::Input(e));
    }

    pub fn resize(&self, size: Resize) {
        self.send(Msg::Resize(size));
    }

    /// View `id` painted every frame up to `seq`.
    pub fn ack(&self, id: ViewId, seq: u64) {
        self.send(Msg::Ack(id, seq));
    }

    /// View `id` missed a frame: it gets a full one next.
    pub fn request_full(&self, id: ViewId) {
        self.send(Msg::RequestFull(id));
    }

    /// Use `theme`'s colors; the screen and scrollback redraw in them.
    pub fn set_theme(&self, theme: proto::theme::Theme) {
        self.send(Msg::Theme(theme));
    }

    /// The shell's working directory: what it last reported (OSC 7), else
    /// what the OS says for the foreground program or the shell, as of at
    /// most [`LOOK_INTERVAL`] after the last output. `None` when unknown.
    pub fn cwd(&self) -> Option<PathBuf> {
        seen(&self.seen).cwd.clone()
    }

    /// The title the tab shows: the program's own, else its name.
    pub fn title(&self) -> String {
        seen(&self.seen).title.clone()
    }

    /// The name of the program the session started, its shell (`zsh`,
    /// `pwsh`), when known.
    pub fn shell(&self) -> Option<&str> {
        self.shell.as_deref()
    }

    /// The program running in the foreground, `argv[0]` first, when it
    /// isn't the shell itself. `None` at the prompt, or when unknown. As
    /// fresh as [`Session::cwd`].
    pub fn program(&self) -> Option<Vec<String>> {
        seen(&self.seen).program.clone()
    }

    /// Put `text` on the screen as if the program had printed it, without
    /// it reaching the program: Kibann's own notes in a pane.
    pub fn show(&self, text: &str) {
        self.send(Msg::Show(text.as_bytes().to_vec()));
    }

    /// The pane's text (see [`crate::read::text`]). `None` if the session
    /// is gone, or still busy with one pass after two seconds.
    pub fn read(&self, source: ReadSource, lines: Option<usize>) -> Option<String> {
        let (tx, rx) = mpsc::channel();
        self.send(Msg::Read(source, lines, tx));
        rx.recv_timeout(Duration::from_secs(2)).ok()
    }

    /// The code printed with `mark`, once the output has carried it.
    pub fn mark(&self, mark: &str) -> Option<i32> {
        let seen = seen(&self.seen);
        seen.marks
            .iter()
            .rev()
            .find(|(m, _)| m == mark)
            .map(|(_, c)| *c)
    }

    fn send(&self, m: Msg) {
        self.tx.send(m);
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Some(k) = &self.killer {
            k.kill();
        }
        self.tx.send(Msg::Shutdown);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// The program's output to the session thread, until it ends or nothing
/// reads it.
fn spawn_reader(mut r: Box<dyn Read + Send>, out: queue::OutputSender) -> io::Result<()> {
    thread::Builder::new()
        .name("term-reader".into())
        .spawn(move || {
            let mut buf = vec![0u8; 64 * 1024];
            loop {
                match r.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        if !out.send(buf[..n].to_vec()) {
                            break;
                        }
                    }
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }
        })?;
    Ok(())
}

fn spawn_writer(mut w: Box<dyn Write + Send>) -> io::Result<Sender<Vec<u8>>> {
    let (tx, rx) = mpsc::channel::<Vec<u8>>();
    thread::Builder::new()
        .name("term-writer".into())
        .spawn(move || {
            for data in rx {
                if w.write_all(&data).and_then(|_| w.flush()).is_err() {
                    break;
                }
            }
        })?;
    Ok(tx)
}

/// `KIBANN_RECORD=path.cast` records the session for debugging: program
/// output, the bytes sent to it, and each input event as a marker.
fn debug_recorder(size: Resize) -> Option<Recorder> {
    let path = std::env::var_os("KIBANN_RECORD")?;
    let file = std::fs::File::create(&path).ok()?;
    let header = Header {
        width: size.cols,
        height: size.rows,
    };
    CastWriter::new(file, header, None).ok()
}
