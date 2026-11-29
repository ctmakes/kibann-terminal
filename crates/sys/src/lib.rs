//! Everything that asks the OS, and most of the workspace's `unsafe`: where
//! Kibann's files and socket live ([`paths`]), writing a file whole
//! ([`fs`]), where the daemon and its
//! clients meet ([`endpoint`]), what a process is ([`process`]), starting
//! one that outlives its starter ([`spawn`]), and the terminal a command
//! line program runs in ([`tty`]).
//!
//! A leaf crate with no terminal emulator, so its Windows half builds and is
//! checked anywhere: `cargo check -p sys --target x86_64-pc-windows-msvc`.

pub mod endpoint;
pub mod fs;
pub mod paths;
pub mod process;
pub mod spawn;
#[cfg(unix)]
pub mod tty;
