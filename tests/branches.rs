//! Parallel branches, worktrees, merges and rebases (found by stress testing).

use std::fs;
use std::path::Path;

mod common;
use common::{committed_project, fill, git, trace};

fn change(r: &Path, title: &str, file: &str, thread: Option<&str>) -> String {
    let p = r.join(file);
    let old = fs::read_to_string(&p).unwrap_or_default();
    fs::write(&p, format!("{old}{title}\n")).unwrap();
    let mut args = vec!["log", title];
    if let Some(t) = thread {
        args.extend(["--thread", t]);
    }
    let (code, out, err) = trace(r, &args);
    assert_eq!(code, 0, "log {title}: {err}");
    let id = out.split_whitespace().nth(1).unwrap().to_string();
    fill(r, &id);
    let (code, _, err) = trace(r, &["commit"]);
    assert_eq!(code, 0, "commit {title}: {err}");
    id
}

fn base_branch(r: &Path) -> String {
    git(r, &["branch", "--show-current"]).trim().to_string()
}

fn merge(r: &Path, branch: &str) -> String {
    let out = std::process::Command::new("git")
        .args([
            "-c",
            "user.name=T",
            "-c",
            "user.email=t@example.invalid",
            "merge",
            "--no-edit",
            branch,
        ])
        .current_dir(r)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "merge {branch}: {}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn parallel_branches_get_distinct_ids_and_merge_cleanly() {
    let p = committed_project(&[], "");
    let r = p.path();
    let main = base_branch(r);
    change(r, "base", "a.rs", None);
    git(r, &["checkout", "-qb", "feat-a"]);
    let a1 = change(r, "feature A", "fa.rs", None);
    let a2 = change(r, "base follow-up on A", "a.rs", Some("log1"));
    git(r, &["checkout", "-q", &main]);
    git(r, &["checkout", "-qb", "feat-b"]);
    let b1 = change(r, "feature B", "fb.rs", None);
    let b2 = change(r, "base follow-up on B", "b.rs", Some("log1"));
    assert_ne!(a1, b1, "new threads must differ across branches");
    assert_ne!(a2, b2, "thread steps must differ across branches");

    // Human notes edited on both sides merge too; generated block never conflicts.
    git(r, &["checkout", "-q", &main]);
    merge(r, "feat-a");
    merge(r, "feat-b");
    assert_eq!(git(r, &["status", "--porcelain"]), "");
    assert_eq!(trace(r, &["validate"]).0, 0);
    let (_, next, _) = trace(r, &["status"]);
    assert!(
        next.contains("`trace audit --fix-main`"),
        "stale block after merge is pointed out: {next}"
    );
    trace(r, &["audit", "--fix-main"]);
    let (code, out, _) = trace(r, &["audit", "--full"]);
    assert_eq!(code, 0, "{out}");
    assert!(!out.contains("ERROR"), "{out}");
    // The next id after the merge continues past everything seen.
    let next_id = change(r, "after merge", "c.rs", None);
    assert_eq!(next_id, "log4.1");
}

#[test]
fn notes_in_main_md_merge_while_block_is_kept() {
    let p = committed_project(&[], "");
    let r = p.path();
    let main = base_branch(r);
    let main_md = r.join("MAIN.md");
    git(r, &["checkout", "-qb", "side"]);
    change(r, "side work", "s.rs", None);
    fs::write(
        &main_md,
        fs::read_to_string(&main_md).unwrap() + "Side note.\n",
    )
    .unwrap();
    common::commit_raw(r, "note on side");
    git(r, &["checkout", "-q", &main]);
    change(r, "main work", "m.rs", None);
    merge(r, "side");
    let text = fs::read_to_string(&main_md).unwrap();
    assert!(
        text.contains("Side note.") && !text.contains("<<<<<<<"),
        "{text}"
    );
    assert_eq!(text.matches("<!-- trace:begin").count(), 1);
}

