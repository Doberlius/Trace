//! `trace rollback <id>`: undo a logged change's code with `git revert`, recorded as a
//! new log that supersedes it. History is never rewritten: the original log, its
//! evidence and its events stay; it just becomes ROLLED_BACK.
//! Requires approval: an interactive "y", or `--yes` (which agents must only pass
//! after a human approved).

use crate::cmd_log::{self, usage_err, Extra};
use crate::gitlog;
use crate::logfile;
use crate::model::Project;
use crate::util::{git, json_str};
use std::collections::BTreeSet;
use std::fs;
use std::io::{BufRead, IsTerminal, Write};
use std::path::Path;

pub struct RollbackArgs<'a> {
    pub id: &'a str,
    pub yes: bool,
    pub trailers: &'a [String],
}

struct Plan {
    commit: String,
    files: Vec<String>,
    later: Vec<String>,
    dependents: Vec<String>,
    /// Files outside Git that changed with this log; a revert cannot bring them back.
    assets: Vec<String>,
}

fn is_code(path: &str) -> bool {
    !path.starts_with("trace/") && path != "MAIN.md"
}

fn plan(root: &Path, p: &Project, id: &str) -> Result<Plan, String> {
    let log = p.find(id).ok_or_else(|| format!("no log `{id}`"))?;
    if p.seal(id).is_none() {
        return Err(format!("{id} is a draft; delete the file instead"));
    }
    if p.status(id) == "ROLLED_BACK" {
        return Err(format!("{id} is already rolled back"));
    }
    if let Some(d) = p.drafts().first() {
        return Err(format!("draft {} is open; it has to be committed (or deleted by its author) first", d.describe()));
    }
    let dirty = git(root, &["status", "--porcelain", "--untracked-files=no"])?;
    if !dirty.trim().is_empty() {
        return Err("uncommitted changes present; commit or stash them first".into());
    }
    let commits = gitlog::commits(root, None)?;
    let sealing = commits
        .iter()
        .find(|c| c.changes.iter().any(|ch| ch.status == 'A' && ch.path == log.rel))
        .ok_or_else(|| format!("no commit adds {}", log.rel))?;
    let files: Vec<String> = sealing
        .changes
        .iter()
        .filter(|ch| is_code(&ch.path))
        .map(|ch| format!("{} {}", ch.status, ch.path))
        .collect();
    if files.is_empty() {
        return Err(format!("{id} changed no code; nothing to roll back"));
    }
    let paths: BTreeSet<String> = log.file_paths().into_iter().filter(|f| is_code(f)).collect();
    let pos = p.seal_pos(id).unwrap_or(0);
    let later = p
        .sealed_newest_first()
        .into_iter()
        .filter(|l| p.seal_pos(&l.id).unwrap_or(0) > pos && p.status(&l.id) != "ROLLED_BACK")
        .filter(|l| l.file_paths().iter().any(|f| paths.contains(f)))
        .map(|l| format!("{} {}", l.id, p.status(&l.id)))
        .collect();
    let dependents = p
        .logs
        .iter()
        .filter(|l| logfile::ids(l.get("depends").unwrap_or("")).iter().any(|d| d == id))
        .map(|l| format!("{} {}", l.id, p.status(&l.id)))
        .collect();
    let assets = crate::assets::changed_in(root, &sealing.hash);
    Ok(Plan { commit: sealing.hash.clone(), files, later, dependents, assets })
}

fn print_plan(id: &str, title: &str, approval: Option<&str>, next_id: &str, pl: &Plan) {
    println!("rollback {id}: {title}");
    if let Some(words) = approval {
        println!("  approved by a person: {words}");
    }
    println!("  reverts commit {} ({} file(s)): {}", &pl.commit[..12], pl.files.len(), pl.files.join(", "));
    if !pl.later.is_empty() {
        println!("  later logs on these files: {} (may conflict; roll back newest first)", pl.later.join(", "));
    }
    if !pl.dependents.is_empty() {
        println!("  depend on it: {}", pl.dependents.join(", "));
    }
    if !pl.assets.is_empty() {
        let shown = pl.assets.iter().take(8).cloned().collect::<Vec<_>>().join(", ");
        let more = if pl.assets.len() > 8 { format!(" +{} more", pl.assets.len() - 8) } else { String::new() };
        println!("  NOT restored (outside Git, changed with {id}): {shown}{more}");
    }
    println!("  records: new log {next_id} supersedes {id}; {id} becomes ROLLED_BACK; nothing is deleted");
}

