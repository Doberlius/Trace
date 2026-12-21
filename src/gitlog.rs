//! Read git history in a single call per question, so audits stay fast on long histories.

use crate::util::git;
use std::path::Path;

#[derive(Debug, Clone)]
pub struct GitChange {
    pub status: char,
    pub path: String,
    /// New blob hash (12 hex), or "-" for deletions.
    pub sha: String,
}

#[derive(Debug, Clone)]
pub struct GitCommit {
    pub hash: String,
    pub subject: String,
    pub trace_log: Option<String>,
    pub changes: Vec<GitChange>,
}

fn prefix(root: &Path) -> String {
    git(root, &["rev-parse", "--show-prefix"]).map(|s| s.trim().to_string()).unwrap_or_default()
}

/// Commits touching the trace root, oldest first. `range` defaults to `HEAD`.
pub fn commits(root: &Path, range: Option<&str>) -> Result<Vec<GitCommit>, String> {
    let fmt = "--format=%x01%H%x02%s%x02%(trailers:key=Trace-Log,valueonly=true,separator=%x2C)";
    let range = range.unwrap_or("HEAD");
    let out = git(
        root,
        &["-c", "core.quotepath=off", "log", "--no-renames", "--raw", "--no-abbrev", fmt, range, "--", "."],
    )?;
    let prefix = prefix(root);
    let mut commits = Vec::new();
    for chunk in out.split('\u{1}').filter(|c| !c.trim().is_empty()) {
        let mut lines = chunk.lines();
        let header = lines.next().unwrap_or("");
        let mut h = header.splitn(3, '\u{2}');
        let hash = h.next().unwrap_or("").to_string();
        let subject = h.next().unwrap_or("").to_string();
        let trace_log = h.next().map(str::trim).filter(|s| !s.is_empty()).map(String::from);
        let changes = lines
            .filter_map(|l| {
                let (meta, path) = l.strip_prefix(':')?.split_once('\t')?;
                let parts: Vec<&str> = meta.split(' ').collect();
                let status = parts.get(4)?.chars().next()?;
                let new = parts.get(3)?;
                let sha = if status == 'D' { "-".to_string() } else { new[..12.min(new.len())].to_string() };
                let path = path.strip_prefix(prefix.as_str()).unwrap_or(path).to_string();
                Some(GitChange { status, path, sha })
            })
            .collect();
        commits.push(GitCommit { hash, subject, trace_log, changes });
    }
    commits.reverse();
    Ok(commits)
}

/// Lines removed from `rel` by any commit in `range` (or by the working tree when `range` is None):
/// (commit or "working tree", removed line). Append-only files must have none.
pub fn removed_lines(root: &Path, range: Option<&str>, rel: &str) -> Result<Vec<(String, String)>, String> {
    let out = match range {
        Some(r) => git(root, &["log", "-p", "--no-renames", "--format=%x01%H", r, "--", rel])?,
        None => git(root, &["diff", "HEAD", "--", rel])?,
    };
    let mut commit = "working tree".to_string();
    let mut removed = Vec::new();
    for line in out.lines() {
        if let Some(h) = line.strip_prefix('\u{1}') {
            commit = h[..12.min(h.len())].to_string();
        } else if line.starts_with('-') && !line.starts_with("---") {
            removed.push((commit.clone(), line[1..].to_string()));
        }
    }
    Ok(removed)
}

/// All commit hashes reachable from HEAD.
pub fn all_hashes(root: &Path) -> Vec<String> {
    git(root, &["rev-list", "HEAD"]).map(|o| o.lines().map(String::from).collect()).unwrap_or_default()
}

pub fn is_ancestor(root: &Path, commit: &str) -> bool {
    git(root, &["merge-base", "--is-ancestor", commit, "HEAD"]).is_ok()
}
