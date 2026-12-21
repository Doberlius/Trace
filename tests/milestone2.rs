//! Milestone 2: `trace log`, `commit`, `show`, `history`.

use std::fs;
use std::path::Path;

mod common;
use common::{git, trace};

/// An initialized project whose init files are already committed.
fn project() -> tempfile::TempDir {
    let p = common::project();
    git(p.path(), &["add", "-A"]);
    git(p.path(), &["-c", "user.name=T", "-c", "user.email=t@example.invalid", "commit", "-qm", "init"]);
    p
}

fn write(root: &Path, rel: &str, text: &str) {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
}

fn log_path(root: &Path, id: &str) -> std::path::PathBuf {
    root.join("trace/logs").join(id.split('.').next().unwrap()).join(format!("{id}.md"))
}

/// Replace the TODO placeholder lines like an agent would.
fn fill(root: &Path, id: &str) {
    let p = log_path(root, id);
    let text = fs::read_to_string(&p).unwrap();
    let filled: Vec<String> = text
        .lines()
        .map(|l| if l.contains("TODO") { "Filled in.".to_string() } else { l.to_string() })
        .collect();
    fs::write(p, filled.join("\n") + "\n").unwrap();
}

/// log + fill + commit in one go; returns the id.
fn change(root: &Path, title: &str, extra: &[&str]) -> String {
    let mut args = vec!["log", title];
    args.extend_from_slice(extra);
    let (code, out, err) = trace(root, &args);
    assert_eq!(code, 0, "log: {err}");
    let id = out.split_whitespace().nth(1).unwrap().to_string();
    fill(root, &id);
    let (code, _, err) = trace(root, &["commit"]);
    assert_eq!(code, 0, "commit: {err}");
    id
}

#[test]
fn log_commit_roundtrip() {
    let p = project();
    let r = p.path();
    write(r, "src/a.rs", "fn a() {}\n");

    let (code, out, _) = trace(r, &["log", "Add a"]);
    assert_eq!(code, 0);
    assert!(out.starts_with("drafted log1.1 (1 file(s))"), "{out}");
    let draft = fs::read_to_string(log_path(r, "log1.1")).unwrap();
    let blob = git(r, &["hash-object", "src/a.rs"]);
    assert!(draft.contains(&format!("files: [A src/a.rs {}]", &blob[..12])), "{draft}");
    assert!(!draft.contains("base: -"));

    let (code, _, err) = trace(r, &["commit"]);
    assert_eq!(code, 2, "unfilled draft must be refused");
    assert!(err.contains("TODO"));

    fill(r, "log1.1");
    let (code, out, err) = trace(r, &["commit"]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("sealed log1.1") && out.contains("next: `trace verify log1.1`"));

    let msg = git(r, &["log", "-1", "--format=%B"]);
    assert!(msg.starts_with("log1.1: Add a") && msg.contains("Trace-Log: log1.1"), "{msg}");
    assert_eq!(git(r, &["status", "--porcelain"]), "", "tree should be clean");
    assert_eq!(trace(r, &["validate"]).1, "validate: ok\n");
    let (_, show, _) = trace(r, &["show", "log1.1"]);
    assert!(show.contains("status: IMPLEMENTED | commit: "), "{show}");
}

#[test]
fn word_todo_in_prose_is_allowed() {
    let p = project();
    let r = p.path();
    write(r, "a.txt", "1");
    trace(r, &["log", "mentions todo"]);
    fill(r, "log1.1");
    let path = log_path(r, "log1.1");
    let text = fs::read_to_string(&path).unwrap().replacen("Filled in.", "Removed the TODO list.", 1);
    fs::write(&path, text).unwrap();
    assert_eq!(trace(r, &["commit"]).0, 0);
}

#[test]
fn threads_and_dependencies() {
    let p = project();
    let r = p.path();
    write(r, "a.txt", "1");
    assert_eq!(change(r, "first", &[]), "log1.1");
    write(r, "b.txt", "1");
    assert_eq!(change(r, "second", &[]), "log2.1");
    write(r, "a.txt", "2");
    assert_eq!(change(r, "follow-up", &["--thread", "log1"]), "log1.2");
    let text = fs::read_to_string(log_path(r, "log1.2")).unwrap();
    assert!(text.contains("depends: [log1.1]"));
    assert!(text.contains("files: [M a.txt "));

    write(r, "c.txt", "1");
    assert_eq!(trace(r, &["log", "x", "--thread", "log9"]).0, 2);
    assert_eq!(trace(r, &["log", "x", "--thread", "bad"]).0, 2);
}

