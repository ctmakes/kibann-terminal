//! The session thread: owns the emulator, takes control messages before
//! output, paces frames, looks at what runs in the pane.

use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use proto::{InputEvent, MouseAction, Resize};

use super::queue::{In, Inbox};
use super::shell::Shell;
use super::{Event, Foreground, LOOK_INTERVAL, MAX_MARKS, Msg, Shared, Sink, seen};
use crate::cast::CastWriter;
use crate::emulator::Emulator;
use crate::pacer::Pacer;
use crate::selection::AUTOSCROLL_INTERVAL;

/// How much output to process before checking whether a frame is due.
const OUTPUT_BUDGET: usize = 1 << 20;
/// How long to wait for the last output after the child exits. ConPTY may
/// never report the end of output on its own.
const EXIT_GRACE: Duration = Duration::from_millis(200);
/// How often to look with no output, for what changes silently (a `cd` in
/// a script).
const LOOK_IDLE: Duration = Duration::from_secs(2);
/// How long one pass of searching may take, and the pause between passes.
const FIND_SLICE: Duration = Duration::from_millis(4);

pub(super) type Recorder = CastWriter<std::fs::File>;

/// Whether `e` enters a line.
fn enters(e: &InputEvent) -> bool {
    use proto::KeyAction;
    match e {
        InputEvent::Key {
            action: KeyAction::Press | KeyAction::Repeat,
            code,
            composing: false,
            ..
        } => code == "Enter" || code == "NumpadEnter",
        InputEvent::Text { data } | InputEvent::Paste { data } => data.contains(['\r', '\n']),
        _ => false,
    }
}

/// Bytes the emulator has for the program (keys, replies to queries).
fn send_outbox(emu: &mut Emulator, pty: &Sender<Vec<u8>>, rec: &mut Option<Recorder>) {
    let out = emu.take_outbox();
    if !out.is_empty() {
        if let Some(r) = rec {
            let _ = r.input(&out);
            let _ = r.flush();
        }
        let _ = pty.send(out);
    }
}

pub(super) struct Run {
    pub(super) inbox: Inbox,
    pub(super) size: Resize,
    /// Bytes for the program.
    pub(super) pty: Sender<Vec<u8>>,
    /// The real pty; `None` for a session over other I/O.
    pub(super) shell: Option<Shell>,
    pub(super) report_exit: bool,
    pub(super) rec: Option<Recorder>,
    pub(super) shared: Shared,
}

