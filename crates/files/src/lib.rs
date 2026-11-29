//! The user's files, shared by the app and the CLI: the config file
//! ([`config`]) and themes ([`themes`]), what a shortcut or menu item asks
//! for ([`command`]), workspace files ([`workspace`]: the format, where
//! they're found and whether they may run their commands), and the screens and parts the window is
//! made of ([`screens`]). The daemon doesn't read any of them; it's given
//! what they say.

pub mod command;
pub mod config;
pub mod screens;
pub mod themes;
mod trust;
pub mod workspace;

#[cfg(test)]
mod tests {
    /// The constants ts-rs can't express, beside its output (proto writes
    /// its own in `constants.ts`).
    #[test]
    fn export_constants() {
        let out = format!(
            "// Generated from crates/files/src/screens/api.rs by `cargo test -p files`. Do not edit.\n\n\
             /** The parts API's version (`kibann.api`). */\nexport const PART_API = {};\n",
            crate::screens::PART_API
        );
        // Set (absolute) by .cargo/config.toml, like ts-rs's own output.
        let dir = std::env::var("TS_RS_EXPORT_DIR").expect("TS_RS_EXPORT_DIR");
        std::fs::write(std::path::Path::new(&dir).join("parts.ts"), out).unwrap();
    }
}
