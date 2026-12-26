//! Puts the source commit in `trace --version`, so two builds can be told apart:
//! `trace 0.4.0 (55f5a2d1c0de)`, with `+modified` when the sources had uncommitted edits.

use std::path::Path;
use std::process::Command;

const SOURCES: [&str; 4] = ["src", "build.rs", "Cargo.toml", "Cargo.lock"];

fn git(args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).output().ok().filter(|o| o.status.success())?;
    Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn main() {
    let version = env!("CARGO_PKG_VERSION");
    // Only this crate's own repository counts, not one it was unpacked into.
    let own = git(&["rev-parse", "--show-prefix"]).is_some_and(|p| p.is_empty())
        && git(&["ls-files", "--", "Cargo.toml"]).is_some_and(|f| !f.is_empty());
    let build = git(&["rev-parse", "--short=12", "HEAD"]).filter(|_| own).map(|head| {
        let mut status = vec!["status", "--porcelain", "--"];
        status.extend(SOURCES);
        let modified = git(&status).is_none_or(|s| !s.is_empty());
        format!(" ({head}{})", if modified { "+modified" } else { "" })
    });
    println!("cargo:rustc-env=TRACE_VERSION={version}{}", build.unwrap_or_default());
    for path in SOURCES {
        println!("cargo:rerun-if-changed={path}");
    }
    // A commit changes the answer without touching any source file.
    if let Some(log) = git(&["rev-parse", "--git-path", "logs/HEAD"]).filter(|p| own && Path::new(p).exists()) {
        println!("cargo:rerun-if-changed={log}");
    }
}