pub(super) fn run(r: Run) {
    let Run {
        inbox,
        size,
        pty,
        shell,
        report_exit,
        mut rec,
        shared,
    } = r;
    let mut scanner = crate::read::MarkScanner::default();
    let Ok(mut emu) = Emulator::new(size) else {
        return;
    };
    let mut p = Pacer::default();
    let mut owner: Option<Sink> = None;
    let mut output_done = false;
    // Exit code and when it arrived.
    let mut exit: Option<(Option<u32>, Instant)> = None;
    let mut exit_sent = false;
    let mut deadline: Option<Instant> = None;
    // Next autoscroll step while a selection drag is held past an edge.
    let mut autoscroll: Option<Instant> = None;
    // When to search on, while a search has more scrollback to look through.
    let mut find_due: Option<Instant> = None;
    // The next look at what runs in the pane, the last one, and what it saw.
    let mut look_due: Option<Instant> = shell.as_ref().map(|_| Instant::now());
    let mut looked: Option<Instant> = None;
    let mut foreground: Option<Foreground> = None;
    let mut os_cwd: Option<PathBuf> = seen(&shared).cwd.clone();
    let mut entered: u64 = 0;

    loop {
        let exit_wait = exit
            .filter(|_| !output_done && !exit_sent)
            .map(|(_, t)| t + EXIT_GRACE);
        let wake = [deadline, exit_wait, autoscroll, look_due, find_due]
            .into_iter()
            .flatten()
            .min();
        let Ok(first) = inbox.wait(wake, !output_done) else {
            return;
        };

        let mut budget = OUTPUT_BUDGET;
        let mut next = first;
        while let Some(m) = next.take() {
            let control = matches!(m, In::Msg(_));
            match m {
                In::Output(data) => {
                    budget = budget.saturating_sub(data.len());
                    emu.write(&data);
                    p.changed();
                    if let Some(due) = look_due {
                        let now = Instant::now();
                        let soon = looked.map_or(now, |t| (t + LOOK_INTERVAL).max(now));
                        look_due = Some(due.min(soon));
                    }
                    scanner.scan(&data, |mark, code| {
                        let marks = &mut seen(&shared).marks;
                        if marks.len() == MAX_MARKS {
                            marks.pop_front();
                        }
                        marks.push_back((mark, code));
                    });
                    if let Some(r) = &mut rec {
                        let _ = r.output(&data);
                    }
                }
                In::End => output_done = true,
                In::Msg(Msg::ChildExited(code)) => exit = Some((code, Instant::now())),
                In::Msg(Msg::Input(e)) => {
                    if let Some(r) = &mut rec
                        && !matches!(
                            e,
                            InputEvent::Mouse {
                                action: MouseAction::Motion,
                                ..
                            } | InputEvent::Hover { .. }
                        )
                    {
                        let _ = r.marker(&serde_json::to_string(&e).unwrap_or_default());
                    }
                    if enters(&e) {
                        entered += 1;
                    }
                    let _ = emu.input(&e);
                    // Selection and scrolling change the screen with no output.
                    p.changed();
                }
                In::Msg(Msg::Resize(s)) => {
                    if let Some(r) = &mut rec {
                        let _ = r.resize(s.cols, s.rows);
                    }
                    if let Ok(true) = emu.resize(s) {
                        if let Some(sh) = &shell {
                            let _ = sh.pty.resize(s);
                        }
                        p.changed_all();
                    }
                }
                In::Msg(Msg::Ack(id, seq)) => p.ack(id, seq),
                In::Msg(Msg::RequestFull(id)) => p.request_full(id),
                In::Msg(Msg::Theme(t)) => {
                    let _ = emu.set_theme(&t);
                    p.changed_all();
                }
                In::Msg(Msg::Events(sink)) => {
                    owner = Some(sink);
                    // It hears what runs now, even if an earlier look saw it.
                    foreground = None;
                    if look_due.is_some() {
                        look_due = Some(Instant::now());
                    }
                }
                In::Msg(Msg::View(id, sink)) => p.add_view(id, sink),
                In::Msg(Msg::Unview(id)) => p.remove_view(id),
                In::Msg(Msg::Show(data)) => {
                    emu.write(&data);
                    p.changed();
                }
                In::Msg(Msg::Read(source, lines, reply)) => {
                    let text = crate::read::text(emu.terminal(), emu.size(), source, lines);
                    let _ = reply.send(text.unwrap_or_default());
                }
                In::Msg(Msg::Shutdown) => return,
            }
            // What a key or a reply to the program sends goes out now,
            // not after the rest of the output in this pass.
            if control {
                send_outbox(&mut emu, &pty, &mut rec);
            }
            // Control messages keep coming through after the output budget.
            next = inbox.next(budget > 0 && !output_done);
        }

        let now = Instant::now();
        let look = look_due.is_some_and(|due| now >= due);
        // Paths in links are relative to the shell's directory. Only looked
        // up while hovering, and only when the shell doesn't report it.
        let hover_cwd = emu.hovering() && emu.reported_dir().is_none();
        // The foreground program changes as programs start, exit or exec,
        // which comes with output; the lookup is a syscall or two, made
        // once for everything in this pass that needs it.
        let fg = shell
            .as_ref()
            .filter(|_| p.dirty() || hover_cwd || look)
            .map(|sh| (sh, sh.foreground()));
        if let Some((sh, pid)) = fg {
            if p.dirty() {
                emu.set_program_name(pid.and_then(sys::process::name));
            }
            if hover_cwd {
                emu.set_cwd(sh.cwd(pid));
            }
        }

        send_outbox(&mut emu, &pty, &mut rec);

        if emu.autoscrolling() {
            let due = *autoscroll.get_or_insert(now + AUTOSCROLL_INTERVAL);
            if now >= due {
                let _ = emu.autoscroll_tick();
                p.changed();
                autoscroll = Some(now + AUTOSCROLL_INTERVAL);
            }
        } else {
            autoscroll = None;
        }
        // Searching: a slice of work per pass (output and input go first),
        // and again shortly while the scrollback isn't all searched.
        if emu.finding() && (p.dirty() || find_due.is_some_and(|t| now >= t)) {
            let more = emu.find_work(FIND_SLICE);
            find_due = more.then(|| now + FIND_SLICE);
            p.changed();
        } else if !emu.finding() {
            find_due = None;
        }
        deadline = p.tick(&mut emu, now);

        let mut program = None;
        if look && let Some((sh, pid)) = fg {
            look_due = Some(now + LOOK_IDLE);
            looked = Some(now);
            let (fg, argv) = sh.look(pid, &emu);
            os_cwd = fg.cwd.clone();
            program = Some(argv);
            let fg = Foreground { entered, ..fg };
            if foreground.as_ref() != Some(&fg) {
                foreground = Some(fg.clone());
                if let Some(sink) = owner.as_mut() {
                    sink(Event::Foreground(fg));
                }
            }
        }
        {
            let mut seen = seen(&shared);
            let title = emu.title();
            if seen.title != title {
                seen.title = title;
            }
            seen.cwd = emu.reported_dir().or_else(|| os_cwd.clone());
            if let Some(argv) = program {
                seen.program = argv;
            }
        }

        if report_exit
            && let Some((code, at)) = exit
            && (output_done || now >= at + EXIT_GRACE)
            && !exit_sent
            && let Some(sink) = owner.as_mut()
        {
            // The last output goes on screen first, to the views keeping
            // up (a captured frame before it).
            p.flush(&mut emu, now);
            sink(Event::Exited(code));
            exit_sent = true;
        }
    }
}
