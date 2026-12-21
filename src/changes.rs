//! Uncommitted changes under the trace root, as `files` entries.

use crate::util::git;
use std::path::Path;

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

/// Render as a frontmatter list value: `[M a.rs 0123..., D b.rs -]`.
pub fn render(changes: &[Change]) -> String {
    let items: Vec<String> = changes.iter().map(Change::entry).collect();
    crate::logfile::render_list(&items)
}

/// Changes relative to HEAD (staged, unstaged and untracked), minus ignored paths
/// and Trace's own `trace/` folder.
pub fn current(root: &Path, ignore: &[&str]) -> Result<Vec<Change>, String> {
    let out = git(root, &["status", "--porcelain=v1", "-z", "--untracked-files=all", "--", "."])?;
    let prefix = git(root, &["rev-parse", "--show-prefix"])?.trim().to_string();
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
    raw.retain(|(_, p)| !p.starts_with("trace/") && !ignored(p, ignore));
    raw.sort_by(|a, b| a.1.cmp(&b.1));
    raw.dedup_by(|a, b| a.1 == b.1);

    let present: Vec<&str> = raw.iter().filter(|(s, _)| *s != 'D').map(|(_, p)| p.as_str()).collect();
    let mut hashes = Vec::new();
    if !present.is_empty() {
        let mut args = vec!["hash-object", "--"];
        args.extend(present.iter());
        hashes = git(root, &args)?.lines().map(|h| h[..12.min(h.len())].to_string()).collect();
    }
    let mut hashes = hashes.into_iter();
    Ok(raw
        .into_iter()
        .map(|(status, path)| {
            let sha = if status == 'D' { "-".into() } else { hashes.next().unwrap_or_else(|| "-".into()) };
            Change { status, path, sha }
        })
        .collect())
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
}
