//! Several agents in one checkout (feedback of 2026-12-26, parallel-agent test).

use std::fs;
use std::path::Path;

mod common;
use common::{commit_raw, committed_project, fill, git, log_file, trace};

fn log_text(r: &Path, id: &str) -> String {
    fs::read_to_string(log_file(r, id)).unwrap()
}

/// `trace` that must succeed; returns stdout.
fn ok(r: &Path, args: &[&str]) -> String {
    let (code, out, err) = trace(r, args);
    assert_eq!(code, 0, "{args:?}: {out}{err}");
    out
}

fn refused(r: &Path, args: &[&str]) -> String {
    let head = git(r, &["rev-parse", "HEAD"]);
    let (code, out, err) = trace(r, args);
    assert_eq!(code, 2, "{args:?}: {out}{err}");
    assert_eq!(git(r, &["rev-parse", "HEAD"]), head);
    err
}

fn audit_ok(r: &Path) {
    let (code, out, _) = trace(r, &["audit", "--full"]);
    assert_eq!(code, 0, "{out}");
}

#[test]
fn files_cannot_land_in_someone_elses_log() {
    let p = committed_project(&[], "");
    let r = p.path();
    fs::write(r.join("a.py"), "a\n").unwrap();
    ok(r, &["log", "A adds a"]);
    fill(r, "log1.1");
    fs::write(r.join("b.py"), "b\n").unwrap();

    let err = refused(r, &["log", "B adds b"]);
    assert!(err.contains("draft log1.1 \"A adds a\" (") && err.contains("Not yours? Leave it") && !err.contains("delete"), "{err}");
    let err = refused(r, &["commit", "--only", "b.py"]);
    assert!(err.contains("name the log") && err.contains("A adds a"), "{err}");
    let err = refused(r, &["commit", "log1.1", "--only", "b.py"]);
    assert!(err.contains("not in draft log1.1") && err.contains("trace log --refresh log1.1 --only b.py"), "{err}");

    // B drafts next to A; each commit holds only its own file.
    let out = ok(r, &["log", "B adds b", "--owner", "B", "--only", "b.py"]);
    assert!(out.contains("drafted log2.1 (1 file(s))") && out.contains("  b.py new\n"), "{out}");
    fill(r, "log2.1");
    let err = refused(r, &["commit"]);
    assert!(err.contains("several drafts") && err.contains("log2.1 \"B adds b\" (owner B, "), "{err}");
    let (_, out, _) = trace(r, &["status"]);
    assert!(out.contains("draft: log1.1 \"A adds a\" (") && out.contains("; log2.1 \"B adds b\" (owner B, "), "{out}");
    assert!(out.contains("next: if a draft is yours"), "{out}");
    let out = ok(r, &["commit", "log1.1"]);
    assert!(out.contains("sealed log1.1 (1 file(s))") && out.contains("  a.py +1 -0\n") && out.contains("left uncommitted: 1 other"), "{out}");
    let err = refused(r, &["commit"]);
    assert!(err.contains("has an owner"), "{err}");
    ok(r, &["commit", "log2.1"]);
    let text = log_text(r, "log2.1");
    assert!(text.contains("\nowner: B\n") && !text.contains("scope:") && !text.contains("a.py"), "{text}");
    assert!(refused(r, &["commit", "log2.1"]).contains("already sealed"));
    assert_eq!(git(r, &["status", "--porcelain"]), "");
    audit_ok(r);
}

#[test]
fn refresh_adds_files_and_a_failed_commit_keeps_the_choice() {
    let p = committed_project(&[], "");
    let r = p.path();
    fs::write(r.join("a.py"), "1").unwrap();
    fs::write(r.join("theirs.py"), "1").unwrap();
    ok(r, &["log", "a", "--only", "a.py"]);
    fs::write(r.join("a.py"), "22").unwrap();
    fs::write(r.join("late.py"), "1").unwrap();
    let out = ok(r, &["log", "--refresh", "log1.1", "--only", "late.py"]);
    assert!(out.contains("refreshed log1.1 (2 file(s))"), "{out}");
    fs::write(r.join("a.py"), "333").unwrap();
    fill(r, "log1.1");
    let before = log_text(r, "log1.1");
    let hook = r.join(".git/hooks/pre-commit");
    common::failing_hook(r, "pre-commit");
    refused(r, &["commit", "log1.1"]);
    assert_eq!(log_text(r, "log1.1"), before);
    fs::remove_file(hook).unwrap();
    let out = ok(r, &["commit", "log1.1"]);
    assert!(out.contains("changed after the draft was made, maybe by someone else: a.py\n"), "{out}");
    assert_eq!(git(r, &["status", "--porcelain"]), "?? theirs.py\n");
    audit_ok(r);
    assert_eq!(trace(r, &["log"]).0, 2, "a title is still needed");
}

