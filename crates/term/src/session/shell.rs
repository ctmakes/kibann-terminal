//! What runs on a session's pty, as the OS tells it: the foreground
//! program, its directory, the agent it is.

use std::path::PathBuf;

use proto::status::AgentState;

use crate::emulator::Emulator;
use crate::pty::Pty;

use super::Foreground;

/// The real pty side of a session: the pty and the program started on it.
pub(super) struct Shell {
    pub(super) pty: Pty,
    pub(super) pid: Option<i32>,
}

impl Shell {
    /// The foreground program's process (group leader), else the shell's
    /// newest descendant, else the shell.
    pub(super) fn foreground(&self) -> Option<i32> {
        self.pty.foreground().or_else(|| {
            let shell = self.pid?;
            Some(sys::process::newest_descendant(shell).unwrap_or(shell))
        })
    }

    /// The directory of `fg` (the foreground program), else the shell's.
    pub(super) fn cwd(&self, fg: Option<i32>) -> Option<PathBuf> {
        fg.and_then(sys::process::cwd)
            .or_else(|| sys::process::cwd(self.pid?))
    }

    /// What runs in the foreground (`fg`), and its arguments when it isn't
    /// the shell.
    pub(super) fn look(
        &self,
        fg: Option<i32>,
        emu: &Emulator,
    ) -> (Foreground, Option<Vec<String>>) {
        let at_shell = fg.is_some() && fg == self.pid;
        let argv = fg.and_then(sys::process::argv);
        let agent = fg.and_then(|pid| {
            let name = sys::process::name(pid).unwrap_or_default();
            agent::identify(&name, argv.as_deref().unwrap_or_default())
        });
        let agent = agent.map(|a| {
            let text =
                crate::read::text(emu.terminal(), emu.size(), proto::ReadSource::Visible, None)
                    .unwrap_or_default();
            let lines: Vec<&str> = text.lines().collect();
            let state = match agent::detect(a, &emu.title(), &lines) {
                agent::State::Idle => AgentState::Idle,
                agent::State::Working => AgentState::Working,
                agent::State::Blocked => AgentState::Blocked,
            };
            (a.name().to_owned(), state)
        });
        let program = argv.filter(|a| !at_shell && !a.is_empty());
        let fg = Foreground {
            agent,
            at_shell,
            cwd: emu.reported_dir().or_else(|| self.cwd(fg)),
            entered: 0,
        };
        (fg, program)
    }
}
