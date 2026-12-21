//! Regression tests for the trace-auditor findings on log1.1-log1.6.

use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use trace::events;

mod common;
use common::{commit_raw, committed_project, fill, git, next, sealed_change, trace};

#[test]
fn regression_does_not_mark_regression_titles_as_fixes() {
    let p = committed_project(&[], "");
    let r = p.path();
    fs::write(r.join("a.rs"), "1").unwrap();
    trace(r, &["log", "Milestone 5: regression, deps, snapshot"]);
    fill(r, "log1.1");
    trace(r, &["commit"]);
    fs::write(r.join("a.rs"), "2").unwrap();
    trace(r, &["log", "Fix crash in a", "--thread", "log1"]);
    fill(r, "log1.2");
    trace(r, &["commit"]);
    let (_, out, _) = trace(r, &["regression", "a.rs"]);
    assert!(out.contains("log1.2 IMPLEMENTED fix: Fix crash"), "{out}");
    assert!(out.contains("log1.1 IMPLEMENTED: Milestone 5"), "{out}");
}

#[test]
fn snapshot_rejects_invalid_versions_from_config_or_draft() {
    let p = committed_project(&[], "");
    let r = p.path();
    let cfg = r.join("trace/config");
    fs::write(&cfg, fs::read_to_string(&cfg).unwrap().replace("version = 0.1.0\n", "")).unwrap();
    let (code, _, err) = trace(r, &["snapshot"]);
    assert_eq!(code, 2, "config without version");
    assert!(err.contains("pass --version"), "{err}");

    assert_eq!(trace(r, &["snapshot", "--version", "1.0.0"]).0, 0);
    let s1 = r.join("trace/snapshots/s001.md");
    let text = fs::read_to_string(&s1).unwrap().replace("TODO:", "Ok:").replace("version: 1.0.0", "version: banana");
    fs::write(&s1, text).unwrap();
    let (code, _, err) = trace(r, &["snapshot", "--commit"]);
    assert_eq!(code, 2);
    assert!(err.contains("`banana` is not MAJOR.MINOR.PATCH"), "{err}");
    assert!(!fs::read_to_string(&cfg).unwrap().contains("banana"));
}

#[test]
fn snapshot_draft_does_not_hide_unlogged_code() {
    let p = committed_project(&[], "");
    let r = p.path();
    trace(r, &["snapshot"]);
    fs::write(r.join("code.rs"), "x").unwrap();
    assert!(next(r).starts_with("describe your changes"), "{}", next(r));
    fs::remove_file(r.join("code.rs")).unwrap();
    assert!(next(r).starts_with("fill trace/snapshots/s001.md"));
}

#[test]
fn notebook_edits_are_recorded() {
    let p = committed_project(&[], "");
    let r = p.path();
    let nb = r.join("analysis.ipynb");
    let json = format!(
        r#"{{"cwd":"{}","tool_name":"NotebookEdit","tool_input":{{"notebook_path":"{}","new_source":"x"}}}}"#,
        r.to_string_lossy().replace('\\', "\\\\"),
        nb.to_string_lossy().replace('\\', "\\\\")
    );
    let mut child = Command::new(env!("CARGO_BIN_EXE_trace"))
        .args(["hook", "post-tool"])
        .current_dir(r)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(json.as_bytes()).unwrap();
    assert!(child.wait().unwrap().success());
    assert_eq!(fs::read_to_string(r.join("trace/.pending")).unwrap(), "analysis.ipynb\n");
}

/// Edit the last event and recompute its hash: the chain still validates,
/// so only the comparison with git can catch it.
fn rehash_last_event(r: &Path) {
    let path = r.join("trace/events.tsv");
    let text = fs::read_to_string(&path).unwrap();
    let mut lines: Vec<String> = text.lines().map(String::from).collect();
    let f: Vec<String> = lines.last().unwrap().split('\t').map(String::from).collect();
    *lines.last_mut().unwrap() = events::format_line(&f[1], &f[2], &f[3], &f[4], "PASS by=forger note=edited");
    fs::write(&path, lines.join("\n") + "\n").unwrap();
}

#[test]
fn rehashed_last_event_is_caught_uncommitted_and_committed() {
    let p = committed_project(&["echo ok"], "");
    let r = p.path();
    let id = sealed_change(r, "a.txt", &[]);
    trace(r, &["verify"]);
    trace(r, &["verdict", &id, "NEEDS_REVISION", "--note", "weak tests"]);
    rehash_last_event(r);
    assert_eq!(trace(r, &["validate"]).0, 0, "chain alone cannot see it");
    let (code, out, _) = trace(r, &["audit"]);
    assert_eq!(code, 1);
    assert!(out.contains("events-rewritten") && out.contains("working tree"), "{out}");
    commit_raw(r, "tidy");
    let (code, out, _) = trace(r, &["audit"]);
    assert_eq!(code, 1);
    assert!(out.contains("events-rewritten") && out.contains("NEEDS_REVISION"), "{out}");
}

#[test]
fn failed_commit_keeps_exactly_what_the_user_had_staged() {
    let p = committed_project(&[], "");
    let r = p.path();
    fs::write(r.join("staged.txt"), "mine").unwrap();
    git(r, &["add", "staged.txt"]);
    fs::write(r.join("a.txt"), "x").unwrap();
    trace(r, &["log", "blocked"]);
    fill(r, "log1.1");
    fs::write(r.join(".git/hooks/pre-commit"), "#!/bin/sh\nexit 1\n").unwrap();
    assert_eq!(trace(r, &["commit"]).0, 2);
    assert_eq!(git(r, &["diff", "--cached", "--name-only"]), "staged.txt\n");
}

#[test]
fn hanging_test_is_killed_and_recorded_as_failed() {
    // A shell that starts a long-lived child: the whole tree must die, not just the shell.
    let hang = if cfg!(windows) {
        "ping -n 30 127.0.0.1 >NUL"
    } else {
        "sleep 30"
    };
    let p = committed_project(&[hang], "test.timeout = 2\n");
    let r = p.path();
    let id = sealed_change(r, "a.txt", &[]);
    let start = std::time::Instant::now();
    let (code, out, _) = trace(r, &["verify", &id]);
    assert!(
        start.elapsed().as_secs() < 20,
        "verify must not wait for the hung test"
    );
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("FAILED"), "{out}");
    let ev = fs::read_to_string(r.join(format!("trace/evidence/{id}-1.txt"))).unwrap();
    assert!(
        ev.contains("trace: timed out after 2s (test.timeout); process tree killed"),
        "{ev}"
    );
}

#[test]
fn stderr_starts_on_its_own_line() {
    let cmd = if cfg!(windows) {
        "<nul set /p=out& echo err 1>&2"
    } else {
        "printf out; echo err >&2"
    };
    let p = committed_project(&[cmd], "");
    let r = p.path();
    let id = sealed_change(r, "a.txt", &[]);
    trace(r, &["verify", &id]);
    let ev = fs::read_to_string(r.join(format!("trace/evidence/{id}-1.txt"))).unwrap();
    assert!(ev.contains("out\nerr"), "{ev}");
}

#[test]
fn invalid_numeric_settings_are_reported() {
    let p = committed_project(&[], "test.timeout = 0\nevidence.max_lines = lots\n");
    let (code, out, _) = trace(p.path(), &["validate"]);
    assert_eq!(code, 1);
    assert!(
        out.contains("test.timeout must be greater than 0")
            && out.contains("`lots` is not a number"),
        "{out}"
    );
}
