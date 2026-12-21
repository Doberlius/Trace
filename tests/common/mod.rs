//! Shared helpers for integration tests: run the real binary in temp git repos.
#![allow(dead_code)]

use std::path::Path;
use std::process::Command;
use tempfile::TempDir;

/// Run `trace` in `dir` with a fixed git identity. Returns (exit code, stdout, stderr).
pub fn trace(dir: &Path, args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_trace"))
        .args(args)
        .current_dir(dir)
        .env("GIT_AUTHOR_NAME", "Test")
        .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
        .output()
        .expect("run trace");
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

pub fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git").args(args).current_dir(dir).output().expect("run git");
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// A fresh `trace init`-ed project.
pub fn project() -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    let (code, _, err) = trace(dir.path(), &["init"]);
    assert_eq!(code, 0, "init failed: {err}");
    dir
}

/// Initialized project with given test commands and extra config, init files committed.
pub fn committed_project(tests: &[&str], extra_config: &str) -> TempDir {
    let p = project();
    let r = p.path();
    let cfg_path = r.join("trace/config");
    let tests: String = tests.iter().map(|t| format!("test = {t}\n")).collect();
    let cfg = std::fs::read_to_string(&cfg_path).unwrap().replace("# test = <your test command>\n", &tests);
    std::fs::write(cfg_path, cfg + extra_config).unwrap();
    git(r, &["add", "-A"]);
    commit_raw(r, "init");
    p
}

/// Plain `git commit -a`-style commit of everything, bypassing Trace.
pub fn commit_raw(r: &Path, msg: &str) {
    git(r, &["add", "-A"]);
    git(r, &["-c", "user.name=T", "-c", "user.email=t@example.invalid", "commit", "-qm", msg]);
}

pub fn log_file(r: &Path, id: &str) -> std::path::PathBuf {
    r.join("trace/logs").join(id.split('.').next().unwrap()).join(format!("{id}.md"))
}

/// Replace TODO placeholders in a draft like an agent would.
pub fn fill(r: &Path, id: &str) {
    let p = log_file(r, id);
    let text = std::fs::read_to_string(&p).unwrap().replace("TODO:", "Done:");
    std::fs::write(p, text).unwrap();
}

/// Write `file`, then log + fill + commit. Returns the new id.
pub fn sealed_change(r: &Path, file: &str, extra: &[&str]) -> String {
    std::fs::write(r.join(file), format!("{file} {}", std::fs::read_dir(r).unwrap().count())).unwrap();
    let mut args = vec!["log", "change"];
    args.extend_from_slice(extra);
    let (code, out, err) = trace(r, &args);
    assert_eq!(code, 0, "log: {err}");
    let id = out.split_whitespace().nth(1).unwrap().to_string();
    fill(r, &id);
    let (code, _, err) = trace(r, &["commit"]);
    assert_eq!(code, 0, "commit: {err}");
    id
}

/// The `next:` line of `trace status`.
pub fn next(r: &Path) -> String {
    let (_, out, _) = trace(r, &["status"]);
    out.lines().find_map(|l| l.strip_prefix("next: ")).unwrap_or("").to_string()
}

/// A git hook that always fails. Unix git skips hooks without the executable bit.
pub fn failing_hook(r: &Path, name: &str) {
    let path = r.join(".git/hooks").join(name);
    std::fs::write(&path, "#!/bin/sh\nexit 1\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}
