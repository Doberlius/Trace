//! Heavy concurrent use and manipulation attempts (from stress testing).

use std::fs;
use std::path::Path;
use std::process::Command;

mod common;
use common::{commit_raw, committed_project, git, sealed_change, trace};

fn trace_cmd(r: &Path, args: &[&str]) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_trace"));
    c.args(args)
        .current_dir(r)
        .env("GIT_AUTHOR_NAME", "T")
        .env("GIT_AUTHOR_EMAIL", "t@example.invalid")
        .env("GIT_COMMITTER_NAME", "T")
        .env("GIT_COMMITTER_EMAIL", "t@example.invalid");
    c
}

fn audit_full(r: &Path) -> (i32, String) {
    let (code, out, err) = trace(r, &["audit", "--full"]);
    (code, out + &err)
}

#[test]
fn parallel_writers_in_one_checkout_lose_nothing() {
    let p = committed_project(&["echo ok"], "");
    let r = p.path();
    let ids: Vec<String> = (0..6).map(|i| sealed_change(r, &format!("f{i}.txt"), &[])).collect();
    // All at once: six verifies and an audit that records and commits.
    let mut kids: Vec<_> = ids.iter().map(|id| trace_cmd(r, &["verify", id]).spawn().unwrap()).collect();
    kids.push(trace_cmd(r, &["audit", "--record"]).spawn().unwrap());
    for mut k in kids {
        assert_ne!(k.wait().unwrap().code(), Some(2), "no command may fail on contention");
    }
    let events = fs::read_to_string(r.join("trace/events.tsv")).unwrap();
    assert_eq!(events.matches("\tstatus\t").count(), 6, "{events}");
    assert_eq!(events.matches("\taudit\t").count(), 1, "{events}");
    let evidence = fs::read_dir(r.join("trace/evidence")).unwrap().filter(|e| e.as_ref().unwrap().path().extension().is_some_and(|x| x == "txt")).count();
    assert_eq!(evidence, 6);
    assert_eq!(git(r, &["status", "--porcelain"]), "");
    assert_eq!(trace(r, &["validate"]).0, 0);
    assert!(!r.join("trace/.lock").exists(), "lock released");
}

#[test]
fn concurrent_processes_really_overlap() {
    let p = committed_project(&["echo ok"], "");
    let r = p.path();
    let ids: Vec<String> = (0..6).map(|i| sealed_change(r, &format!("f{i}.txt"), &[])).collect();
    let children: Vec<_> = ids.iter().map(|id| trace_cmd(r, &["verify", id]).spawn().unwrap()).collect();
    for mut c in children {
        assert_eq!(c.wait().unwrap().code(), Some(0));
    }
    let events = fs::read_to_string(r.join("trace/events.tsv")).unwrap();
    assert_eq!(events.matches("\tstatus\t").count(), 6, "{events}");
    assert_eq!(trace(r, &["validate"]).0, 0);
    assert_eq!(git(r, &["status", "--porcelain"]), "");
}

#[test]
fn stale_lock_from_a_crashed_process_is_taken_over() {
    let p = committed_project(&[], "");
    let r = p.path();
    let lock = r.join("trace/.lock");
    fs::write(&lock, "pid 999999\n").unwrap();
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(120);
    fs::OpenOptions::new().write(true).open(&lock).unwrap().set_modified(old).unwrap();
    fs::write(r.join("a.txt"), "x").unwrap();
    let (code, out, err) = trace(r, &["log", "after crash"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(!lock.exists());
}

#[test]
fn lock_file_is_never_committed_in_old_repos() {
    let p = committed_project(&[], "");
    let r = p.path();
    // An old .gitignore without the runtime entries.
    fs::write(r.join(".gitignore"), "").unwrap();
    commit_raw(r, "old gitignore");
    sealed_change(r, "a.txt", &[]);
    let files = git(r, &["ls-files", "trace"]);
    assert!(!files.contains(".lock") && !files.contains(".pending"), "{files}");
}

#[test]
fn unlogged_config_weakening_is_an_error_logged_one_a_warning() {
    let p = committed_project(&["echo ok"], "");
    let r = p.path();
    sealed_change(r, "a.txt", &[]);
    let cfg = r.join("trace/config");
    fs::write(&cfg, fs::read_to_string(&cfg).unwrap().replace("test = echo ok", "test = exit 0")).unwrap();
    commit_raw(r, "tweak");
    let (code, out) = audit_full(r);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("config-changed-unlogged") && out.contains("test: [echo ok] -> [exit 0]"), "{out}");

    let p2 = committed_project(&["echo ok"], "");
    let r2 = p2.path();
    let cfg2 = r2.join("trace/config");
    fs::write(&cfg2, fs::read_to_string(&cfg2).unwrap() + "ignore = docs/\n").unwrap();
    sealed_change(r2, "a.txt", &[]); // same commit as a log: visible, not an error
    let (code, out) = audit_full(r2);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("WARN  config-changed") && out.contains("docs/"), "{out}");
}

#[test]
fn version_only_config_change_is_not_flagged() {
    let p = committed_project(&[], "");
    let r = p.path();
    sealed_change(r, "a.txt", &[]);
    trace(r, &["snapshot", "--version", "2.0.0"]);
    let s = r.join("trace/snapshots/s001.md");
    fs::write(&s, fs::read_to_string(&s).unwrap().replace("TODO:", "Done:")).unwrap();
    assert_eq!(trace(r, &["snapshot", "--commit"]).0, 0);
    let (_, out) = audit_full(r);
    assert!(!out.contains("config-changed"), "{out}");
}

#[test]
fn reset_that_erases_records_is_caught_reword_is_not() {
    let p = committed_project(&["echo ok"], "");
    let r = p.path();
    sealed_change(r, "a.txt", &[]);
    sealed_change(r, "b.txt", &[]);
    git(r, &["commit", "-q", "--amend", "-m", "reworded"]);
    let (_, out) = audit_full(r);
    assert!(!out.contains("history-rewritten"), "reword keeps every record: {out}");

    git(r, &["reset", "-q", "--hard", "HEAD~1"]);
    let (code, out) = audit_full(r);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("history-rewritten") && out.contains("seal log2.1"), "{out}");
}

#[test]
fn trailer_on_someone_elses_code_is_caught() {
    let p = committed_project(&[], "");
    let r = p.path();
    let id = sealed_change(r, "a.txt", &[]);
    fs::write(r.join("b.txt"), "sneaky").unwrap();
    git(r, &["add", "-A"]);
    git(r, &["commit", "-q", "-m", "small fix", "--trailer", &format!("Trace-Log: {id}")]);
    let (code, out) = audit_full(r);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("trailer-mismatch"), "{out}");
}

#[test]
fn flaky_tests_are_reported_as_flaky_not_as_a_lie() {
    let dir = tempfile::tempdir().unwrap();
    let flag = dir.path().join("flip");
    // Windows `del` needs backslashes; sh is fine with either.
    let f = flag.to_string_lossy().to_string();
    // Alternates pass / fail on every run.
    let cmd = if cfg!(windows) {
        format!("if exist \"{f}\" (del \"{f}\" & exit 1) else (type nul > \"{f}\" & exit 0)")
    } else {
        format!("if [ -f '{f}' ]; then rm '{f}'; exit 1; else touch '{f}'; fi")
    };
    let p = committed_project(&[&cmd], "");
    let r = p.path();
    let id = sealed_change(r, "a.txt", &[]);
    assert_eq!(trace(r, &["verify"]).0, 0, "first run passes");
    let (code, out, _) = trace(r, &["audit", "--rerun", &id]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("rerun-flaky"), "{out}");
}
