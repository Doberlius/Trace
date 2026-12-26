//! Every commit Trace makes goes through here: subject, `Trace-Log:` trailer,
//! extra trailers (config `commit.trailer` + `--trailer`), and undo on failure.

use crate::changes;
use crate::config::Config;
use crate::util::{git, git_index, git_stdin};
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
            .and_then(|_| git(root, &commit_args(&message(c), &trailer_block))),
        Some(paths) => {
            // `git add` rejects a path that is already gone; `git commit` records it as deleted.
            let present: Vec<&String> = paths.iter().filter(|p| root.join(p).symlink_metadata().is_ok()).collect();
            let message = message(c);
            let mut commit = commit_args(&message, &trailer_block);
            commit.insert(0, LITERAL);
            commit.extend(FROM_STDIN);
            git_stdin(root, &[LITERAL, "add", FROM_STDIN[0], FROM_STDIN[1]], nul_list(&present))
                .and_then(|_| git_stdin(root, &commit, nul_list(paths)))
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
            let mut undo = if changes::head(root) == "-" {
                vec![LITERAL, "rm", "-r", "-q", "--cached", "--ignore-unmatch"]
            } else {
                vec![LITERAL, "restore", "--staged"]
            };
            undo.extend(FROM_STDIN);
            let _ = git_stdin(root, &undo, c.paths.as_ref().map_or(".".to_string(), |p| nul_list(p)));
            Err(e)
        }
    }
}

/// Commit from `index`, a prepared copy of HEAD's index, after adding `c.paths` whole.
/// `prepared` are the paths already in it. The checkout's files are not touched, and its own
/// index only learns about the committed paths. On failure nothing has changed.
pub fn run_from(root: &Path, c: &Commit, index: &Path, prepared: &[String]) -> Result<String, String> {
    let mut trailer_lines: Vec<String> = c.log_id.map(|id| format!("Trace-Log: {id}")).into_iter().collect();
    trailer_lines.extend(c.trailers.iter().cloned());
    let paths = c.paths.as_deref().unwrap_or_default();
    git_index(root, &[LITERAL, "add", "-A", FROM_STDIN[0], FROM_STDIN[1]], nul_list(paths), Some(index))?;
    git_index(root, &commit_args(&message(c), &trailer_lines.join("\n")), String::new(), Some(index))?;
    let all = [paths, prepared].concat();
    if let Err(e) = git_stdin(root, &[LITERAL, "reset", "-q", FROM_STDIN[0], FROM_STDIN[1]], nul_list(&all)) {
        eprintln!("trace: committed, but Git's staging area is out of date (run `git reset`): {e}");
    }
    Ok(changes::head(root))
}

/// Paths are exact names, so `[id].tsx` is never read as a pattern.
const LITERAL: &str = "--literal-pathspecs";
const FROM_STDIN: [&str; 2] = ["--pathspec-from-file=-", "--pathspec-file-nul"];

fn nul_list<S: AsRef<str>>(paths: &[S]) -> String {
    paths.iter().map(|p| format!("{}\0", p.as_ref())).collect()
}

fn message(c: &Commit) -> String {
    match &c.body {
        Some(b) => format!("{}\n\n{b}", c.subject),
        None => c.subject.clone(),
    }
}

fn commit_args<'a>(subject: &'a str, trailers: &'a str) -> Vec<&'a str> {
    let mut v = vec!["commit", "-q", "-m", subject];
    if !trailers.is_empty() {
        v.extend(["-m", trailers]);
    }
    v
}
