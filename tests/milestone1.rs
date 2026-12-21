//! Milestone 1: `trace init` + `trace validate`, driven through the real binary.

use std::fs;
use std::path::Path;
use std::process::Command;
use tempfile::TempDir;
use trace::{events, util};

fn trace(dir: &Path, args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_trace"))
        .args(args)
        .current_dir(dir)
        .output()
        .expect("run trace");
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn project() -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    let (code, _, err) = trace(dir.path(), &["init"]);
    assert_eq!(code, 0, "init failed: {err}");
    dir
}

const LOG: &str = "---\nid: log1.1\ntitle: First\nthread: log1\nversion: 0.1.0\nbase: abc1234\n\
depends: []\nsupersedes: []\nrelated: []\nfiles: [A src/a.rs a1b2c3d4e5f6]\ntests: [cargo test]\n---\n\
## Why\nBecause.\n## What\n- a\n## Risk\nlow\n";

fn write_log(root: &Path, id: &str, text: &str) {
    let thread = id.split('.').next().unwrap();
    let dir = root.join("trace/logs").join(thread);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join(format!("{id}.md")), text).unwrap();
}

fn seal(root: &Path, id: &str, text: &str) {
    let sha = util::sha16(util::normalize(text).as_bytes());
    events::append(&root.join("trace/events.tsv"), "seal", id, &format!("sha={sha}")).unwrap();
}

fn validate(root: &Path) -> (i32, String) {
    let (code, out, _) = trace(root, &["validate"]);
    (code, out)
}

#[test]
fn init_creates_layout_and_validates_clean() {
    let p = project();
    let r = p.path();
    for f in ["trace/config", "trace/events.tsv", "MAIN.md", ".gitattributes", ".gitignore", ".git"] {
        assert!(r.join(f).exists(), "missing {f}");
    }
    for d in ["logs", "snapshots", "evidence"] {
        assert!(r.join("trace").join(d).is_dir());
    }
    assert_eq!(validate(r), (0, "validate: ok\n".into()));
}

#[test]
fn init_twice_is_usage_error() {
    let p = project();
    let (code, _, err) = trace(p.path(), &["init"]);
    assert_eq!(code, 2);
    assert!(err.contains("already initialized"));
}

#[test]
fn init_preserves_existing_files() {
    let dir = tempfile::tempdir().unwrap();
    let r = dir.path();
    fs::write(r.join("MAIN.md"), "# Mine\n").unwrap();
    fs::write(r.join(".gitignore"), "build/").unwrap();
    fs::write(r.join("Cargo.toml"), "[package]\n").unwrap();
    assert_eq!(trace(r, &["init"]).0, 0);
    assert_eq!(fs::read_to_string(r.join("MAIN.md")).unwrap(), "# Mine\n");
    let gi = fs::read_to_string(r.join(".gitignore")).unwrap();
    assert!(gi.starts_with("build/\n") && gi.contains("trace/.pending"));
    let cfg = fs::read_to_string(r.join("trace/config")).unwrap();
    assert!(cfg.contains("test = cargo test"));
}

#[test]
fn validate_outside_project_is_usage_error() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(trace(dir.path(), &["validate"]).0, 2);
}

#[test]
fn validate_works_from_subdirectory() {
    let p = project();
    let sub = p.path().join("src/deep");
    fs::create_dir_all(&sub).unwrap();
    assert_eq!(validate(&sub).0, 0);
}

#[test]
fn sealed_log_passes_and_crlf_is_tolerated() {
    let p = project();
    let r = p.path();
    write_log(r, "log1.1", &LOG.replace('\n', "\r\n"));
    seal(r, "log1.1", LOG);
    assert_eq!(validate(r), (0, "validate: ok\n".into()));
}

#[test]
fn unsealed_draft_is_warning_only() {
    let p = project();
    write_log(p.path(), "log1.1", LOG);
    let (code, out) = validate(p.path());
    assert_eq!(code, 0);
    assert!(out.contains("WARN  unsealed"), "{out}");
    assert_eq!(trace(p.path(), &["validate", "--strict"]).0, 1);
}

#[test]
fn editing_sealed_log_is_detected() {
    let p = project();
    let r = p.path();
    write_log(r, "log1.1", LOG);
    seal(r, "log1.1", LOG);
    write_log(r, "log1.1", &LOG.replace("Because.", "Changed my mind."));
    let (code, out) = validate(r);
    assert_eq!(code, 1);
    assert!(out.contains("seal-mismatch"), "{out}");
}

