//! Workspace files: tabs and splits, with a directory and a command per pane,
//! written by hand (or by `kibann workspace save`) and opened with `kibann
//! workspace open`. TOML, because splits nest. See `plans/layouts.md`.
//!
//! The format: [`parse_text`] reads one ([`parse`]); [`write`] goes the
//! other way, from the layout on screen ([`save`]). Where they're found
//! ([`find`], [`list`]) and which may run their commands without asking
//! ([`needs_asking`], [`trust`]). Shared by the `kibann workspace` commands
//! and the app.

mod find;
mod parse;
mod save;
mod trust;
mod write;

#[cfg(test)]
mod tests;

pub use find::*;
pub use parse::*;
pub use save::*;
pub use trust::*;
pub use write::*;
