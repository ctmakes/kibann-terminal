//! ConPTY, through portable-pty for now: the Windows port replaces it with
//! our own (`plans/windows.md`).

use std::io;
use std::sync::Mutex;

use portable_pty::{ChildKiller, CommandBuilder, MasterPty, PtySize, native_pty_system};
use proto::Resize;

use super::{Command, Spawned};

pub struct Pty {
    master: Box<dyn MasterPty + Send>,
}

pub struct Child {
    child: Box<dyn portable_pty::Child + Send + Sync>,
}

pub struct Killer {
    killer: Mutex<Box<dyn ChildKiller + Send + Sync>>,
}

fn pty_size(size: Resize) -> PtySize {
    let (rows, cols, pixel_width, pixel_height) = super::cells(size);
    PtySize {
        rows,
        cols,
        pixel_width,
        pixel_height,
    }
}

fn builder(cmd: &Command) -> CommandBuilder {
    let mut b = match cmd.argv.as_deref() {
        Some([program, args @ ..]) => {
            let mut b = CommandBuilder::new(program);
            b.args(args);
            b
        }
        _ => CommandBuilder::new_default_prog(),
    };
    for k in &cmd.remove {
        b.env_remove(k);
    }
    for (k, v) in &cmd.env {
        b.env(k, v);
    }
    let dir = cmd
        .cwd
        .clone()
        .filter(|d| d.is_dir())
        .or_else(sys::paths::home_dir);
    if let Some(d) = dir {
        b.cwd(d);
    }
    b
}

pub fn spawn(cmd: &Command, size: Resize) -> io::Result<Spawned> {
    let pair = native_pty_system()
        .openpty(pty_size(size))
        .map_err(io::Error::other)?;
    let child = pair
        .slave
        .spawn_command(builder(cmd))
        .map_err(io::Error::other)?;
    // Our copy of the slave must close, or reads never see the end.
    drop(pair.slave);
    let reader = pair.master.try_clone_reader().map_err(io::Error::other)?;
    let writer = pair.master.take_writer().map_err(io::Error::other)?;
    Ok(Spawned {
        pty: super::Pty(Pty {
            master: pair.master,
        }),
        child: super::Child(Child { child }),
        reader,
        writer,
    })
}

impl Pty {
    pub fn resize(&self, size: Resize) -> io::Result<()> {
        self.master.resize(pty_size(size)).map_err(io::Error::other)
    }

    pub fn foreground(&self) -> Option<i32> {
        None
    }
}

impl Child {
    pub fn pid(&self) -> Option<u32> {
        self.child.process_id()
    }

    pub fn killer(&self) -> Killer {
        Killer {
            killer: Mutex::new(self.child.clone_killer()),
        }
    }

    pub fn wait(&mut self) -> Option<u32> {
        self.child.wait().ok().map(|s| s.exit_code())
    }

    pub fn try_wait(&mut self) -> io::Result<Option<u32>> {
        Ok(self.child.try_wait()?.map(|s| s.exit_code()))
    }
}

impl Killer {
    pub fn kill(&self) {
        let _ = self.killer.lock().unwrap_or_else(|e| e.into_inner()).kill();
    }
}
