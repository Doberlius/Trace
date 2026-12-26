//! Fixes for the limits listed in snapshot s002.

use std::fs;
use std::path::Path;
use std::process::Command;

mod common;
use common::{commit_raw, committed_project, fill, git, sealed_change, trace};

fn sha16(bytes: &[u8]) -> String {
    trace::util::sha16(bytes)
}

#[test]
fn paths_with_comma_space_round_trip() {
    let p = committed_project(&["echo ok"], "");
    let r = p.path();
    fs::write(r.join("notes, final.txt"), "x").unwrap();
    fs::write(r.join("plain.txt"), "y").unwrap();
    let (code, _, err) = trace(r, &["log", "odd names"]);
    assert_eq!(code, 0, "{err}");
    let text = fs::read_to_string(r.join("trace/logs/log1/log1.1.md")).unwrap();
    assert!(text.contains("\n- A notes, final.txt "), "one entry per line: {text}");
    fill(r, "log1.1");
    assert_eq!(trace(r, &["commit"]).0, 0);
    let (code, out, _) = trace(r, &["audit", "--full"]);
    assert_eq!(code, 0, "{out}");
    assert!(!out.contains("ERROR"), "{out}");
    let (_, hist, _) = trace(r, &["history", "--file", "notes, final.txt"]);
    assert!(hist.contains("log1.1"), "{hist}");
}

#[test]
fn fresh_clone_sets_up_merge_driver_on_first_log() {
    let p = committed_project(&[], "");
    let clone = tempfile::tempdir().unwrap();
    let dest = clone.path().join("c");
    git(clone.path(), &["clone", "-q", p.path().to_str().unwrap(), dest.to_str().unwrap()]);
    fs::write(dest.join("a.txt"), "x").unwrap();
    assert_eq!(trace(&dest, &["log", "first in clone"]).0, 0);
    let driver = git(&dest, &["config", "merge.trace-main.driver"]);
    assert!(driver.contains("merge-main %O %A %B; else trace merge-main %O %A %B; fi"), "{driver}");
}

#[test]
fn moved_binary_falls_back_to_trace_on_path() {
    let p = committed_project(&[], "");
    let r = p.path();
    let main = git(r, &["branch", "--show-current"]).trim().to_string();
    git(
        r,
        &[
            "config",
            "merge.trace-main.driver",
            r#"if [ -x "C:/moved/away/trace.exe" ]; then "C:/moved/away/trace.exe" merge-main %O %A %B; else trace merge-main %O %A %B; fi"#,
        ],
    );
    git(r, &["checkout", "-qb", "side"]);
    sealed_change(r, "s.txt", &[]);
    git(r, &["checkout", "-q", &main]);
    sealed_change(r, "m.txt", &[]);
    // PATH holds this build as `trace`.
    let bin_dir = Path::new(env!("CARGO_BIN_EXE_trace")).parent().unwrap().to_path_buf();
    let path = format!("{}{}{}", bin_dir.display(), if cfg!(windows) { ";" } else { ":" }, std::env::var("PATH").unwrap());
    let out = Command::new("git")
        .args(["-c", "user.name=T", "-c", "user.email=t@example.invalid", "merge", "--no-edit", "side"])
        .current_dir(r)
        .env("PATH", path)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
}

#[test]
fn deleted_draft_ids_are_reclaimed_once_stale() {
    let p = committed_project(&[], "");
    let r = p.path();
    fs::write(r.join("a.txt"), "x").unwrap();
    trace(r, &["log", "abandoned"]);
    fs::remove_dir_all(r.join("trace/logs/log1")).unwrap();
    // A fresh reservation is respected (its `trace log` may still be writing the draft).
    let (_, out, _) = trace(r, &["log", "second try"]);
    assert!(out.contains("drafted log2.1"), "{out}");
    fs::remove_dir_all(r.join("trace/logs/log2")).unwrap();
    // Age both reservations: point them at a commit, as an old-style (timeless) reservation.
    for id in ["log1.1", "log2.1"] {
        git(r, &["update-ref", &format!("refs/trace/ids/{id}"), "HEAD"]);
    }
    let (_, out, _) = trace(r, &["log", "third try"]);
    assert!(out.contains("drafted log1.1"), "stale ids reused: {out}");
    assert!(git(r, &["for-each-ref", "refs/trace/ids/log2.1"]).is_empty(), "stale ref removed");
}

/// Test command that fails while `broken.txt` exists.
fn guard_cmd() -> &'static str {
    if cfg!(windows) {
        "if exist broken.txt (exit 1) else (exit 0)"
    } else {
        "test ! -f broken.txt"
    }
}

#[test]
fn rerun_catches_a_fabricated_pass() {
    let p = committed_project(&[guard_cmd()], "");
    let r = p.path();
    let id = sealed_change(r, "broken.txt", &[]); // tests really fail now
    let head = git(r, &["rev-parse", "HEAD"]).trim().to_string();

    // Forge a passing run: evidence file + matching hashes + valid chain, committed by hand.
    let ev = format!("# trace evidence for {id}\nall green\n");
    let rel = format!("trace/evidence/{id}-1.txt");
    fs::write(r.join(&rel), &ev).unwrap();
    let events = r.join("trace/events.tsv");
    let text = fs::read_to_string(&events).unwrap();
    let prev = text.lines().last().unwrap().split('\t').next().unwrap().to_string();
    let sha = sha16(ev.as_bytes());
    let data = format!("TESTED evidence={rel} sha={sha} full={sha} cmds=1 failed=0 ms=1 head={} dirty=no", &head[..12]);
    let line = trace::events::format_line(&prev, "2026-01-01T00:00:00Z", "status", &id, &data);
    fs::write(&events, text + &line + "\n").unwrap();
    trace(r, &["audit", "--fix-main"]);
    commit_raw(r, &format!("{id}: verify TESTED"));
    let (code, out, _) = trace(r, &["audit"]);
    assert_eq!(code, 0, "hashes alone cannot see the lie: {out}");

    let (code, out, _) = trace(r, &["audit", "--rerun", &id]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("evidence-unreproducible") && out.contains("stored TESTED"), "{out}");
    assert_eq!(git(r, &["status", "--porcelain"]), "", "rerun writes nothing");
    assert!(git(r, &["worktree", "list"]).lines().count() == 1, "temp worktree removed");
}

#[test]
fn rerun_agrees_with_an_honest_result() {
    let p = committed_project(&[guard_cmd()], "");
    let r = p.path();
    let id = sealed_change(r, "broken.txt", &[]);
    assert_eq!(trace(r, &["verify"]).0, 1, "honestly FAILED");
    let (code, out, _) = trace(r, &["audit", "--rerun", &id]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("stored FAILED, now FAILED"), "{out}");
}

#[test]
fn closed_stdout_pipe_exits_quietly() {
    let p = committed_project(&[], "");
    let mut child = Command::new(env!("CARGO_BIN_EXE_trace"))
        .args(["status"]) // prints several lines with println!; `--help` goes through clap instead
        .current_dir(p.path())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    drop(child.stdout.take()); // reader goes away before trace prints
    let out = child.wait_with_output().unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!err.contains("panicked"), "{err}");
}
