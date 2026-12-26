//! Uncommitted changes under the trace root, as `files` entries.

use crate::main_md;
use crate::util::{git, git_stdin};
use std::path::Path;

/// Trace's settings: the only file under `trace/` that logs list, whatever `ignore` says.
pub const CONFIG: &str = "trace/config";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub status: char, // A, M or D
    pub path: String,
    pub sha: String, // 12 hex of the git blob, or "-" for deletions
}

impl Change {
    pub fn entry(&self) -> String {
        format!("{} {} {}", self.status, self.path, self.sha)
    }
}

/// Changes relative to HEAD with their content hashes.
pub fn current(root: &Path, ignore: &[&str]) -> Result<Vec<Change>, String> {
    hash(root, list(root, ignore)?)
}

/// (status, path) of everything that differs from HEAD (staged, unstaged and untracked),
/// minus ignored paths and Trace's own `trace/` folder. Reads no file contents.
/// An error means "unknown": callers must report it, never treat it as "no changes".
pub fn list(root: &Path, ignore: &[&str]) -> Result<Vec<(char, String)>, String> {
    let out = git(root, &["status", "--porcelain=v1", "-z", "--untracked-files=all", "--", "."])?;
    let prefix = crate::util::repo_info(root).prefix;
    let mut raw: Vec<(char, String)> = Vec::new();
    let mut parts = out.split('\0');
    while let Some(entry) = parts.next() {
        if entry.len() < 4 {
            continue;
        }
        let xy = &entry[..2];
        let path = entry[3..].strip_prefix(prefix.as_str()).unwrap_or(&entry[3..]).to_string();
        if xy.starts_with('R') || xy.starts_with('C') {
            let orig = parts.next().unwrap_or("");
            if xy.starts_with('R') {
                raw.push(('D', orig.strip_prefix(prefix.as_str()).unwrap_or(orig).to_string()));
            }
            raw.push(('A', path));
            continue;
        }
        let exists = root.join(&path).exists();
        let added = xy == "??" || xy.starts_with('A');
        let status = match (exists, added) {
            (false, true) => continue, // added then deleted: no net change
            (false, false) => 'D',
            (true, true) => 'A',
            (true, false) => 'M',
        };
        raw.push((status, path));
    }
    // Nested repos, worktrees and submodules appear as directories and cannot be hashed;
    // they are separate histories, not files of this change.
    raw.retain(|(_, p)| !p.ends_with('/') && !root.join(p).is_dir());
    // Trace's own records are never listed; an edit to its settings is a change like any other
    // (the file first appearing is just setup).
    // MAIN.md counts when its hand-written part changed: Trace rewrites the rest itself.
    raw.retain(|(s, p)| match p.as_str() {
        CONFIG => *s != 'A',
        main_md::PATH => *s == 'M' && main_md::notes_changed(root),
        _ => !p.starts_with("trace/") && !ignored(p, ignore),
    });
    raw.sort_by(|a, b| a.1.cmp(&b.1));
    raw.dedup_by(|a, b| a.1 == b.1);
    Ok(raw)
}

/// Add each file's git blob hash.
pub fn hash(root: &Path, files: Vec<(char, String)>) -> Result<Vec<Change>, String> {
    let info = crate::util::repo_info(root);
    let present: Vec<&str> = files.iter().filter(|(s, _)| *s != 'D').map(|(_, p)| p.as_str()).collect();
    let mut hashes = Vec::new();
    if !present.is_empty() {
        // `--stdin-paths` reads paths relative to the top of the repository, one per line,
        // C-quoted when they start with a quote or hold a newline.
        let mut input = String::new();
        for p in &present {
            let full = format!("{}{p}", info.prefix);
            if full.starts_with('"') || full.contains('\n') {
                let q = full.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n");
                input.push_str(&format!("\"{q}\"\n"));
            } else {
                input.push_str(&full);
                input.push('\n');
            }
        }
        let out = git_stdin(&info.toplevel, &["hash-object", "--stdin-paths"], input)?;
        hashes = out.lines().map(|h| h[..12.min(h.len())].to_string()).collect();
        if hashes.len() != present.len() {
            return Err(format!("git hashed {} of {} files", hashes.len(), present.len()));
        }
    }
    let mut hashes = hashes.into_iter();
    let changes = files
        .into_iter()
        .map(|(status, path)| {
            let sha = if status == 'D' { "-".into() } else { hashes.next().unwrap_or_default() };
            Change { status, path, sha }
        })
        .collect();
    without_untouched(root, &info.prefix, changes)
}

