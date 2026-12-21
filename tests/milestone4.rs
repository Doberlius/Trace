//! Milestone 4: `trace audit`, `trace status`, generated MAIN.md block.

use std::fs;
use std::path::Path;
use trace::{events, util};

mod common;
use common::{commit_raw, committed_project, fill, git, log_file, next, sealed_change, trace};

fn audit(r: &Path, args: &[&str]) -> (i32, String) {
    let mut a = vec!["audit"];
    a.extend_from_slice(args);
    let (code, out, err) = trace(r, &a);
    (code, out + &err)
}

#[test]
fn full_lifecycle_audits_clean_and_status_guides() {
    let p = committed_project(&["echo ok"], "");
    let r = p.path();
    assert!(next(r).contains("trace audit --full --record"), "{}", next(r));

    fs::write(r.join("a.txt"), "1").unwrap();
    assert!(next(r).starts_with("describe your changes"));
    trace(r, &["log", "add a"]);
    assert!(next(r).starts_with("fill Why/What/Risk in trace/logs/log1/log1.1.md"));
    fill(r, "log1.1");
    assert_eq!(next(r), "`trace commit`");
    assert_eq!(trace(r, &["commit"]).0, 0);
    assert_eq!(next(r), "`trace verify log1.1`");
    let (code, out) = audit(r, &[]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("WARN  untested"), "{out}");

    trace(r, &["verify"]);
    assert!(next(r).starts_with("independent review of log1.1"));
    trace(r, &["verdict", "log1.1", "PASS", "--note", "ok"]);
    assert!(next(r).contains("trace audit --full --record"));

    let (code, out) = audit(r, &["--record"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("audit: ok") && out.contains("recorded audit PASS"), "{out}");
    assert_eq!(git(r, &["status", "--porcelain"]), "");
    assert!(next(r).starts_with("all clear"));

    let (_, status, _) = trace(r, &["status"]);
    assert!(status.starts_with("v0.1.0 | 1 log(s) | snapshot: none\nopen: none\n"), "{status}");
    assert!(status.contains("last audit: PASS "));
}

#[test]
fn main_block_tracks_state_and_detects_edits() {
    let p = committed_project(&["echo ok"], "");
    let r = p.path();
    let main = r.join("MAIN.md");
    fs::write(&main, fs::read_to_string(&main).unwrap() + "Human note stays.\n").unwrap();
    commit_raw(r, "note");
    sealed_change(r, "a.txt", &[]);
    let text = fs::read_to_string(&main).unwrap();
    assert!(text.contains("open: log1.1 IMPLEMENTED"), "{text}");
    assert!(text.contains("- log1: 1 log(s), latest log1.1 IMPLEMENTED: change"));
    assert!(text.ends_with("Human note stays.\n"));

    fs::write(&main, text.replace("IMPLEMENTED", "VERIFIED")).unwrap();
    let (code, out) = audit(r, &[]);
    assert_eq!(code, 1);
    assert!(out.contains("main-stale"), "{out}");
    let (code, out) = audit(r, &["--fix-main"]);
    assert_eq!(code, 0, "{out}");
    assert!(fs::read_to_string(&main).unwrap().contains("open: log1.1 IMPLEMENTED"));
}

#[test]
fn existing_main_without_markers_gets_block_inserted() {
    let dir = tempfile::tempdir().unwrap();
    let r = dir.path();
    fs::write(r.join("MAIN.md"), "# My Project\nHand-written intro.\n").unwrap();
    assert_eq!(trace(r, &["init"]).0, 0);
    assert_eq!(fs::read_to_string(r.join("MAIN.md")).unwrap(), "# My Project\nHand-written intro.\n");
    let (code, out) = audit(r, &[]);
    assert_eq!(code, 1);
    assert!(out.contains("main-markers"));
    audit(r, &["--fix-main"]);
    let text = fs::read_to_string(r.join("MAIN.md")).unwrap();
    assert!(text.starts_with("# My Project\n\n<!-- trace:begin"), "{text}");
    assert!(text.ends_with("<!-- trace:end -->\nHand-written intro.\n"), "{text}");
}

#[test]
fn unlogged_commit_is_warning_and_strict_fails() {
    let p = committed_project(&[], "");
    let r = p.path();
    fs::write(r.join("sneaky.rs"), "x").unwrap();
    commit_raw(r, "quick fix");
    let (code, out) = audit(r, &[]);
    assert_eq!(code, 0);
    assert!(out.contains("unlogged-commit") && out.contains("quick fix"), "{out}");
    assert_eq!(audit(r, &["--strict"]).0, 1);
    // Ignored paths (lockfiles) never need a log.
    let p2 = committed_project(&[], "");
    fs::write(p2.path().join("Cargo.lock"), "x").unwrap();
    commit_raw(p2.path(), "bump lock");
    assert!(!audit(p2.path(), &[]).1.contains("unlogged-commit"));
}

#[test]
fn log_that_misdescribes_its_commit_is_error() {
    let p = committed_project(&[], "");
    let r = p.path();
    // Hand-made log that claims a file the commit does not contain.
    fs::write(r.join("real.txt"), "x").unwrap();
    let text = "---\nid: log1.1\ntitle: fake\nthread: log1\nversion: 0.1.0\nbase: -\ndepends: []\n\
supersedes: []\nrelated: []\nfiles: [A claimed.txt 0123456789ab]\ntests: []\n---\n## Why\nx\n";
    fs::create_dir_all(r.join("trace/logs/log1")).unwrap();
    fs::write(log_file(r, "log1.1"), text).unwrap();
    let sha = util::sha16(text.as_bytes());
    events::append(&r.join("trace/events.tsv"), "seal", "log1.1", &format!("sha={sha}")).unwrap();
    commit_raw(r, "log1.1: fake\n\nTrace-Log: log1.1");
    let (code, out) = audit(r, &[]);
    assert_eq!(code, 1);
    assert!(out.contains("claims changes not in commit") && out.contains("A claimed.txt"), "{out}");
    assert!(out.contains("has unlisted changes") && out.contains("A real.txt"), "{out}");
}

#[test]
fn rewriting_committed_history_is_error() {
    let p = committed_project(&["echo ok"], "");
    let r = p.path();
    let id = sealed_change(r, "a.txt", &[]);
    trace(r, &["verify"]);
    trace(r, &["verdict", &id, "REJECTED", "--note", "bad"]);

    // Drop the last event (the verdict) and commit: the chain itself still validates,
    // only history shows the removal.
    let ev = r.join("trace/events.tsv");
    let text = fs::read_to_string(&ev).unwrap();
    let kept: Vec<&str> = text.lines().collect();
    fs::write(&ev, kept[..kept.len() - 1].join("\n") + "\n").unwrap();
    let (code, out) = audit(r, &["--fix-main"]);
    assert_eq!(code, 1);
    assert!(out.contains("events-rewritten") && out.contains("working tree"), "{out}");
    commit_raw(r, "cleanup");
    let (code, out) = audit(r, &[]);
    assert_eq!(code, 1);
    assert!(out.contains("events-rewritten") && out.contains("verdict"), "{out}");
    assert_eq!(trace(r, &["validate"]).0, 0, "validate alone cannot see this");

    // Editing a sealed log in a later commit.
    let p2 = committed_project(&[], "");
    let r2 = p2.path();
    sealed_change(r2, "a.txt", &[]);
    let lf = log_file(r2, "log1.1");
    fs::write(&lf, fs::read_to_string(&lf).unwrap() + "extra\n").unwrap();
    commit_raw(r2, "edit log");
    let (_, out) = audit(r2, &[]);
    assert!(out.contains("log-rewritten") && out.contains("seal-mismatch"), "{out}");
}

#[test]
fn tampered_evidence_is_error() {
    let p = committed_project(&["echo ok"], "");
    let r = p.path();
    sealed_change(r, "a.txt", &[]);
    trace(r, &["verify"]);
    fs::write(r.join("trace/evidence/log1.1-1.txt"), "fake\n").unwrap();
    let (code, out) = audit(r, &[]);
    assert_eq!(code, 1);
    assert!(out.contains("evidence-tampered"), "{out}");
}

#[test]
fn pending_changes_without_draft_warn() {
    let p = committed_project(&[], "");
    fs::write(p.path().join("wip.rs"), "x").unwrap();
    let (code, out) = audit(p.path(), &[]);
    assert_eq!(code, 0);
    assert!(out.contains("pending-changes"), "{out}");
}

#[test]
fn incremental_audit_uses_last_pass() {
    let p = committed_project(&[], "");
    let r = p.path();
    fs::write(r.join("old.rs"), "x").unwrap();
    commit_raw(r, "old unlogged");
    let (code, out) = audit(r, &["--record"]);
    assert_eq!(code, 0, "warnings do not fail the audit: {out}");
    let (_, out) = audit(r, &[]);
    assert!(out.contains("scope: since audit at"), "{out}");
    assert!(!out.contains("old unlogged"), "already audited: {out}");
    assert!(audit(r, &["--full"]).1.contains("old unlogged"));

    fs::write(r.join("new.rs"), "x").unwrap();
    commit_raw(r, "new unlogged");
    assert!(audit(r, &[]).1.contains("new unlogged"));
}

#[test]
fn failed_audit_is_recorded_but_not_a_baseline() {
    let p = committed_project(&["echo ok"], "");
    let r = p.path();
    sealed_change(r, "a.txt", &[]);
    trace(r, &["verify"]);
    fs::write(r.join("trace/evidence/log1.1-1.txt"), "fake\n").unwrap();
    commit_raw(r, "tamper");
    let (code, out) = audit(r, &["--record"]);
    assert_eq!(code, 1);
    assert!(out.contains("recorded audit FAIL"), "{out}");
    assert!(audit(r, &[]).1.contains("scope: full history"));
    let (_, status, _) = trace(r, &["status"]);
    assert!(status.contains("last audit: FAIL"), "{status}");
}

#[test]
fn status_hints_for_failures_and_json() {
    let p = committed_project(&["exit 1"], "");
    let r = p.path();
    sealed_change(r, "a.txt", &[]);
    trace(r, &["verify"]);
    assert!(next(r).starts_with("tests failed for log1.1"), "{}", next(r));
    let (code, json, _) = trace(r, &["status", "--json"]);
    assert_eq!(code, 0);
    assert!(json.contains("\"open\":[{\"id\":\"log1.1\",\"status\":\"FAILED\"}]"), "{json}");
    assert!(json.contains("\"next\":\"tests failed for log1.1"));
}
