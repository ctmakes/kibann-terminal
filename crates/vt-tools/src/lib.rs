//! Dev tools for the terminal, in no shipped program: reading recordings
//! ([`cast`]) and replaying them through the emulator into the frames a
//! pane would send ([`replay`]). `vt-record` makes recordings, `vt-replay`
//! turns them into the frame files the renderer's harness plays, and
//! `tests/recordings.rs` keeps those files current.

pub mod cast;
pub mod replay;
