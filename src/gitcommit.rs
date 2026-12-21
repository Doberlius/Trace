//! Every commit Trace makes goes through here: subject, `Trace-Log:` trailer,
//! extra trailers (config `commit.trailer` + `--trailer`), and undo on failure.

use crate::changes;
use crate::config::Config;
use crate::util::git;
use std::path::Path;

pub struct Commit<'a> {
    pub subject: String,
    pub log_id: &'a str,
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
    let mut trailer_block = format!("Trace-Log: {}", c.log_id);
    for t in &c.trailers {
        trailer_block.push('\n');
        trailer_block.push_str(t);
    }
    let result = match &c.paths {
        None => git(root, &["add", "-A", "--", "."])
            .and_then(|_| git(root, &["commit", "-q", "-m", &c.subject, "-m", &trailer_block])),
        Some(paths) => {
            let mut add = vec!["add", "--"];
            add.extend(paths.iter().map(String::as_str));
            let mut commit = vec!["commit", "-q", "-m", &c.subject, "-m", &trailer_block, "--"];
            commit.extend(paths.iter().map(String::as_str));
            git(root, &add).and_then(|_| git(root, &commit))
        }
    };
    match result {
        Ok(_) => Ok(changes::head(root)),
        Err(e) => {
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