/// Drop files Git calls modified although their content is what HEAD has (only line endings
/// or timestamps differ): the commit will not contain them, so a log must not claim them.
fn without_untouched(root: &Path, prefix: &str, mut changes: Vec<Change>) -> Result<Vec<Change>, String> {
    let asked: Vec<&Change> = changes.iter().filter(|c| c.status == 'M' && !c.path.contains('\n')).collect();
    if asked.is_empty() {
        return Ok(changes);
    }
    let input = asked.iter().map(|c| format!("HEAD:{prefix}{}\n", c.path)).collect();
    let out = git_stdin(root, &["cat-file", "--batch-check=%(objectname)"], input)?;
    let same: Vec<String> =
        asked.iter().zip(out.lines()).filter(|(c, head)| head.starts_with(&c.sha)).map(|(c, _)| c.path.clone()).collect();
    if !same.is_empty() {
        // Equal content with a new file mode is still a change.
        let modes = git(root, &["-c", "core.quotepath=off", "diff", "HEAD", "--summary", "--", "."])?;
        let mode_changed = |p: &str| modes.lines().any(|l| l.starts_with(" mode change") && l.ends_with(&format!(" {prefix}{p}")));
        changes.retain(|c| c.status != 'M' || !same.contains(&c.path) || mode_changed(&c.path));
    }
    Ok(changes)
}

/// `dir/` matches that folder anywhere; `*` patterns match the file name or full path;
/// anything else matches the exact path or file name.
pub fn ignored(path: &str, patterns: &[&str]) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    patterns.iter().map(|p| p.trim()).filter(|p| !p.is_empty()).any(|p| {
        if let Some(dir) = p.strip_suffix('/') {
            path.starts_with(&format!("{dir}/")) || path.contains(&format!("/{dir}/"))
        } else if p.contains('*') {
            wild(p.as_bytes(), name.as_bytes()) || wild(p.as_bytes(), path.as_bytes())
        } else {
            path == p || name == p
        }
    })
}

fn wild(p: &[u8], s: &[u8]) -> bool {
    match (p.first(), s.first()) {
        (None, None) => true,
        (Some(b'*'), _) => wild(&p[1..], s) || (!s.is_empty() && wild(p, &s[1..])),
        (Some(a), Some(b)) if a == b => wild(&p[1..], &s[1..]),
        _ => false,
    }
}

/// Short HEAD hash, or `-` before the first commit.
pub fn head(root: &Path) -> String {
    git(root, &["rev-parse", "--short=12", "HEAD"])
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|_| "-".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignore_patterns() {
        let pats = ["target/", "*.lock", "MAIN.md"];
        assert!(ignored("target/debug/x", &pats));
        assert!(ignored("sub/target/x", &pats));
        assert!(ignored("Cargo.lock", &pats));
        assert!(ignored("a/b/yarn.lock", &pats));
        assert!(ignored("MAIN.md", &pats));
        assert!(!ignored("src/target.rs", &pats));
        assert!(!ignored("lock.rs", &pats));
    }

    #[test]
    fn hashes_more_paths_than_one_command_line_holds() {
        let dir = tempfile::tempdir().unwrap();
        git(dir.path(), &["init", "-q"]).unwrap();
        let long = "x".repeat(90);
        for i in 0..500 {
            std::fs::write(dir.path().join(format!("{i:03}{long}.txt")), format!("{i}")).unwrap();
        }
        let c = current(dir.path(), &[]).unwrap();
        assert_eq!(c.len(), 500);
        let last = git(dir.path(), &["hash-object", "--", &c[499].path]).unwrap();
        assert_eq!(c[499].sha, last.trim()[..12]);
    }
}
