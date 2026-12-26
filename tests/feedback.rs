//! Problems found by using Trace on a real project (feedback of 2026-12-26).

use std::fs;
use std::path::Path;

mod common;
use common::{commit_raw, committed_project, fill, git, log_file, sealed_change, trace};

fn clean_audit(r: &Path) {
    let (code, out, _) = trace(r, &["audit", "--full", "--strict"]);
    assert_eq!(code, 0, "{out}");
}

/// Files in the newest commit.
fn committed(r: &Path) -> Vec<String> {
    git(r, &["show", "--name-only", "--format=", "HEAD"]).lines().map(String::from).collect()
}

#[test]
fn unreadable_changes_are_reported_never_counted_as_none() {
    let p = committed_project(&["echo ran> ran.txt"], "");
    let r = p.path();
    let id = sealed_change(r, "a.txt", &[]);
    fs::write(r.join("b.txt"), "waiting").unwrap();
    let events = fs::read_to_string(r.join("trace/events.tsv")).unwrap();
    fs::write(r.join(".git/index"), "broken").unwrap(); // `git status` now fails

    let (_, out, _) = trace(r, &["status"]);
    assert!(out.contains("uncommitted: unknown, could not read changes: "), "{out}");
    assert!(!out.contains("nothing to record"), "{out}");
    let (_, out, _) = trace(r, &["status", "--json"]);
    assert!(out.contains("\"pending_files\":null,\"pending_error\":\""), "{out}");
    let (_, out, _) = trace(r, &["handoff"]);
    assert!(out.contains("Working tree: unknown, could not read changes"), "{out}");
    let (_, out, _) = trace(r, &["handoff", "--json"]);
    assert!(out.contains("\"uncommitted\":null"), "{out}");
    let (code, out, _) = trace(r, &["audit"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("could not read changes"), "{out}");
    let (code, _, err) = trace(r, &["verify", &id]);
    assert_eq!(code, 2);
    assert!(err.contains("could not read changes, tests not run"), "{err}");
    assert!(!r.join("ran.txt").exists(), "tests did not run");
    assert_eq!(fs::read_to_string(r.join("trace/events.tsv")).unwrap(), events, "nothing recorded");
}

/// Enough long paths to exceed the 32,767 characters Windows allows on a command line.
fn many_files(r: &Path, n: usize) {
    let dir = r.join("assets/a_long_directory_name_for_the_scene_textures");
    fs::create_dir_all(&dir).unwrap();
    for i in 0..n {
        fs::write(dir.join(format!("texture_file_number_{i:04}.txt")), i.to_string()).unwrap();
    }
}

#[test]
fn big_change_is_logged_and_committed_in_part() {
    let p = committed_project(&[], "");
    let r = p.path();
    many_files(r, 600);
    fs::write(r.join("other.txt"), "x").unwrap();
    let (code, out, err) = trace(r, &["log", "big"]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("(601 file(s))"), "{out}");
    fill(r, "log1.1");
    let (code, out, err) = trace(r, &["commit", "log1.1", "--only", "assets"]);
    assert_eq!(code, 0, "600 file lines do not count towards limit.log: {err}");
    assert!(out.contains("sealed log1.1 (600 file(s))") && out.contains("left uncommitted: 1 other"), "{out}");
    let (_, out, _) = trace(r, &["show", "log1.1"]);
    assert!(out.contains("- ... +580 more\n") && out.lines().count() < 45, "{out}");
    assert_eq!(git(r, &["status", "--porcelain"]), "?? other.txt\n");
    clean_audit_except_pending(r);
}

fn clean_audit_except_pending(r: &Path) {
    let (code, out, _) = trace(r, &["audit", "--full"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.lines().filter(|l| l.starts_with("WARN")).all(|l| l.contains("pending-changes")), "{out}");
}

#[test]
fn commit_only_leaves_other_work_alone() {
    let p = committed_project(&[], "");
    let r = p.path();
    for f in ["mine.txt", "gone.txt", "[id].txt", "i.txt", "theirs.txt", "Cargo.lock"] {
        fs::write(r.join(f), "old").unwrap();
    }
    fs::create_dir(r.join("sub")).unwrap();
    commit_raw(r, "files");
    git(r, &["rm", "-q", "gone.txt"]); // staged deletion
    for f in ["mine.txt", "[id].txt", "i.txt", "theirs.txt", "Cargo.lock"] {
        fs::write(r.join(f), "new").unwrap();
    }
    git(r, &["add", "theirs.txt"]); // someone else's staged work
    fs::write(r.join("sub/new.txt"), "new").unwrap();
    fs::write(r.join("trace/.pending"), "mine.txt\ntheirs.txt\n").unwrap();
    trace(r, &["log", "mine"]);
    fill(r, "log1.1");

    let (code, _, err) = trace(r, &["commit", "log1.1", "--only", "nope.txt"]);
    assert!(code == 2 && err.contains("no uncommitted change at `nope.txt`"), "{err}");
    let (code, _, err) = trace(r, &["commit", "log1.1", "--only", "../elsewhere.txt"]);
    assert!(code == 2 && err.contains("is outside"), "{err}");

    // Paths are relative to where the command runs.
    let args = ["commit", "log1.1", "--only", "../mine.txt", "../gone.txt", "../[id].txt", "../Cargo.lock", "."];
    let (code, out, err) = trace(&r.join("sub"), &args);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("sealed log1.1 (4 file(s))") && out.contains("left uncommitted: 2 other"), "{out}");
    let mut files = committed(r);
    files.sort();
    let expect = ["Cargo.lock", "MAIN.md", "[id].txt", "gone.txt", "mine.txt", "sub/new.txt", "trace/events.tsv", "trace/logs/log1/log1.1.md"];
    assert_eq!(files, expect);
    assert_eq!(git(r, &["status", "--porcelain"]), " M i.txt\nM  theirs.txt\n", "still there, still staged");
    assert_eq!(fs::read_to_string(r.join("trace/.pending")).unwrap(), "theirs.txt\n");
    let log = fs::read_to_string(log_file(r, "log1.1")).unwrap();
    assert!(log.contains("- D gone.txt -\n") && !log.contains("theirs.txt"), "{log}");
}

#[test]
fn failed_partial_commit_restores_index_and_draft() {
    let p = committed_project(&[], "");
    let r = p.path();
    fs::write(r.join("a.txt"), "x").unwrap();
    fs::write(r.join("b.txt"), "x").unwrap();
    trace(r, &["log", "t"]);
    fill(r, "log1.1");
    let events = fs::read_to_string(r.join("trace/events.tsv")).unwrap();
    common::failing_hook(r, "pre-commit");
    assert_eq!(trace(r, &["commit", "log1.1", "--only", "a.txt"]).0, 2);
    assert_eq!(fs::read_to_string(r.join("trace/events.tsv")).unwrap(), events);
    assert_eq!(git(r, &["diff", "--cached", "--name-only"]), "");
}

#[test]
fn first_partial_commit_works_before_any_other_and_in_a_subfolder_project() {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q"]);
    let r = &dir.path().join("app");
    fs::create_dir(r).unwrap();
    trace(r, &["init"]);
    fs::write(r.join("a.txt"), "x").unwrap();
    fs::write(r.join("b.txt"), "x").unwrap();
    assert_eq!(trace(r, &["log", "t"]).0, 0);
    fill(r, "log1.1");
    let (code, _, err) = trace(r, &["commit", "log1.1", "--only", "a.txt"]);
    assert_eq!(code, 0, "{err}");
    assert!(committed(r).contains(&"app/trace/config".to_string()), "a clone must be a Trace project");
    assert!(!committed(r).contains(&"app/b.txt".to_string()));
    clean_audit_except_pending(r);
}

#[test]
fn baseline_records_an_existing_project_in_one_commit() {
    let dir = tempfile::tempdir().unwrap();
    let r = dir.path();
    git(r, &["init", "-q"]);
    fs::write(r.join("old.txt"), "x").unwrap();
    commit_raw(r, "before trace");
    many_files(r, 600);
    let (_, out, _) = trace(r, &["init"]);
    assert!(out.contains("trace init --baseline"), "{out}");
    let (code, out, err) = trace(r, &["init", "--baseline"]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("baseline: 602 existing file(s)"), "600 + .gitattributes + .gitignore: {out}");
    assert_eq!(git(r, &["status", "--porcelain"]), "");
    clean_audit(r);
    let (code, out, _) = trace(r, &["init", "--baseline"]);
    assert!(code == 0 && out.contains("nothing to record"), "{out}");

    sealed_change(r, "new.txt", &[]);
    clean_audit(r);
}

#[test]
fn late_baseline_counts_as_recorded_but_the_trailer_alone_does_not() {
    let p = committed_project(&[], ""); // Trace set up earlier, work never logged
    let r = p.path();
    fs::write(r.join("a.txt"), "x").unwrap();
    let (code, out, _) = trace(r, &["init", "--baseline", "--json"]);
    assert_eq!(code, 0);
    assert!(out.starts_with("{\"ok\":true,\"files\":1,") && out.lines().count() == 1, "{out}");
    clean_audit(r);

    fs::write(r.join("b.txt"), "x").unwrap();
    trace(r, &["log", "open"]);
    let (code, _, err) = trace(r, &["init", "--baseline"]);
    assert!(code == 2 && err.contains("draft log1.1"), "{err}");
    fs::remove_dir_all(r.join("trace/logs/log1")).unwrap();
    commit_raw(r, "sneaky\n\nTrace-Log: baseline");
    let (code, out, _) = trace(r, &["audit", "--full"]);
    assert!(code == 1 && out.contains("trailer-mismatch"), "{out}");
}

#[test]
fn approval_stores_words_and_fingerprint_without_changing_status() {
    let p = committed_project(&[], "");
    let r = p.path();
    let id = sealed_change(r, "a.txt", &[]);
    fs::create_dir(r.join("renders")).unwrap();
    fs::write(r.join("renders/shot 1.png"), b"\x89PNG\r\n").unwrap();
    let (code, _, err) = trace(r, &["approve", &id, "--note", "  "]);
    assert!(code == 2 && err.contains("--note"), "{err}");
    assert_eq!(trace(r, &["approve", "log9.9", "--note", "x"]).0, 2);
    assert_eq!(trace(r, &["approve", &id, "--note", "x", "--file", "missing.png"]).0, 2);
    let args = ["approve", &id, "--file", "shot 1.png", "--note", "I like it,\nkeep the fog"];
    let (code, _, err) = trace(&r.join("renders"), &args);
    assert_eq!(code, 0, "{err}");
    assert_eq!(committed(r), ["trace/events.tsv"], "the picture is not committed");
    let (_, out, _) = trace(r, &["show", &id]);
    assert!(out.contains("status: IMPLEMENTED"), "{out}");
    let sha = trace::util::sha16(b"\x89PNG\r\n");
    assert!(out.contains(&format!("files=[renders/shot 1.png 6 {sha}] note=I like it, keep the fog")), "{out}");
    clean_audit_except_pending(r);
}

#[test]
fn files_outside_git_are_fingerprinted_and_named_on_rollback() {
    let p = committed_project(&[], "asset = *.blend\n");
    let r = p.path();
    fs::write(r.join(".gitignore"), "*.blend\n*.tmp\ntrace/.lock\ntrace/.pending\n").unwrap();
    fs::write(r.join("scene 1.blend"), "v1").unwrap();
    fs::write(r.join("junk.tmp"), "x").unwrap();
    let manifest = |r: &Path| fs::read_to_string(r.join("trace/assets.tsv")).unwrap();
    sealed_change(r, "a.py", &[]);
    assert!(manifest(r).ends_with(&format!("{}\t2\tscene 1.blend\n", trace::util::sha16(b"v1"))), "{}", manifest(r));
    assert!(!manifest(r).contains("junk.tmp"));

    fs::write(r.join("scene 1.blend"), "v2 longer").unwrap();
    fs::write(r.join("b.py"), "x").unwrap();
    trace(r, &["log", "second"]);
    fill(r, "log2.1");
    let (code, out, err) = trace(r, &["commit", "log2.1", "--only", "b.py"]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("fingerprinted 1 file(s) outside Git"), "{out}");
    assert!(manifest(r).contains(&trace::util::sha16(b"v2 longer")));
    assert_eq!(git(r, &["status", "--porcelain"]), "");
    clean_audit(r);

    let (_, out, _) = trace(r, &["rollback", "log2.1"]);
    assert!(out.contains("NOT restored (outside Git, changed with log2.1): scene 1.blend"), "{out}");
}

#[test]
fn logs_written_by_older_builds_still_work() {
    let p = committed_project(&[], "");
    let r = p.path();
    fs::write(r.join("a.txt"), "x").unwrap();
    trace(r, &["log", "old draft"]);
    fill(r, "log1.1");
    // Rewrite the draft the way builds before 0.4.0 stored it.
    let path = log_file(r, "log1.1");
    let text = fs::read_to_string(&path).unwrap();
    let (head, _) = text.split_once("## Files").unwrap();
    fs::write(&path, head.replacen("tests:", "files: [A a.txt 0123456]\ntests:", 1)).unwrap();
    let (code, _, err) = trace(r, &["commit"]);
    assert_eq!(code, 0, "{err}");
    let text = fs::read_to_string(&path).unwrap();
    assert!(text.contains("\nfiles: [A a.txt ") && !text.contains("## Files"), "{text}");
    clean_audit(r);
    let (_, out, _) = trace(r, &["history", "--file", "a.txt"]);
    assert!(out.contains("log1.1"), "{out}");
}

#[test]
fn version_names_the_source_commit() {
    let (_, out, _) = trace(Path::new("."), &["--version"]);
    assert!(out.starts_with(&format!("trace {}", env!("CARGO_PKG_VERSION"))), "{out}");
}

#[test]
fn files_with_only_new_line_endings_are_not_claimed() {
    let p = committed_project(&[], "");
    let r = p.path();
    git(r, &["config", "core.autocrlf", "true"]);
    fs::write(r.join("eol.txt"), "one\r\ntwo\r\n").unwrap();
    fs::write(r.join("real.txt"), "a\n").unwrap();
    commit_raw(r, "files");
    fs::write(r.join("eol.txt"), "one\ntwo\n").unwrap(); // same blob, different size on disk
    fs::write(r.join("real.txt"), "b\n").unwrap();
    assert!(git(r, &["status", "--porcelain"]).contains("eol.txt"), "git calls it modified");
    let (_, out, err) = trace(r, &["log", "edit"]);
    assert!(out.contains("(1 file(s))"), "{out}{err}");
    fill(r, "log1.1");
    assert_eq!(trace(r, &["commit"]).0, 0);
    let (code, out, _) = trace(r, &["audit", "--full"]);
    assert!(code == 0 && !out.contains("log-"), "{out}");
}

#[test]
fn audit_tells_unchanged_files_from_false_claims() {
    for (sha_is_real, code, finding) in [(true, 0, "WARN  log-unchanged"), (false, 1, "ERROR log-diff")] {
        let p = committed_project(&[], "");
        let r = p.path();
        fs::write(r.join("same.txt"), "x").unwrap();
        commit_raw(r, "files");
        fs::write(r.join("a.txt"), "x").unwrap();
        trace(r, &["log", "t"]);
        fill(r, "log1.1");
        let blob = git(r, &["hash-object", "same.txt"]);
        let sha = if sha_is_real { &blob[..12] } else { "0123456789ab" };
        // Seal by hand with one more claim than the commit has.
        let path = log_file(r, "log1.1");
        let text = fs::read_to_string(&path).unwrap() + &format!("- M same.txt {sha}\n");
        fs::write(&path, &text).unwrap();
        let seal = format!("sha={}", trace::util::sha16(text.as_bytes()));
        trace::events::append(&r.join("trace/events.tsv"), "seal", "log1.1", &seal).unwrap();
        trace(r, &["audit", "--fix-main"]);
        commit_raw(r, "log1.1: t\n\nTrace-Log: log1.1");
        let (got, out, _) = trace(r, &["audit", "--full"]);
        assert!(got == code && out.contains(finding), "{out}");
    }
}

#[test]
fn settings_changes_are_listed_in_the_log() {
    let p = committed_project(&[], "");
    let r = p.path();
    let cfg = r.join("trace/config");
    let edit = |line: &str| fs::write(&cfg, fs::read_to_string(&cfg).unwrap() + line).unwrap();
    edit("ignore = big/\n");
    let (_, out, _) = trace(r, &["status"]);
    assert!(out.starts_with("project v0.1.0 | ") && out.contains("uncommitted: 1 file(s)"), "{out}");
    let (code, _, err) = trace(r, &["log", "only settings"]);
    assert_eq!(code, 0, "{err}");
    fill(r, "log1.1");
    assert_eq!(trace(r, &["commit"]).0, 0);
    assert!(fs::read_to_string(log_file(r, "log1.1")).unwrap().contains("\n- M trace/config "));

    // Left out by --only unless named.
    edit("ignore = huge/\n");
    fs::write(r.join("a.txt"), "x").unwrap();
    trace(r, &["log", "code"]);
    fill(r, "log2.1");
    let (_, out, _) = trace(r, &["commit", "log2.1", "--only", "a.txt"]);
    assert!(out.contains("left uncommitted: 1 other"), "{out}");
    trace(r, &["log", "settings"]);
    fill(r, "log3.1");
    let (code, out, err) = trace(r, &["commit", "log3.1", "--only", "trace/config"]);
    assert!(code == 0 && out.contains("sealed log3.1 (1 file(s))"), "{out}{err}");
    let (code, out, _) = trace(r, &["audit", "--full"]);
    assert!(code == 0 && !out.contains("log-diff"), "{out}");
}

#[test]
fn approvals_show_before_someone_edits_the_file() {
    let p = committed_project(&[], "");
    let r = p.path();
    let id = sealed_change(r, "a.txt", &[]);
    assert_eq!(trace(r, &["approve", &id, "--note", "keep the fog"]).0, 0);
    for i in 0..6 {
        fs::write(r.join("a.txt"), i.to_string()).unwrap();
        trace(r, &["log", "later"]);
        fill(r, &format!("log{}.1", i + 2));
        assert_eq!(trace(r, &["commit"]).0, 0);
    }
    let (_, out, _) = trace(r, &["history"]);
    assert!(out.contains("log1.1    IMPLEMENTED APPROVED 20") && out.contains("log2.1    IMPLEMENTED          20"), "{out}");
    let (_, out, _) = trace(r, &["history", "--json"]);
    assert!(out.contains("\"status\":\"IMPLEMENTED\"") && out.contains("\"approved\":\"keep the fog\""), "{out}");
    let (_, out, _) = trace(r, &["regression", "a.txt"]);
    assert!(out.contains("(+2 older)") && out.contains("approved by a person: log1.1: keep the fog\n"), "{out}");
    let (_, out, _) = trace(r, &["rollback", "log1.1"]);
    assert!(out.contains("approved by a person: keep the fog"), "{out}");
    clean_audit(r);
}

#[test]
fn notes_in_main_md_are_listed_with_the_committed_hash() {
    let p = committed_project(&[], "");
    let r = p.path();
    let main = r.join("MAIN.md");
    let note = |s: &str| fs::write(&main, fs::read_to_string(&main).unwrap() + s).unwrap();
    let blob = || git(r, &["rev-parse", "HEAD:MAIN.md"])[..12].to_string();
    let first = sealed_change(r, "a.txt", &[]);
    assert!(!fs::read_to_string(log_file(r, &first)).unwrap().contains("MAIN.md"), "only the block changed");

    note("The fog stays.\n");
    let (_, out, _) = trace(r, &["status"]);
    assert!(out.contains("uncommitted: 1 file(s)") && out.contains("\nno recorded audit\n"), "{out}");
    let id = sealed_change(r, "b.txt", &[]);
    let text = fs::read_to_string(log_file(r, &id)).unwrap();
    assert!(text.contains(&format!("\n- M MAIN.md {}\n", blob())), "{text}");
    assert_eq!(git(r, &["status", "--porcelain"]), "");
    let seals = fs::read_to_string(r.join("trace/events.tsv")).unwrap().matches("\tseal\t").count();
    assert_eq!(seals, 2, "sealed once");

    // --only always commits MAIN.md, so the log says so.
    note("And the lamp.\n");
    fs::write(r.join("a.txt"), "x").unwrap();
    fs::write(r.join("b.txt"), "x").unwrap();
    trace(r, &["log", "part"]);
    fill(r, "log3.1");
    let (code, out, err) = trace(r, &["commit", "log3.1", "--only", "a.txt"]);
    assert!(code == 0 && out.contains("(2 file(s))") && out.contains("left uncommitted: 1 other"), "{out}{err}");
    assert!(fs::read_to_string(log_file(r, "log3.1")).unwrap().contains(&format!("- M MAIN.md {}", blob())));
    clean_audit_except_pending(r);
}

#[test]
fn rollback_leaves_untracked_files_alone() {
    // The project is a subfolder, and its log's commit also carries a file from outside it.
    let top = tempfile::tempdir().unwrap();
    let t = top.path();
    git(t, &["init", "-q"]);
    let r = &t.join("sub");
    fs::create_dir(r).unwrap();
    assert_eq!(trace(r, &["init"]).0, 0);
    commit_raw(t, "init");
    fs::write(t.join("outside.txt"), "x").unwrap();
    git(t, &["add", "outside.txt"]);
    fs::write(r.join("Cargo.lock"), "x").unwrap();
    let id = sealed_change(r, "a.txt", &[]);
    assert!(committed(t).contains(&"outside.txt".to_string()));

    fs::write(r.join("mine.txt"), "unfinished").unwrap();
    let (code, out, err) = trace(r, &["rollback", &id, "--yes"]);
    assert!(code == 0 && out.contains("left uncommitted: 1 other"), "{out}{err}");
    assert_eq!(git(t, &["status", "--porcelain"]), "?? sub/mine.txt\n");
    let files = committed(t);
    for f in ["outside.txt", "sub/a.txt", "sub/Cargo.lock"] {
        assert!(files.contains(&f.to_string()) && !t.join(f).exists(), "{f}: {files:?}");
    }
    assert!(!fs::read_to_string(log_file(r, "log1.2")).unwrap().contains("mine.txt"));
    clean_audit_except_pending(r);

    // Code that is already gone: nothing to commit, and nothing else gets committed instead.
    fs::write(r.join("b.txt"), "b").unwrap();
    trace(r, &["log", "b"]);
    fill(r, "log2.1");
    assert_eq!(trace(r, &["commit", "log2.1", "--only", "b.txt"]).0, 0);
    fs::remove_file(r.join("b.txt")).unwrap();
    commit_only_raw(r, "b.txt");
    let head = git(r, &["rev-parse", "HEAD"]);
    let (code, _, err) = trace(r, &["rollback", "log2.1", "--yes"]);
    assert_ne!(code, 0, "{err}");
    assert_eq!(git(r, &["rev-parse", "HEAD"]), head);
    assert_eq!(git(t, &["status", "--porcelain"]), "?? sub/mine.txt\n");
}

fn commit_only_raw(r: &Path, f: &str) {
    git(r, &["-c", "user.name=T", "-c", "user.email=t@example.invalid", "commit", "-qm", "raw", "--", f]);
}