#[test]
fn two_agents_commit_their_own_lines_of_one_file() {
    let top = tempfile::tempdir().unwrap();
    git(top.path(), &["init", "-q"]);
    let r = &top.path().join("app");
    fs::create_dir(r).unwrap();
    ok(r, &["init"]);
    let base: String = (1..=9).map(|i| format!("line {i}\n")).collect();
    fs::write(r.join("shared.py"), &base).unwrap();
    commit_raw(top.path(), "init");

    let a_only = base.replace("line 2\n", "line 2\nA's line\n");
    let both = a_only.replace("line 3\n", "line 3\nB's line\n");
    fs::write(r.join("shared.py"), &both).unwrap();
    fs::write(r.join("a_new.py"), "a\n").unwrap();
    ok(r, &["log", "A's part", "--owner", "A", "--only", "shared.py", "a_new.py"]);
    let out = ok(r, &["log", "B's part", "--owner", "B", "--only", "shared.py"]);
    assert!(out.contains("  shared.py +2 -0\n") && out.contains("note: shared.py also in draft log1.1 \"A's part\" (owner A, "), "{out}");
    assert!(out.contains("trace commit log2.1 --patch my.patch"), "{out}");
    fill(r, "log1.1");
    fill(r, "log2.1");

    // A keeps only its own hunk.
    let patch = top.path().join("a.patch");
    let name = patch.to_string_lossy().into_owned();
    git(r, &["diff", "-U0", &format!("--output={name}"), "--", "shared.py"]);
    let text = fs::read_to_string(&patch).unwrap();
    let hunks: Vec<&str> = text.split("\n@@").collect();
    assert_eq!(hunks.len(), 3, "{text}");
    fs::write(&patch, format!("{}\n@@{}\n", hunks[0], hunks[1])).unwrap();
    assert!(refused(r, &["commit", "--patch", &name]).contains("several drafts"));
    assert!(refused(r, &["commit", "log1.1", "--only", "shared.py", "--patch", &name]).contains("both --only and --patch"));
    let out = ok(r, &["commit", "log1.1", "--patch", &name]);
    assert!(out.contains("sealed log1.1 (2 file(s))") && out.contains("  shared.py +1 -0\n") && out.contains("left uncommitted: 1 other"), "{out}");
    assert!(!out.contains("note:"), "{out}");
    assert_eq!(git(r, &["show", "HEAD:./shared.py"]), a_only);
    assert_eq!(fs::read_to_string(r.join("shared.py")).unwrap(), both, "the checkout is untouched");
    fs::remove_file(&patch).unwrap();
    assert_eq!(git(r, &["status", "--porcelain"]), " M app/shared.py\n?? app/trace/logs/log2/\n");
    assert!(!fs::read_dir(top.path().join(".git")).unwrap().any(|f| f.unwrap().file_name().to_string_lossy().starts_with("trace-index")));

    let out = ok(r, &["commit", "log2.1"]);
    assert!(out.contains("  shared.py +1 -0\n"), "{out}");
    assert_eq!(git(r, &["show", "HEAD:./shared.py"]), both);
    assert_eq!(git(r, &["status", "--porcelain"]), "");
    audit_ok(r);
}

#[test]
fn a_whole_shared_file_is_committed_with_a_note() {
    let p = committed_project(&[], "");
    let r = p.path();
    fs::write(r.join("shared.py"), "a\nb\n").unwrap();
    for owner in ["A", "B"] {
        ok(r, &["log", owner, "--owner", owner, "--only", "shared.py"]);
    }
    fill(r, "log1.1");
    fill(r, "log2.1");
    let out = ok(r, &["commit", "log1.1"]);
    assert!(out.contains("note: committed whole, but shared.py also in draft log2.1 \"B\" (owner B, "), "{out}");
    let err = refused(r, &["commit", "log2.1"]);
    assert!(err.contains("committed with another log?"), "{err}");
    assert!(refused(r, &["commit", "log1.1", "--patch", "missing.patch"]).contains("--patch: "));
}

#[test]
fn agents_racing_in_one_folder_each_get_their_own_log() {
    let p = committed_project(&[], "");
    let r = p.path();
    let ids: Vec<(usize, String)> = std::thread::scope(|s| {
        let workers: Vec<_> = (0..6)
            .map(|i| {
                s.spawn(move || {
                    let (file, owner) = (format!("w{i}.py"), format!("worker {i}"));
                    fs::write(r.join(&file), file.as_str()).unwrap();
                    let out = ok(r, &["log", &format!("adds {file}"), "--owner", &owner, "--only", &file]);
                    let id = out.split_whitespace().nth(1).unwrap().to_string();
                    fill(r, &id);
                    ok(r, &["commit", &id]);
                    (i, id)
                })
            })
            .collect();
        workers.into_iter().map(|w| w.join().unwrap()).collect()
    });
    for (i, id) in ids {
        let text = log_text(r, &id);
        assert!(text.contains(&format!("- A w{i}.py ")) && text.matches("\n- A ").count() == 1, "{text}");
    }
    assert_eq!(git(r, &["status", "--porcelain"]), "");
    audit_ok(r);
}