#[test]
fn worktrees_reserve_ids_atomically() {
    let p = committed_project(&[], "");
    let r = p.path();
    change(r, "base", "a.rs", None);
    let wt = r.join("wt");
    git(
        r,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "agent2",
            wt.to_str().unwrap(),
        ],
    );
    // Draft in the main checkout reserves log2.1; the worktree must skip it even
    // though nothing has been committed yet.
    fs::write(r.join("x.rs"), "x").unwrap();
    let (_, out, _) = trace(r, &["log", "agent one"]);
    assert!(out.contains("log2.1"), "{out}");
    fs::write(wt.join("y.rs"), "y").unwrap();
    let (_, out, _) = trace(&wt, &["log", "agent two"]);
    assert!(out.contains("log3.1"), "{out}");
}

#[test]
fn rebase_keeps_records_consistent() {
    let p = committed_project(&[], "");
    let r = p.path();
    let main = base_branch(r);
    change(r, "base", "a.rs", None);
    git(r, &["checkout", "-qb", "topic"]);
    change(r, "topic work", "t.rs", None);
    git(r, &["checkout", "-q", &main]);
    change(r, "main moves on", "m.rs", None);
    git(r, &["checkout", "-q", "topic"]);
    let out = std::process::Command::new("git")
        .args([
            "-c",
            "user.name=T",
            "-c",
            "user.email=t@example.invalid",
            "rebase",
            &main,
        ])
        .current_dir(r)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(trace(r, &["validate"]).0, 0);
    trace(r, &["audit", "--fix-main"]);
    let (code, out, _) = trace(r, &["audit", "--full"]);
    assert_eq!(code, 0, "{out}");
    assert!(!out.contains("ERROR"), "{out}");
}

#[test]
fn init_repairs_merge_driver_in_a_fresh_clone() {
    let p = committed_project(&[], "");
    let clone = tempfile::tempdir().unwrap();
    let dest = clone.path().join("c");
    git(
        clone.path(),
        &[
            "clone",
            "-q",
            p.path().to_str().unwrap(),
            dest.to_str().unwrap(),
        ],
    );
    assert!(std::process::Command::new("git")
        .args(["config", "merge.trace-main.driver"])
        .current_dir(&dest)
        .output()
        .unwrap()
        .stdout
        .is_empty());
    assert_eq!(trace(&dest, &["init"]).0, 0);
    // The driver is the exact binary that ran init, so merges use this build, not
    // whatever `trace` happens to be on PATH.
    let exe = env!("CARGO_BIN_EXE_trace").replace('\\', "/");
    assert_eq!(
        git(&dest, &["config", "merge.trace-main.driver"]).trim(),
        format!("if [ -x \"{exe}\" ]; then \"{exe}\" merge-main %O %A %B; else trace merge-main %O %A %B; fi")
    );
}

#[test]
fn squash_merge_is_checked_as_one_combined_change() {
    let p = committed_project(&[], "");
    let r = p.path();
    let main = base_branch(r);
    change(r, "base", "a.rs", None);
    git(r, &["checkout", "-qb", "sq"]);
    change(r, "step one", "s.rs", None);
    change(r, "step two", "s.rs", Some("log2"));
    change(r, "temp file", "tmp.rs", None);
    fs::remove_file(r.join("tmp.rs")).unwrap();
    trace(r, &["log", "drop temp", "--thread", "log3"]);
    fill(r, "log3.2");
    trace(r, &["commit"]);
    git(r, &["checkout", "-q", &main]);
    git(r, &["merge", "--squash", "-q", "sq"]);
    common::commit_raw(r, "squashed sq");
    let (code, out, _) = trace(r, &["audit", "--full"]);
    assert!(
        out.contains("log-squashed") && out.contains("log2.1, log2.2, log3.1, log3.2"),
        "{out}"
    );
    assert!(!out.contains("ERROR"), "{out}");
    assert_eq!(code, 0, "warnings only: {out}");
    assert!(
        !out.contains("unlogged-commit"),
        "the squash adds the logs: {out}"
    );

    // A lie inside a squash is still caught.
    git(r, &["reset", "-q", "--hard", "HEAD~1"]);
    git(r, &["merge", "--squash", "-q", "sq"]);
    fs::write(r.join("sneaky.rs"), "x").unwrap();
    common::commit_raw(r, "squashed sq");
    let (code, out, _) = trace(r, &["audit", "--full"]);
    assert_eq!(code, 1);
    assert!(out.contains("has unlisted changes: A sneaky.rs"), "{out}");
}