#[test]
fn log_refuses_without_changes_or_with_open_draft() {
    let p = project();
    let r = p.path();
    let (code, _, err) = trace(r, &["log", "nothing"]);
    assert_eq!(code, 2);
    assert!(err.contains("no changes"));

    write(r, "Cargo.lock", "x"); // ignored by default config
    assert_eq!(trace(r, &["log", "only ignored"]).0, 2);

    write(r, "a.txt", "1");
    assert_eq!(trace(r, &["log", "one"]).0, 0);
    let (code, _, err) = trace(r, &["log", "two"]);
    assert_eq!(code, 2);
    assert!(err.contains("draft log1.1 already exists"));
}

#[test]
fn commit_refreshes_file_list() {
    let p = project();
    let r = p.path();
    write(r, "a.txt", "1");
    trace(r, &["log", "grow"]);
    write(r, "b.txt", "late addition");
    fill(r, "log1.1");
    assert_eq!(trace(r, &["commit"]).0, 0);
    let text = fs::read_to_string(log_path(r, "log1.1")).unwrap();
    assert!(text.contains("A a.txt ") && text.contains("A b.txt "), "{text}");
    assert_eq!(trace(r, &["validate"]).0, 0);
}

#[test]
fn deletes_and_modifications() {
    let p = project();
    let r = p.path();
    write(r, "keep.txt", "1");
    write(r, "gone.txt", "1");
    change(r, "start", &[]);
    write(r, "keep.txt", "2");
    fs::remove_file(r.join("gone.txt")).unwrap();
    change(r, "edit", &[]);
    let text = fs::read_to_string(log_path(r, "log2.1")).unwrap();
    assert!(text.contains("files: [D gone.txt -, M keep.txt "), "{text}");
}

#[test]
fn failed_git_commit_undoes_seal() {
    let p = project();
    let r = p.path();
    write(r, "a.txt", "1");
    trace(r, &["log", "blocked"]);
    fill(r, "log1.1");
    write(r, ".git/hooks/pre-commit", "#!/bin/sh\nexit 1\n");
    let events_before = fs::read_to_string(r.join("trace/events.tsv")).unwrap();
    let (code, _, err) = trace(r, &["commit"]);
    assert_eq!(code, 2);
    assert!(err.contains("seal undone"), "{err}");
    assert_eq!(fs::read_to_string(r.join("trace/events.tsv")).unwrap(), events_before);
    fs::remove_file(r.join(".git/hooks/pre-commit")).unwrap();
    assert_eq!(trace(r, &["commit"]).0, 0, "retry after fixing the hook");
}

#[test]
fn history_order_and_filters() {
    let p = project();
    let r = p.path();
    write(r, "src/a.rs", "1");
    change(r, "one", &[]);
    write(r, "docs/b.md", "1");
    change(r, "two", &[]);
    write(r, "src/a.rs", "2");
    change(r, "three", &["--thread", "log1"]);

    let (code, out, _) = trace(r, &["history"]);
    assert_eq!(code, 0);
    let ids: Vec<&str> = out.lines().map(|l| l.split_whitespace().next().unwrap()).collect();
    assert_eq!(ids, ["log1.2", "log2.1", "log1.1"]);
    assert!(out.lines().next().unwrap().contains("IMPLEMENTED"));

    let ids = |args: &[&str]| -> Vec<String> {
        trace(r, args).1.lines().map(|l| l.split_whitespace().next().unwrap().to_string()).collect()
    };
    assert_eq!(ids(&["history", "log1"]), ["log1.2", "log1.1"]);
    assert_eq!(ids(&["history", "--file", "src"]), ["log1.2", "log1.1"]);
    assert_eq!(ids(&["history", "--file", "docs/b.md"]), ["log2.1"]);

    let (_, json, _) = trace(r, &["history", "--json", "log2"]);
    assert!(json.starts_with("[{\"id\":\"log2.1\",\"status\":\"IMPLEMENTED\""), "{json}");
}

#[test]
fn show_errors_and_json() {
    let p = project();
    let r = p.path();
    assert_eq!(trace(r, &["show", "log1.1"]).0, 2);
    write(r, "a.txt", "1");
    change(r, "one", &[]);
    let (code, json, _) = trace(r, &["show", "log1.1", "--json"]);
    assert_eq!(code, 0);
    assert!(json.contains("\"status\":\"IMPLEMENTED\"") && json.contains("\"kind\":\"seal\""), "{json}");
}
