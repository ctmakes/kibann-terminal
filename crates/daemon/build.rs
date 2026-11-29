//! `KIBANN_DAEMON_BUILD`: a fingerprint of what the daemon is built from.
//! The app restarts a running daemon only when its fingerprint differs, so
//! an update that leaves the terminal code alone keeps the shells (see
//! `daemon::BUILD`).
//!
//! What counts is found from `Cargo.lock`: this crate and every package it
//! depends on. For a package from a registry or git, its version and
//! checksum; for one of ours (a crate under `crates/`), its source. Our
//! crates' dev-dependencies (test helpers like `client`) don't count: their
//! own `Cargo.toml` says which dependencies are only for tests. The app,
//! the CLI and the user's files (workspaces, screens, parts, skills) aren't
//! among them, so changing those keeps the daemon.
//!
//! The fingerprint is compared for equality only, so FNV-1a does.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

/// FNV-1a, 64 bits: stable across builds and Rust releases, unlike std's
/// hasher.
struct Fnv(u64);

impl Fnv {
    fn update(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0 ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
        }
    }
}

fn files(path: &Path, out: &mut Vec<PathBuf>) {
    if path.is_dir() {
        let Ok(entries) = fs::read_dir(path) else {
            return;
        };
        for e in entries.flatten() {
            files(&e.path(), out);
        }
    } else if path.is_file() {
        out.push(path.to_owned());
    }
}

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let lock = root.join("Cargo.lock");
    println!("cargo:rerun-if-changed={}", lock.display());
    let packages = parse_lock(&fs::read_to_string(&lock).expect("Cargo.lock"));
    let (locked, ours) = closure(&packages, "daemon", |name| {
        let manifest = root.join("crates").join(name).join("Cargo.toml");
        println!("cargo:rerun-if-changed={}", manifest.display());
        let text = fs::read_to_string(&manifest).unwrap_or_else(|_| {
            panic!("{name} is ours (no source in Cargo.lock) but isn't in crates/")
        });
        not_for_tests(&text)
    });
    let mut hash = Fnv(0xcbf2_9ce4_8422_2325);
    for line in &locked {
        hash.update(line.as_bytes());
        hash.update(b"\n");
    }
    let mut all = Vec::new();
    for name in &ours {
        let dir = root.join("crates").join(name);
        for input in ["src", "Cargo.toml", "build.rs"] {
            let path = dir.join(input);
            println!("cargo:rerun-if-changed={}", path.display());
            files(&path, &mut all);
        }
    }
    all.sort();
    for f in &all {
        let rel = f.strip_prefix(&root).unwrap_or(f);
        hash.update(rel.to_string_lossy().replace('\\', "/").as_bytes());
        hash.update(&[0]);
        // Line endings depend on the checkout (Git on Windows), not the code.
        let bytes = fs::read(f).unwrap_or_default();
        let bytes: Vec<u8> = bytes.into_iter().filter(|&b| b != b'\r').collect();
        hash.update(&(bytes.len() as u64).to_le_bytes());
        hash.update(&bytes);
    }
    println!("cargo:rustc-env=KIBANN_DAEMON_BUILD={:016x}", hash.0);
}

/// One `[[package]]` of `Cargo.lock`.
#[derive(Default)]
struct Package {
    fields: BTreeMap<String, String>,
    /// `name`, or `name version` when the lock has several versions of it
    /// (possibly followed by a source in parentheses).
    dependencies: Vec<String>,
}

impl Package {
    fn get(&self, k: &str) -> &str {
        self.fields.get(k).map_or("", String::as_str)
    }
}

/// The packages of a version 4 `Cargo.lock`. Each is `key = "value"` lines
/// and a `dependencies = [ "...", ]` list, one item a line.
fn parse_lock(text: &str) -> Vec<Package> {
    assert!(
        text.lines().any(|l| l.trim() == "version = 4"),
        "Cargo.lock isn't version 4: build.rs reads its lines"
    );
    let mut packages = Vec::new();
    let mut in_deps = false;
    for line in text.lines() {
        let line = line.trim();
        if line == "[[package]]" {
            packages.push(Package::default());
            in_deps = false;
            continue;
        }
        let Some(p) = packages.last_mut() else {
            continue;
        };
        if in_deps {
            if line == "]" {
                in_deps = false;
            } else {
                p.dependencies
                    .push(unquote(line.trim_end_matches(',')).to_owned());
            }
        } else if line == "dependencies = [" {
            in_deps = true;
        } else if let Some((k, v)) = line.split_once(" = ") {
            p.fields.insert(k.to_owned(), unquote(v).to_owned());
        }
    }
    packages
}

fn unquote(s: &str) -> &str {
    s.trim().trim_matches('"')
}

/// The names in a `Cargo.toml`'s `[dependencies]` and `[build-dependencies]`
/// tables, target-specific ones included, but not `[dev-dependencies]`.
fn not_for_tests(manifest: &str) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    let mut counts = false;
    for line in manifest.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            counts = (line.ends_with("dependencies]") && !line.ends_with("dev-dependencies]"))
                || line.starts_with("[dependencies.")
                || line.starts_with("[build-dependencies.");
            if let Some(name) = line
                .strip_prefix("[dependencies.")
                .or_else(|| line.strip_prefix("[build-dependencies."))
            {
                names.insert(name.trim_end_matches(']').to_owned());
                counts = false;
            }
        } else if counts && let Some((key, _)) = line.split_once('=') {
            let key = key.trim();
            if !key.is_empty() && !key.starts_with('#') {
                names.insert(key.split('.').next().unwrap_or(key).to_owned());
            }
        }
    }
    names
}

/// `root` and everything it depends on: one line for each package from
/// elsewhere (`name version source checksum`), and the names of ours (no
/// source). `deps_of_ours` names the dependencies of one of ours that count.
fn closure(
    packages: &[Package],
    root: &str,
    mut deps_of_ours: impl FnMut(&str) -> BTreeSet<String>,
) -> (BTreeSet<String>, BTreeSet<String>) {
    let find = |dep: &str| {
        let mut words = dep.split(' ');
        let name = words.next().unwrap_or("");
        let version = words.next();
        packages
            .iter()
            .find(|p| p.get("name") == name && version.is_none_or(|v| p.get("version") == v))
    };
    let (mut locked, mut ours) = (BTreeSet::new(), BTreeSet::new());
    let mut todo = vec![root.to_owned()];
    while let Some(dep) = todo.pop() {
        let Some(p) = find(&dep) else { continue };
        let name = p.get("name");
        if p.get("source").is_empty() {
            if !ours.insert(name.to_owned()) {
                continue;
            }
            let counted = deps_of_ours(name);
            todo.extend(
                p.dependencies
                    .iter()
                    .filter(|d| counted.contains(d.split(' ').next().unwrap_or("")))
                    .cloned(),
            );
        } else {
            let line = ["name", "version", "source", "checksum"]
                .map(|k| p.get(k))
                .join(" ");
            if locked.insert(line) {
                todo.extend(p.dependencies.iter().cloned());
            }
        }
    }
    assert!(ours.contains(root), "{root} isn't in Cargo.lock");
    (locked, ours)
}
