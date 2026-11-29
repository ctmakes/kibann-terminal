//! A part's files for the app's `kibann-part:` scheme, with the library
//! put first in its pages and a CSP that lets out only what was allowed.

use std::borrow::Cow;
use std::path::Path;

use super::*;

/// A file of a part, as served to the app: `path` is what follows the
/// base URL (`board/index.html`, `kibann.js`). A page gets
/// [`LIBRARY`] loaded first. `None` when there's no such file (or the path
/// leaves the part's folder).
pub fn serve(path: &str) -> Option<(Cow<'static, [u8]>, &'static str)> {
    let path = path.trim_start_matches('/');
    let path = path.split(['?', '#']).next().unwrap_or("");
    let path = percent_decode(path)?;
    if path == LIBRARY || path == TYPES {
        return served_builtin(&format!("parts/{path}")).map(|b| (b, mime(&path)));
    }
    let (name, rest) = path.split_once('/')?;
    let rest = if rest.is_empty() { "index.html" } else { rest };
    if !valid_name(name)
        || !Path::new(rest)
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
    {
        return None;
    }
    let bytes: Cow<'static, [u8]> = match user_folder(sys::paths::parts_dir(), name, "part.json") {
        Some(dir) => {
            let file = dir.join(rest);
            // A link out of the folder isn't the part's.
            let real = file.canonicalize().ok()?;
            if !real.starts_with(dir.canonicalize().ok()?) || !real.is_file() {
                return None;
            }
            Cow::Owned(std::fs::read(real).ok()?)
        }
        None => served_builtin(&format!("parts/{name}/{rest}"))?,
    };
    let mime = mime(rest);
    if rest == "index.html" {
        return Some((Cow::Owned(with_library(&bytes)), mime));
    }
    Some((bytes, mime))
}

/// `page` with a script tag for [`LIBRARY`] at the start of its head.
pub(super) fn with_library(page: &[u8]) -> Vec<u8> {
    let tag = format!("<script src=\"../{LIBRARY}\"></script>");
    let text = String::from_utf8_lossy(page);
    let low = text.to_ascii_lowercase();
    let at = low
        .find("<head")
        .and_then(|i| low[i..].find('>').map(|j| i + j + 1))
        .or_else(|| {
            low.find("<html")
                .and_then(|i| low[i..].find('>').map(|j| i + j + 1))
        })
        .unwrap_or_else(|| {
            // After a doctype, so the page keeps standards mode.
            if low.trim_start().starts_with("<!doctype") {
                low.find('>').map_or(0, |i| i + 1)
            } else {
                0
            }
        });
    let mut out = String::with_capacity(text.len() + tag.len());
    out.push_str(&text[..at]);
    out.push_str(&tag);
    out.push_str(&text[at..]);
    out.into_bytes()
}

pub(super) fn percent_decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// A file's type by its extension.
pub fn mime(path: &str) -> &'static str {
    let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "wasm" => "application/wasm",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "ogg" => "audio/ogg",
        "txt" | "md" => "text/plain; charset=utf-8",
        "ts" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

/// The Content-Security-Policy for a part's files: its own files, inline
/// script and style, images from data and blob URLs, and connections only
/// to the hosts it was allowed. `origin` is where parts are served from
/// (`kpart://localhost`).
pub fn csp(origin: &str, granted: &Permissions) -> String {
    let connect = if granted.net.is_empty() {
        "'none'".to_owned()
    } else {
        granted
            .net
            .iter()
            .map(|h| format!("https://{h} wss://{h}"))
            .collect::<Vec<_>>()
            .join(" ")
    };
    format!(
        "default-src {origin}; script-src {origin} 'unsafe-inline'; style-src {origin} 'unsafe-inline'; \
         img-src {origin} data: blob:; font-src {origin} data:; media-src {origin} data: blob:; \
         connect-src {connect}; frame-src 'none'; form-action 'none'; base-uri 'none'"
    )
}

/// What a part's permissions are, read from its folder in the request
/// (`board/index.html` → the part `board`), for its CSP.
pub fn granted_for_path(path: &str) -> Permissions {
    let name = path.trim_start_matches('/').split('/').next().unwrap_or("");
    part(name).map(|(m, o)| granted(&o, &m)).unwrap_or_default()
}
