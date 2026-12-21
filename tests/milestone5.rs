//! Milestone 5: `trace deps`, `trace regression`, `trace snapshot`.

use std::fs;
use std::path::Path;

mod common;
use common::{commit_raw, committed_project, fill, git, log_file, next, sealed_change, trace};

/// Change `files` (creating dirs) and seal a log with this title.
fn change(r: &Path, title: &str, files: &[&str], extra: &[&str]) -> String {
    for f in files {
        let p = r.join(f);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        let old = fs::read_to_string(&p).unwrap_or_default();
        fs::write(&p, old + "x").unwrap();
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

fn set_refs(r: &Path, field: &str, value: &str) -> String {
    // Draft a log, then point one of its link fields at earlier logs before sealing.
    fs::write(r.join("linked.txt"), "x").unwrap();
    let (_, out, _) = trace(r, &["log", "linked"]);
    let id = out.split_whitespace().nth(1).unwrap().to_string();
    fill(r, &id);
    let lf = log_file(r, &id);
    let text = fs::read_to_string(&lf).unwrap().replace(&format!("{field}: []"), &format!("{field}: {value}"));
    fs::write(&lf, text).unwrap();
    assert_eq!(trace(r, &["commit"]).0, 0);
    id
}

#[test]
fn deps_shows_both_directions() {
    let p = committed_project(&[], "");
    let r = p.path();
    let a = change(r, "base feature", &["a.rs"], &[]);
    let b = change(r, "extend feature", &["a.rs"], &["--thread", "log1"]);
    let c = set_refs(r, "supersedes", &format!("[{a}]"));

    let (code, out, _) = trace(r, &["deps", &a]);
    assert_eq!(code, 0);
    assert!(out.contains(&format!("dependents: {b} IMPLEMENTED")), "{out}");
    assert!(out.contains(&format!("superseded-by: {c} IMPLEMENTED")), "{out}");
    assert!(out.contains(&format!("same-thread: {b}")));

    let (_, out, _) = trace(r, &["deps", &b]);
    assert!(out.contains(&format!("depends: {a} IMPLEMENTED")), "{out}");
    let (_, json, _) = trace(r, &["deps", &c, "--json"]);
    assert!(json.contains(&format!("\"supersedes\":[\"{a}\"]")), "{json}");
    assert_eq!(trace(r, &["deps", "log99.1"]).0, 2);
}

#[test]
fn regression_lists_history_risks_and_tests() {
    let p = committed_project(&["echo unit"], "");
    let r = p.path();
    change(r, "Add parser", &["src/parse.rs", "tests/parse_test.rs"], &[]);
    change(r, "Fix parser crash", &["src/parse.rs", "tests/parse_test.rs"], &["--thread", "log1"]);
    change(r, "Docs", &["README.txt"], &[]);
    trace(r, &["verify", "log1.2"]); // echo unit passes
    let cfg = r.join("trace/config");
    fs::write(&cfg, fs::read_to_string(&cfg).unwrap().replace("test = echo unit", "test = exit 1")).unwrap();
    commit_raw(r, "make tests fail");
    let failing = change(r, "Tweak parser", &["src/parse.rs"], &["--thread", "log1"]);
    trace(r, &["verify", &failing]);

    let (code, out, _) = trace(r, &["regression", "src/parse.rs", "src/new.rs"]);
    assert_eq!(code, 0);
    assert!(out.contains("src/parse.rs\n  logs: log1.3 FAILED: Tweak parser; log1.2 TESTED fix: Fix parser crash; log1.1 IMPLEMENTED: Add parser"), "{out}");
    assert!(out.contains("  open issues: log1.3 FAILED"), "{out}");
    assert!(out.contains("  changes with: tests/parse_test.rs (2)"), "{out}");
    assert!(out.contains("  tests: echo unit, exit 1\n  test files: tests/parse_test.rs"), "{out}");
    assert!(out.contains("next: read the listed logs (`trace show <id>`), edit, then run: echo unit, exit 1"), "{out}");
    assert!(out.contains("src/new.rs\n  no history"), "{out}");

    // Folder query, and default = uncommitted changes.
    assert!(trace(r, &["regression", "src"]).1.contains("log1.1"));
    fs::write(r.join("README.txt"), "changed").unwrap();
    let (_, out, _) = trace(r, &["regression"]);
    assert!(out.starts_with("README.txt\n  logs: log2.1 IMPLEMENTED: Docs"), "{out}");
}

#[test]
fn regression_needs_files_or_changes() {
    let p = committed_project(&[], "");
    assert_eq!(trace(p.path(), &["regression"]).0, 2);
}

#[test]
fn snapshot_draft_fill_seal_and_carry_forward() {
    let p = committed_project(&["echo ok"], "");
    let r = p.path();
    sealed_change(r, "a.txt", &[]);

    let (code, out, _) = trace(r, &["snapshot", "--version", "1.2.0"]);
    assert_eq!(code, 0);
    assert!(out.starts_with("drafted snapshot s001 (v1.2.0)"), "{out}");
    let s1 = r.join("trace/snapshots/s001.md");
    let text = fs::read_to_string(&s1).unwrap();
    assert!(text.contains("## State (generated)\nthreads (latest first):\n- log1: 1 log(s), latest log1.1 IMPLEMENTED"), "{text}");
    assert!(next(r).starts_with("fill trace/snapshots/s001.md"));
    assert_eq!(trace(r, &["snapshot"]).0, 2, "one draft at a time");

    let (code, _, err) = trace(r, &["snapshot", "--commit"]);
    assert_eq!(code, 2);
    assert!(err.contains("TODO"));
    fs::write(&s1, text.replace("TODO:", "Written:")).unwrap();
    let (code, out, err) = trace(r, &["snapshot", "--commit"]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("sealed snapshot s001 (v1.2.0)"));
    assert_eq!(git(r, &["status", "--porcelain"]), "");
    assert!(fs::read_to_string(r.join("trace/config")).unwrap().contains("version = 1.2.0\n"));
    let main = fs::read_to_string(r.join("MAIN.md")).unwrap();
    assert!(main.contains("version: 1.2.0 | logs: 1 | snapshot: s001"), "{main}");
    assert_eq!(trace(r, &["validate"]).0, 0);

    // Next snapshot carries the prose forward and keeps the version.
    sealed_change(r, "b.txt", &[]);
    let (_, out, _) = trace(r, &["snapshot"]);
    assert!(out.contains("s002 (v1.2.0)") && out.contains("carried over"), "{out}");
    let s2 = fs::read_to_string(r.join("trace/snapshots/s002.md")).unwrap();
    assert!(s2.contains("Written: main modules") && s2.contains("- log2: 1 log(s), latest log2.1") && s2.contains("- log1: 1 log(s), latest log1.1"), "{s2}");
    assert_eq!(trace(r, &["snapshot", "--commit"]).0, 0);
}

#[test]
fn snapshot_rules() {
    let p = committed_project(&[], "");
    let r = p.path();
    assert_eq!(trace(r, &["snapshot", "--version", "1.2"]).0, 2);
    assert_eq!(trace(r, &["snapshot", "--commit"]).0, 2, "no draft");

    trace(r, &["snapshot"]);
    let s1 = r.join("trace/snapshots/s001.md");
    fs::write(&s1, fs::read_to_string(&s1).unwrap().replace("TODO:", "Ok:")).unwrap();
    trace(r, &["snapshot", "--commit"]);
    // Sealed snapshots are immutable: validate and audit both notice an edit.
    fs::write(&s1, fs::read_to_string(&s1).unwrap() + "sneaky\n").unwrap();
    assert!(trace(r, &["validate"]).1.contains("seal-mismatch"));
    commit_raw(r, "edit snapshot");
    assert!(trace(r, &["audit"]).1.contains("snapshot-rewritten"));
}

#[test]
fn status_counts_only_code_commits_since_audit() {
    let p = committed_project(&["echo ok"], "");
    let r = p.path();
    trace(r, &["audit", "--full", "--record"]);
    let (_, out, _) = trace(r, &["status"]);
    assert!(out.contains("(0 code commit(s) since)"), "{out}");
    sealed_change(r, "a.txt", &[]);
    trace(r, &["verify"]);
    let (_, out, _) = trace(r, &["status"]);
    assert!(out.contains("(1 code commit(s) since)"), "{out}");
}
