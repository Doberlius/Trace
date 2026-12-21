//! Milestone 3: `trace verify` evidence (no review gate), plus commit trailers.

use std::fs;
use std::path::Path;

mod common;
use common::{git, trace};

/// Initialized project with the given test commands and extra config lines, committed.
fn project(tests: &[&str], extra_config: &str) -> tempfile::TempDir {
    let p = common::project();
    let r = p.path();
    let cfg_path = r.join("trace/config");
    let tests: String = tests.iter().map(|t| format!("test = {t}\n")).collect();
    let cfg = fs::read_to_string(&cfg_path).unwrap().replace("# test = <your test command>\n", &tests);
    fs::write(cfg_path, cfg + extra_config).unwrap();
    git(r, &["add", "-A"]);
    git(r, &["-c", "user.name=T", "-c", "user.email=t@example.invalid", "commit", "-qm", "init"]);
    p
}

/// Make a change and seal it as a log; returns the id.
fn sealed_change(r: &Path, file: &str) -> String {
    fs::write(r.join(file), "x").unwrap();
    let (_, out, _) = trace(r, &["log", &format!("change {file}")]);
    let id = out.split_whitespace().nth(1).unwrap().to_string();
    let path = r.join("trace/logs").join(id.split('.').next().unwrap()).join(format!("{id}.md"));
    let text = fs::read_to_string(&path).unwrap().replace("TODO:", "Done:");
    fs::write(&path, text).unwrap();
    assert_eq!(trace(r, &["commit"]).0, 0);
    id
}

fn status_of(r: &Path, id: &str) -> String {
    let (_, out, _) = trace(r, &["history", "--json"]);
    let at = out.find(&format!("\"id\":\"{id}\"")).unwrap();
    let rest = &out[at..];
    let s = rest.find("\"status\":\"").unwrap() + 10;
    rest[s..s + rest[s..].find('"').unwrap()].to_string()
}

fn many_lines_cmd() -> &'static str {
    if cfg!(windows) {
        "for /L %i in (1,1,50) do @echo line%i"
    } else {
        "for i in $(seq 1 50); do echo line$i; done"
    }
}

#[test]
fn verify_pass_records_and_commits_evidence() {
    let p = project(&["echo hello-evidence"], "");
    let r = p.path();
    let id = sealed_change(r, "a.txt");
    let (code, out, err) = trace(r, &["verify"]);
    assert_eq!(code, 0, "{err}");
    assert!(out.starts_with("log1.1 TESTED: 1 command(s), 0 failed"), "{out}");
    let ev = fs::read_to_string(r.join("trace/evidence/log1.1-1.txt")).unwrap();
    assert!(ev.contains("$ echo hello-evidence") && ev.contains("exit: 0") && ev.contains("dirty: no"), "{ev}");
    assert_eq!(git(r, &["status", "--porcelain"]), "", "evidence must be committed");
    assert!(git(r, &["log", "-1", "--format=%s"]).starts_with("log1.1: verify TESTED"));
    assert_eq!(status_of(r, &id), "TESTED");
    assert_eq!(trace(r, &["validate"]).0, 0);
}

#[test]
fn verify_failure_is_exit_1_and_failed_status() {
    let p = project(&["echo ok", "exit 3"], "");
    let r = p.path();
    let id = sealed_change(r, "a.txt");
    let (code, out, _) = trace(r, &["verify", &id]);
    assert_eq!(code, 1);
    assert!(out.contains("FAILED: 2 command(s), 1 failed"), "{out}");
    assert!(fs::read_to_string(r.join("trace/evidence/log1.1-1.txt")).unwrap().contains("exit: 3"));
    assert_eq!(status_of(r, &id), "FAILED");
    // A second run gets a new evidence file; history is never overwritten.
    trace(r, &["verify", &id]);
    assert!(r.join("trace/evidence/log1.1-2.txt").exists());
}

#[test]
fn verify_caps_evidence_and_flags_dirty_tree() {
    let p = project(&[many_lines_cmd()], "evidence.max_lines = 10\n");
    let r = p.path();
    sealed_change(r, "a.txt");
    fs::write(r.join("uncommitted.txt"), "x").unwrap();
    let (code, out, _) = trace(r, &["verify"]);
    assert_eq!(code, 0);
    assert!(out.contains("warn: uncommitted changes"), "{out}");
    let ev = fs::read_to_string(r.join("trace/evidence/log1.1-1.txt")).unwrap();
    assert!(ev.contains("truncated") && ev.lines().count() <= 11, "{ev}");
    assert!(ev.contains("dirty: yes"));
    let events = fs::read_to_string(r.join("trace/events.tsv")).unwrap();
    assert!(events.contains("dirty=yes") && events.contains(" full="));
}

#[test]
fn verify_usage_errors() {
    let p = project(&["echo ok"], "");
    let r = p.path();
    assert_eq!(trace(r, &["verify"]).0, 2, "nothing sealed yet");
    assert_eq!(trace(r, &["verify", "log7.1"]).0, 2, "unknown log");
    fs::write(r.join("a.txt"), "x").unwrap();
    trace(r, &["log", "draft only"]);
    let (code, _, err) = trace(r, &["verify", "log1.1"]);
    assert_eq!(code, 2);
    assert!(err.contains("draft"));
}

#[test]
fn verify_without_tests_is_usage_error() {
    let p = project(&[], "");
    let r = p.path();
    sealed_change(r, "a.txt");
    let (code, _, err) = trace(r, &["verify"]);
    assert_eq!(code, 2);
    assert!(err.contains("records no tests"));
}

#[test]
fn no_review_gate_old_verdicts_are_history_only() {
    let p = project(&["echo ok"], "");
    let r = p.path();
    let id = sealed_change(r, "a.txt");
    trace(r, &["verify"]);
    assert_eq!(trace(r, &["verdict", &id, "PASS", "--note", "x"]).0, 2, "no verdict command");
    // A verdict event written by an older Trace stays valid history but changes nothing.
    let ev = r.join("trace/events.tsv");
    let text = fs::read_to_string(&ev).unwrap();
    let last = text.lines().last().unwrap().split('\t').next().unwrap().to_string();
    let line = trace::events::format_line(&last, "2026-01-01T00:00:00Z", "verdict", &id, "REJECTED by=old note=x");
    fs::write(&ev, text + &line + "\n").unwrap();
    assert_eq!(trace(r, &["validate"]).0, 0);
    assert_eq!(status_of(r, &id), "TESTED");
}

#[test]
fn trailers_from_config_and_flags() {
    let p = project(&["echo ok"], "commit.trailer = Reviewed-By: Config Person\n");
    let r = p.path();
    fs::write(r.join("a.txt"), "x").unwrap();
    trace(r, &["log", "with trailers"]);
    let path = r.join("trace/logs/log1/log1.1.md");
    fs::write(&path, fs::read_to_string(&path).unwrap().replace("TODO:", "Done:")).unwrap();
    let (code, _, err) = trace(r, &["commit", "--trailer", "Co-Authored-By: Agent <a@example.invalid>"]);
    assert_eq!(code, 0, "{err}");
    let msg = git(r, &["log", "-1", "--format=%B"]);
    assert!(msg.contains("Trace-Log: log1.1\nReviewed-By: Config Person\nCo-Authored-By: Agent <a@example.invalid>"), "{msg}");
    trace(r, &["verify", "--trailer", "Co-Authored-By: Agent <a@example.invalid>"]);
    assert!(git(r, &["log", "-1", "--format=%B"]).contains("Co-Authored-By: Agent"));
}
