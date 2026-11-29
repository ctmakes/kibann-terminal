//! `kibann watch SECS -- CMD...`: run CMD every SECS seconds, showing its
//! output in place of the last. Works where `watch` isn't installed
//! (macOS) or doesn't exist (Windows).

use std::io::{self, Write};
use std::time::Duration;

use files::workspace;

use crate::args::Args;
use crate::{Out, usage};

pub fn run(a: &Args) -> Out {
    let args = &a.pos;
    let secs: f64 = args
        .first()
        .and_then(|s| s.parse().ok())
        .filter(|s: &f64| *s >= 0.1 && s.is_finite())
        .ok_or_else(|| usage("watch SECS -- CMD...: SECS is how often, in seconds"))?;
    let mut cmd: &[String] = &args[1..];
    if cmd.first().is_some_and(|a| a == "--") {
        cmd = &cmd[1..];
    }
    let Some((prog, rest)) = cmd.split_first() else {
        return Err(usage("watch SECS -- CMD...: which command?"));
    };
    let shown = workspace::shell_line(cmd);
    loop {
        let mut screen = format!("\x1b[H\x1b[2mEvery {secs}s: {shown}\x1b[0m\x1b[K\n\x1b[K\n");
        match std::process::Command::new(prog)
            .args(rest)
            .stdin(std::process::Stdio::null())
            .output()
        {
            Ok(o) => {
                for part in [&o.stdout, &o.stderr] {
                    for line in String::from_utf8_lossy(part).lines() {
                        screen.push_str(line);
                        screen.push_str("\x1b[K\n");
                    }
                }
            }
            Err(e) => screen.push_str(&format!("kibann watch: can't run {prog}: {e}\x1b[K\n")),
        }
        // Clear what's left of the last run below.
        screen.push_str("\x1b[J");
        let mut out = io::stdout().lock();
        if out
            .write_all(screen.as_bytes())
            .and_then(|_| out.flush())
            .is_err()
        {
            return Ok(None);
        }
        drop(out);
        std::thread::sleep(Duration::from_secs_f64(secs));
    }
}