#[test]
fn tampered_event_breaks_chain() {
    let p = project();
    let r = p.path();
    write_log(r, "log1.1", LOG);
    seal(r, "log1.1", LOG);
    let ev = r.join("trace/events.tsv");
    let text = fs::read_to_string(&ev).unwrap();
    fs::write(&ev, text.replace("init\t-\tversion=0.1.0", "init\t-\tversion=9.9.9")).unwrap();
    let (code, out) = validate(r);
    assert_eq!(code, 1);
    assert!(out.contains("chain-hash"), "{out}");
}

#[test]
fn rehashed_tamper_breaks_next_prev_link() {
    let p = project();
    let r = p.path();
    write_log(r, "log1.1", LOG);
    seal(r, "log1.1", LOG);
    let ev = r.join("trace/events.tsv");
    let text = fs::read_to_string(&ev).unwrap();
    let mut lines: Vec<String> = text.lines().map(String::from).collect();
    // Rewrite the init event with a consistent new hash; the seal's prev now dangles.
    let f: Vec<&str> = lines[1].split('\t').collect();
    lines[1] = events::format_line(f[1], f[2], f[3], f[4], "version=9.9.9");
    fs::write(&ev, lines.join("\n") + "\n").unwrap();
    let (code, out) = validate(r);
    assert_eq!(code, 1);
    assert!(out.contains("chain-prev"), "{out}");
}

#[test]
fn merged_branch_fork_is_valid() {
    let p = project();
    let r = p.path();
    let ev = r.join("trace/events.tsv");
    let text = fs::read_to_string(&ev).unwrap();
    let init_hash = &text.lines().nth(1).unwrap()[..16];
    // Two events both pointing at init, as after a union merge of two branches.
    let a = events::format_line(init_hash, "2026-01-01T00:00:00Z", "version", "-", "v=a");
    let b = events::format_line(init_hash, "2026-01-01T00:00:01Z", "version", "-", "v=b");
    fs::write(&ev, format!("{text}{a}\n{b}\n")).unwrap();
    assert_eq!(validate(r).0, 0);
}

#[test]
fn structural_errors_are_reported() {
    let p = project();
    let r = p.path();
    let bad = LOG
        .replace("depends: []", "depends: [log9.9]")
        .replace("thread: log1", "thread: log2")
        .replace("tests: [cargo test]\n", "")
        .replace("A src/a.rs a1b2c3d4e5f6", "X src/a.rs");
    write_log(r, "log1.1", &bad);
    seal(r, "log1.1", &bad);
    let big = LOG.replace("id: log1.1", "id: log1.2") + &"x\n".repeat(40);
    write_log(r, "log1.2", &big);
    seal(r, "log1.2", &big);
    seal(r, "log1.3", "ghost");
    fs::write(r.join("trace/logs/notes.txt"), "x").unwrap();
    let (code, out) = validate(r);
    assert_eq!(code, 1);
    for code in [
        "log-ref", "log-thread", "log-field", "log-files", "size-limit", "seal-missing", "log-stray",
    ] {
        assert!(out.contains(code), "expected {code} in:\n{out}");
    }
}

#[test]
fn duplicate_seal_is_error() {
    let p = project();
    let r = p.path();
    write_log(r, "log1.1", LOG);
    seal(r, "log1.1", LOG);
    seal(r, "log1.1", LOG);
    assert!(validate(r).1.contains("seal-dup"));
}

#[test]
fn main_over_limit_is_error() {
    let p = project();
    fs::write(p.path().join("MAIN.md"), "x\n".repeat(61)).unwrap();
    let (code, out) = validate(p.path());
    assert_eq!(code, 1);
    assert!(out.contains("size-limit MAIN.md"), "{out}");
}

#[test]
fn json_output_shape() {
    let p = project();
    write_log(p.path(), "log1.1", LOG);
    let (code, out, _) = trace(p.path(), &["validate", "--json"]);
    assert_eq!(code, 0);
    assert!(out.starts_with("{\"command\":\"validate\",\"ok\":true,\"errors\":0,\"warnings\":1,"), "{out}");
    assert!(out.contains("\"code\":\"unsealed\""));
}

#[test]
fn unimplemented_commands_exit_2() {
    let p = project();
    let (code, _, err) = trace(p.path(), &["status"]);
    assert_eq!(code, 2);
    assert!(err.contains("milestone 4"));
}
