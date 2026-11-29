//! Writing asciicast v2 recordings (`KIBANN_RECORD`; reading them is
//! `vt-tools`): a JSON header line, then one `[time, code, data]` line per
//! event. Readable by asciinema's tools.
//!
//! <https://docs.asciinema.org/manual/asciicast/v2/>

use std::io::{self, Write};
use std::time::Instant;

use serde_json::json;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header {
    pub width: u16,
    pub height: u16,
}

/// Turns a byte stream into UTF-8 text, holding back a sequence split
/// across reads. Invalid bytes become U+FFFD.
#[derive(Default)]
pub struct Utf8Stream {
    pending: Vec<u8>,
}

impl Utf8Stream {
    pub fn push(&mut self, bytes: &[u8]) -> String {
        self.pending.extend_from_slice(bytes);
        let mut out = String::new();
        let mut rest: &[u8] = &self.pending;
        loop {
            match std::str::from_utf8(rest) {
                Ok(s) => {
                    out.push_str(s);
                    rest = &[];
                    break;
                }
                Err(e) => {
                    let (ok, tail) = rest.split_at(e.valid_up_to());
                    out.push_str(std::str::from_utf8(ok).unwrap());
                    match e.error_len() {
                        Some(n) => {
                            out.push('\u{fffd}');
                            rest = &tail[n..];
                        }
                        // Incomplete sequence at the end: wait for more.
                        None => {
                            rest = tail;
                            break;
                        }
                    }
                }
            }
        }
        self.pending = rest.to_vec();
        out
    }
}

/// Writes a recording as it happens.
pub struct CastWriter<W: Write> {
    w: W,
    start: Instant,
    out: Utf8Stream,
}

impl<W: Write> CastWriter<W> {
    pub fn new(mut w: W, header: Header, command: Option<&str>) -> io::Result<Self> {
        let mut h = json!({
            "version": 2,
            "width": header.width,
            "height": header.height,
            "env": { "TERM": crate::emulator::TERMINFO_NAME },
        });
        if let Some(c) = command {
            h["command"] = json!(c);
        }
        writeln!(w, "{h}")?;
        Ok(Self {
            w,
            start: Instant::now(),
            out: Utf8Stream::default(),
        })
    }

    fn event(&mut self, code: &str, data: &str) -> io::Result<()> {
        let t = (self.start.elapsed().as_secs_f64() * 1e6).round() / 1e6;
        writeln!(self.w, "{}", json!([t, code, data]))
    }

    pub fn output(&mut self, bytes: &[u8]) -> io::Result<()> {
        let s = self.out.push(bytes);
        if s.is_empty() {
            Ok(())
        } else {
            self.event("o", &s)
        }
    }

    /// Bytes sent to the program (keys, paste, device responses).
    pub fn input(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.event("i", &String::from_utf8_lossy(bytes))
    }

    /// A note for whoever reads the recording; players skip markers.
    pub fn marker(&mut self, label: &str) -> io::Result<()> {
        self.event("m", label)
    }

    pub fn resize(&mut self, cols: u16, rows: u16) -> io::Result<()> {
        self.event("r", &format!("{cols}x{rows}"))
    }

    pub fn flush(&mut self) -> io::Result<()> {
        self.w.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf8_split_across_reads() {
        let mut u = Utf8Stream::default();
        let bytes = "a日b".as_bytes();
        assert_eq!(u.push(&bytes[..2]), "a");
        assert_eq!(u.push(&bytes[2..]), "日b");
        assert_eq!(u.push(b"\xff!"), "\u{fffd}!");
    }
}
