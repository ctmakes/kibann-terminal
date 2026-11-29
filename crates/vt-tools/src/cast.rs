//! Reading asciicast v2 recordings, as `term::cast` writes them.
//!
//! <https://docs.asciinema.org/manual/asciicast/v2/>

use serde_json::Value;
pub use term::cast::{CastWriter, Header};

#[derive(Debug, Clone, PartialEq)]
pub enum CastEvent {
    /// Seconds since the start, program output.
    Output(f64, String),
    Input(f64, String),
    Resize(f64, u16, u16),
}

impl CastEvent {
    pub fn time(&self) -> f64 {
        match self {
            Self::Output(t, _) | Self::Input(t, _) | Self::Resize(t, ..) => *t,
        }
    }
}

/// Parse a whole recording. Markers and unknown event codes are skipped.
pub fn parse(text: &str) -> Result<(Header, Vec<CastEvent>), String> {
    let mut lines = text.lines().filter(|l| !l.trim().is_empty());
    let first = lines.next().ok_or("empty recording")?;
    let h: Value = serde_json::from_str(first).map_err(|e| format!("header: {e}"))?;
    if h["version"] != 2 {
        return Err(format!("unsupported asciicast version {}", h["version"]));
    }
    let dim = |k: &str| {
        h[k].as_u64()
            .and_then(|v| u16::try_from(v).ok())
            .filter(|v| *v > 0)
            .ok_or(format!("header: bad {k}"))
    };
    let header = Header {
        width: dim("width")?,
        height: dim("height")?,
    };

    let mut events = Vec::new();
    for (i, line) in lines.enumerate() {
        let bad = |what: &str| format!("event {}: {what}", i + 1);
        let v: Value = serde_json::from_str(line).map_err(|e| bad(&e.to_string()))?;
        let t = v[0].as_f64().ok_or_else(|| bad("no time"))?;
        let data = v[2].as_str().ok_or_else(|| bad("no data"))?;
        match v[1].as_str() {
            Some("o") => events.push(CastEvent::Output(t, data.to_owned())),
            Some("i") => events.push(CastEvent::Input(t, data.to_owned())),
            Some("r") => {
                let (w, h) = data
                    .split_once('x')
                    .ok_or_else(|| bad("resize is not WxH"))?;
                let n = |s: &str| {
                    s.trim()
                        .parse::<u16>()
                        .map_err(|_| bad("resize is not WxH"))
                };
                events.push(CastEvent::Resize(t, n(w)?, n(h)?));
            }
            _ => {}
        }
    }
    Ok((header, events))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_then_parse() {
        let mut buf = Vec::new();
        {
            let mut w = CastWriter::new(
                &mut buf,
                Header {
                    width: 80,
                    height: 24,
                },
                Some("vim"),
            )
            .unwrap();
            w.output(b"hi\x1b[0m").unwrap();
            w.resize(100, 30).unwrap();
        }
        let (h, ev) = parse(std::str::from_utf8(&buf).unwrap()).unwrap();
        assert_eq!(
            h,
            Header {
                width: 80,
                height: 24
            }
        );
        assert!(matches!(&ev[0], CastEvent::Output(_, s) if s == "hi\x1b[0m"));
        assert!(matches!(ev[1], CastEvent::Resize(_, 100, 30)));
    }

    #[test]
    fn rejects_bad_header() {
        assert!(parse("{\"version\":1,\"width\":80,\"height\":24}").is_err());
        assert!(parse("").is_err());
    }
}