fn confirm() -> Result<bool, String> {
    if !std::io::stdin().is_terminal() {
        return Err("approval required: show this plan to a human, then re-run with --yes".into());
    }
    eprint!("Proceed? [y/N] ");
    let _ = std::io::stderr().flush();
    let mut answer = String::new();
    std::io::stdin().lock().read_line(&mut answer).map_err(|e| e.to_string())?;
    Ok(matches!(answer.trim(), "y" | "Y" | "yes"))
}

pub fn run(root: &Path, a: &RollbackArgs, json: bool) -> i32 {
    let p = Project::load(root);
    let pl = match plan(root, &p, a.id) {
        Ok(pl) => pl,
        Err(e) => return usage_err("rollback", e),
    };
    let log = p.find(a.id).expect("checked in plan");
    let thread = log.thread;
    let next_id = match crate::ids::peek(root, &p, Some(thread)) {
        Ok((t, n)) => format!("log{t}.{n}"),
        Err(_) => format!("log{thread}.{}", p.max_step(thread).unwrap_or(0) + 1),
    };

    if json && !a.yes {
        let arr = |v: &[String]| v.iter().map(|x| json_str(x)).collect::<Vec<_>>().join(",");
        println!(
            "{{\"ok\":false,\"approval_required\":true,\"id\":{},\"commit\":{},\"files\":[{}],\"later\":[{}],\"dependents\":[{}],\"not_restored\":[{}],\"new_log\":{}}}",
            json_str(a.id),
            json_str(&pl.commit),
            arr(&pl.files),
            arr(&pl.later),
            arr(&pl.dependents),
            arr(&pl.assets),
            json_str(&next_id)
        );
        return 2;
    }
    if !json {
        print_plan(a.id, log.title(), p.approval(a.id), &next_id, &pl);
    }
    if !a.yes {
        match confirm() {
            Ok(true) => {}
            Ok(false) => {
                eprintln!("cancelled; nothing changed");
                return 2;
            }
            Err(e) => return usage_err("rollback", e),
        }
    }

    // 1. Revert the code only; Trace's own records stay as they are. Conflicts in
    //    trace/ or MAIN.md are expected (they moved on) and resolved by keeping HEAD.
    if let Err(e) = git(root, &["revert", "--no-commit", &pl.commit]) {
        let conflicts = git(root, &["diff", "--name-only", "--diff-filter=U"]).unwrap_or_default();
        let code_conflicts: Vec<&str> = conflicts.lines().filter(|f| is_code(f)).collect();
        if !code_conflicts.is_empty() || conflicts.trim().is_empty() {
            let _ = git(root, &["revert", "--abort"]);
            eprintln!("trace rollback: git revert conflicted, aborted; nothing changed");
            if !code_conflicts.is_empty() {
                eprintln!("  conflicting files: {}", code_conflicts.join(", "));
            }
            if !pl.later.is_empty() {
                eprintln!("  roll back the later logs first: {}", pl.later.join(", "));
            } else {
                eprintln!("  detail: {}", e.lines().next().unwrap_or(""));
            }
            return 1;
        }
    }
    let mut keep = vec!["trace"];
    if git(root, &["ls-files", "--", "MAIN.md"]).is_ok_and(|o| !o.trim().is_empty()) {
        keep.push("MAIN.md");
    }
    let mut restore = vec!["checkout", "HEAD", "--"];
    restore.extend(&keep);
    if let Err(e) = git(root, &restore) {
        let _ = git(root, &["revert", "--abort"]);
        return usage_err("rollback", format!("could not keep trace records: {e}"));
    }

    // Only what the revert changed gets committed; untracked files in the tree stay out of it.
    let (only, also) = match reverted(root) {
        Ok((only, _)) if only.is_empty() => {
            let _ = git(root, &["revert", "--abort"]);
            return usage_err("rollback", format!("the code of {} is already gone; nothing changed", a.id));
        }
        Ok(r) => r,
        Err(e) => {
            let _ = git(root, &["revert", "--abort"]);
            return usage_err("rollback", format!("could not read the reverted files: {e}"));
        }
    };

    // 2. Describe the revert as a new log that supersedes the original.
    let title = format!("Rollback {}: {}", a.id, log.title());
    let created = cmd_log::draft(root, &title, Some(&format!("log{thread}")), None, &[]);
    let (new_id, rel) = match created {
        Ok((id, rel, _)) => (id, rel),
        Err(e) => {
            let _ = git(root, &["revert", "--abort"]);
            return usage_err("rollback", format!("could not draft the rollback log: {e}"));
        }
    };
    let path = root.join(&rel);
    let short = &pl.commit[..12];
    let text = fs::read_to_string(&path).unwrap_or_default();
    let head = text.split("## Why").next().unwrap_or("").to_string();
    let risk = if pl.later.is_empty() && pl.dependents.is_empty() {
        "No later or dependent logs.".to_string()
    } else {
        format!("Check later/dependent logs: {}", [pl.later.clone(), pl.dependents.clone()].concat().join(", "))
    };
    let body = format!(
        "## Why\nRoll back {id} (\"{title}\"), approved through `trace rollback`.\n\
## What\n- Reverts the code of commit {short} ({n} file(s)); {id}'s log, evidence and events are kept.\n\
## Risk\n{risk} Verify with `trace verify {new_id}`.\n",
        id = a.id,
        title = log.title(),
        n = pl.files.len(),
    );
    let mut doc = logfile::set_field(&(head + &body), "depends", "[]");
    // The new body dropped the drafted file list; commit checks the reverted files against it.
    let fields = logfile::frontmatter(&text).unwrap_or_default();
    let files = fields.iter().find(|(k, _)| k == "files").map(|(_, v)| logfile::list(v)).unwrap_or_default();
    doc = logfile::set_files(&doc, &files);
    doc = logfile::set_field(&doc, "supersedes", &format!("[{}]", a.id));
    if let Err(e) = fs::write(&path, doc) {
        cleanup(root, &path);
        return usage_err("rollback", e.to_string());
    }

    // 3. Seal + commit, with the rollback event in the same commit.
    let extra = Extra {
        id: Some(new_id.clone()),
        patch: None,
        events: vec![("rollback".into(), a.id.to_string(), format!("by={new_id} commit={short}"))],
        body: Some(format!("This reverts commit {}.", pl.commit)),
        only: only.into_iter().map(Ok).collect(),
        also,
    };
    let code = cmd_log::commit_with(root, a.trailers, &extra, json);
    if code != 0 {
        cleanup(root, &path);
        eprintln!("trace rollback: nothing changed");
        return code;
    }
    if !json {
        println!("{} is now ROLLED_BACK (superseded by {new_id})", a.id);
    }
    0
}

/// Files staged by the revert: root-relative ones, and those elsewhere in the repository
/// (as `../` paths) when the project is a subfolder of it.
fn reverted(root: &Path) -> Result<(Vec<String>, Vec<String>), String> {
    let out = git(root, &["diff", "--cached", "--name-only", "--no-renames", "--no-relative", "-z", "HEAD"])?;
    let prefix = crate::util::repo_info(root).prefix;
    let up = "../".repeat(prefix.matches('/').count());
    let (mut inside, mut outside) = (Vec::new(), Vec::new());
    for path in out.split('\0').filter(|p| !p.is_empty()) {
        match path.strip_prefix(prefix.as_str()) {
            Some(p) => inside.push(p.to_string()),
            None => outside.push(format!("{up}{path}")),
        }
    }
    Ok((inside, outside))
}

/// Undo a half-done rollback: abort the revert and remove the draft log.
fn cleanup(root: &Path, draft: &Path) {
    let _ = git(root, &["revert", "--abort"]);
    let _ = fs::remove_file(draft);
    if let Some(dir) = draft.parent() {
        let _ = fs::remove_dir(dir); // only succeeds when empty
    }
}
