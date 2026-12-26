//! Milestone 6: `trace rollback`.

use std::fs;
use std::path::Path;

mod common;
use common::{committed_project, fill, git, log_file, trace};

/// Write files with content, then log + fill + commit. Returns the id.
fn change(r: &Path, title: &str, files: &[(&str, &str)], extra: &[&str]) -> String {
    for (f, content) in files {
        fs::write(r.join(f), content).unwrap();
    }
    let mut args = vec!["log", title];
    args.extend_from_slice(extra);
    let (code, out, err) = trace(r, &args);
    assert_eq!(code, 0, "{err}");
    let id = out.split_whitespace().nth(1).unwrap().to_string();
    fill(r, &id);
    assert_eq!(trace(r, &["commit"]).0, 0);
    id
}

fn head(r: &Path) -> String {
    git(r, &["rev-parse", "HEAD"])
}

#[test]
fn rollback_reverts_code_and_keeps_records() {
    let p = committed_project(&["echo ok"], "");
    let r = p.path();
    change(r, "base", &[("keep.txt", "v1")], &[]);
    let id = change(r, "risky change", &[("keep.txt", "v2"), ("new.txt", "n")], &["--thread", "log1"]);
    trace(r, &["verify", &id]);

    let (code, out, err) = trace(r, &["rollback", &id, "--yes"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("rollback log1.2: risky change"), "{out}");
    assert!(out.contains("reverts commit ") && out.contains("(2 file(s)): M keep.txt, A new.txt"), "{out}");
    assert!(out.contains("new log log1.3 supersedes log1.2"), "{out}");
    assert!(out.contains("log1.2 is now ROLLED_BACK (superseded by log1.3)"), "{out}");

    // Code is back to v1; records all kept.
    assert_eq!(fs::read_to_string(r.join("keep.txt")).unwrap().trim_end(), "v1");
    assert!(!r.join("new.txt").exists());
    assert!(log_file(r, "log1.2").exists());
    assert!(r.join("trace/evidence/log1.2-1.txt").exists());
    assert_eq!(git(r, &["status", "--porcelain"]), "");

    let rb = fs::read_to_string(log_file(r, "log1.3")).unwrap();
    assert!(rb.contains("title: Rollback log1.2: risky change"), "{rb}");
    assert!(rb.contains("supersedes: [log1.2]") && rb.contains("depends: []"), "{rb}");
    assert!(rb.contains("\n- M keep.txt ") && rb.contains("\n- D new.txt -"), "{rb}");
    let msg = git(r, &["log", "-1", "--format=%B"]);
    assert!(msg.starts_with("log1.3: Rollback log1.2: risky change\n\nThis reverts commit "), "{msg}");

    let (_, hist, _) = trace(r, &["history"]);
    assert!(hist.contains("log1.2    ROLLED_BACK"), "{hist}");
    assert!(hist.contains("log1.3    IMPLEMENTED"), "{hist}");
    assert_eq!(trace(r, &["validate"]).0, 0);
    let (code, out, _) = trace(r, &["audit", "--full"]);
    assert_eq!(code, 0, "{out}");
    assert!(!out.contains("ERROR"), "{out}");
    // The rollback is itself a normal change that can be verified.
    assert_eq!(trace(r, &["verify", "log1.3"]).0, 0);
    assert_eq!(trace(r, &["rollback", &id, "--yes"]).0, 2, "already rolled back");
}

#[test]
fn rollback_requires_approval_and_changes_nothing() {
    let p = committed_project(&[], "");
    let r = p.path();
    let id = change(r, "thing", &[("a.txt", "1")], &[]);
    let before = head(r);
    let (code, out, err) = trace(r, &["rollback", &id]);
    assert_eq!(code, 2);
    assert!(out.contains("rollback log1.1: thing"), "plan is shown: {out}");
    assert!(err.contains("approval required"), "{err}");
    assert_eq!(head(r), before);
    assert!(r.join("a.txt").exists());

    let (code, json, _) = trace(r, &["rollback", &id, "--json"]);
    assert_eq!(code, 2);
    assert!(json.contains("\"approval_required\":true") && json.contains("\"new_log\":\"log1.2\""), "{json}");
}

#[test]
fn rollback_refuses_unsafe_states() {
    let p = committed_project(&[], "");
    let r = p.path();
    assert_eq!(trace(r, &["rollback", "log1.1", "--yes"]).0, 2, "unknown");
    let id = change(r, "thing", &[("a.txt", "1")], &[]);

    fs::write(r.join("a.txt"), "dirty").unwrap();
    let (code, _, err) = trace(r, &["rollback", &id, "--yes"]);
    assert_eq!(code, 2);
    assert!(err.contains("uncommitted changes"), "{err}");
    git(r, &["checkout", "--", "a.txt"]);

    fs::write(r.join("b.txt"), "1").unwrap();
    trace(r, &["log", "open draft"]);
    let (code, _, err) = trace(r, &["rollback", &id, "--yes"]);
    assert_eq!(code, 2);
    assert!(err.contains("draft"), "{err}");
}

#[test]
fn conflicting_rollback_aborts_cleanly() {
    let p = committed_project(&[], "");
    let r = p.path();
    let first = change(r, "create", &[("a.txt", "line1\n")], &[]);
    change(r, "edit same lines", &[("a.txt", "line1 changed\n")], &[]);
    let before = head(r);
    let (code, out, err) = trace(r, &["rollback", &first, "--yes"]);
    assert_eq!(code, 1, "{out}{err}");
    assert!(out.contains("later logs on these files: log2.1 IMPLEMENTED"), "{out}");
    assert!(err.contains("conflicted, aborted; nothing changed"), "{err}");
    assert!(err.contains("roll back the later logs first: log2.1"), "{err}");
    assert_eq!(head(r), before);
    assert_eq!(git(r, &["status", "--porcelain"]), "");
    assert_eq!(fs::read_to_string(r.join("a.txt")).unwrap().replace("\r\n", "\n"), "line1 changed\n");
    assert_eq!(trace(r, &["validate"]).0, 0);
}

#[test]
fn rollback_plan_lists_dependents() {
    let p = committed_project(&[], "");
    let r = p.path();
    let a = change(r, "base", &[("a.txt", "1")], &[]);
    change(r, "builds on base", &[("b.txt", "1")], &["--thread", "log1"]);
    let (_, out, _) = trace(r, &["rollback", &a]);
    assert!(out.contains("depend on it: log1.2 IMPLEMENTED"), "{out}");
}
