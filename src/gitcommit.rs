//! Every commit Trace makes goes through here: subject, `Trace-Log:` trailer,
//! extra trailers (config `commit.trailer` + `--trailer`), and undo on failure.

use crate::changes;
use crate::config::Config;
use crate::util::git;
use std::path::Path;

pub struct Commit<'a> {
    pub subject: String,
    /// Optional paragraph between subject and trailers.
    pub body: Option<String>,
    /// Adds a `Trace-Log:` trailer when set.
    pub log_id: Option<&'a str>,
    /// `None` = commit every change under the root; `Some` = only these paths.
    pub paths: Option<Vec<String>>,
    pub trailers: Vec<String>,
}

/// Config trailers first, then command-line ones; duplicates dropped.
pub fn trailers(cfg: &Config, extra: &[String]) -> Vec<String> {
    let mut out: Vec<String> = cfg.all("commit.trailer").into_iter().map(String::from).collect();
    for t in extra {
        if !out.contains(t) {
            out.push(t.clone());
        }
    }
    out.retain(|t| !t.trim().is_empty());
    out
}

/// Stage and commit. On failure the index is restored and the error returned;
/// the caller undoes its own file writes.
pub fn run(root: &Path, c: &Commit) -> Result<String, String> {
    // Snapshot the index so a failed commit leaves exactly what the user had staged.
    let saved_index = git(root, &["write-tree"]).map(|t| t.trim().to_string()).ok();
    let mut trailer_lines: Vec<String> = c.log_id.map(|id| format!("Trace-Log: {id}")).into_iter().collect();
    trailer_lines.extend(c.trailers.iter().cloned());
    let trailer_block = trailer_lines.join("\n");
    let result = match &c.paths {
        // Runtime files are never committed, even in repos whose .gitignore predates them
        // (naming an ignored file in a pathspec makes `git add` fail, so unstage afterwards).
        None => git(root, &["add", "-A", "--", "."])
            .and_then(|_| git(root, &["rm", "-q", "--cached", "--ignore-unmatch", "--", "trace/.lock", "trace/.pending"]))
            .and_then(|_| git(root, &commit_args(&message(c), &trailer_block, &[]))),
        Some(paths) => {
            let mut add = vec!["add", "--"];
            add.extend(paths.iter().map(String::as_str));
            let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
            git(root, &add).and_then(|_| git(root, &commit_args(&message(c), &trailer_block, &paths)))
        }
    };
    match result {
        Ok(_) => Ok(changes::head(root)),
        Err(e) => {
            if let Some(tree) = &saved_index {
                if git(root, &["read-tree", tree]).is_ok() {
                    return Err(e);
                }
            }
            let pathspec: Vec<&str> = match &c.paths {
                None => vec!["."],
                Some(p) => p.iter().map(String::as_str).collect(),
            };
            let mut undo = if changes::head(root) == "-" {
                vec!["rm", "-r", "-q", "--cached", "--ignore-unmatch", "--"]
            } else {
                vec!["restore", "--staged", "--"]
            };
            undo.extend(pathspec);
            let _ = git(root, &undo);
            Err(e)
        }
    }
}

fn message(c: &Commit) -> String {
    match &c.body {
        Some(b) => format!("{}\n\n{b}", c.subject),
        None => c.subject.clone(),
    }
}

fn commit_args<'a>(subject: &'a str, trailers: &'a str, paths: &[&'a str]) -> Vec<&'a str> {
    let mut v = vec!["commit", "-q", "-m", subject];
    if !trailers.is_empty() {
        v.extend(["-m", trailers]);
    }
    if !paths.is_empty() {
        v.push("--");
        v.extend_from_slice(paths);
    }
    v
}
