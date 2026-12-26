//! `trace handoff [task]`: a short briefing to paste into another agent's (or person's)
//! first message. Read-only: it records nothing and commits nothing.
//!
//! Log ids named in the task (e.g. "review log1.3") get their facts: status, commit, files,
//! evidence, links, and later logs that touched the same files. Without a task it hands
//! off the open draft, or continues after the latest log.

use crate::cmd_log::{load_config, usage_err};
use crate::model::{Log, Project};
use crate::util::{self, json_str};
use crate::{changes, events, logfile, main_md};
use std::path::Path;

const MAX_LOGS: usize = 5;
const MAX_FILES: usize = 8;

struct Focus<'a> {
    log: &'a Log,
    status: String,
    commit: Option<String>,
    files: Vec<String>,
    evidence: Option<String>,
    links: Vec<String>,
    later: Vec<String>,
}

pub fn run(root: &Path, task: &[String], json: bool) -> i32 {
    let cfg = match load_config(root) {
        Ok(c) => c,
        Err(e) => return usage_err("handoff", e),
    };
    let p = Project::load(root);
    let drafts = p.drafts();
    let draft = drafts.first().copied();
    let sealed = p.sealed_newest_first();
    let pending: Result<Vec<String>, String> =
        changes::list(root, &cfg.all("ignore")).map(|c| c.into_iter().map(|(_, path)| path).collect());

    let task_text = task.join(" ").trim().to_string();
    let (task_text, mut ids) = if task_text.is_empty() {
        match (draft, sealed.first()) {
            (Some(d), _) => (format!("Continue draft {}: {}", d.id, d.title()), vec![d.id.clone()]),
            (None, Some(l)) => (format!("Continue after {}: {}", l.id, l.title()), vec![l.id.clone()]),
            (None, None) => ("Start work on this project".to_string(), vec![]),
        }
    } else {
        (task_text.clone(), ids_in(&task_text))
    };
    ids.truncate(MAX_LOGS);
    let missing: Vec<String> = ids.iter().filter(|id| p.find(id).is_none()).cloned().collect();
    let focus: Vec<Focus> = ids.iter().filter_map(|id| p.find(id)).map(|l| focus(root, &p, l)).collect();

    let head = util::git(root, &["rev-parse", "--short=7", "HEAD"]).map(|s| s.trim().to_string()).unwrap_or_else(|_| "-".into());
    let version = cfg.get("version").unwrap_or("?").to_string();
    let snapshot = main_md::latest_snapshot(root).unwrap_or_else(|| "none".into());
    let name = root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let start = start_steps(&focus, draft.is_some());
    let written = util::now_utc();

    if json {
        let list = |v: &[String]| v.iter().map(|s| json_str(s)).collect::<Vec<_>>().join(",");
        let opt = |o: &Option<String>| o.as_deref().map(json_str).unwrap_or_else(|| "null".into());
        let logs: Vec<String> = focus
            .iter()
            .map(|f| {
                format!(
                    "{{\"id\":{},\"status\":{},\"title\":{},\"commit\":{},\"files\":[{}],\"evidence\":{},\"links\":[{}],\"later\":[{}]}}",
                    json_str(&f.log.id),
                    json_str(&f.status),
                    json_str(f.log.title()),
                    opt(&f.commit),
                    list(&f.files),
                    opt(&f.evidence),
                    list(&f.links),
                    list(&f.later)
                )
            })
            .collect();
        println!(
            "{{\"task\":{},\"written\":{},\"project\":{},\"version\":{},\"logs_total\":{},\"snapshot\":{},\"head\":{},\"draft\":{},\"uncommitted\":{},\"uncommitted_error\":{},\"logs\":[{}],\"missing\":[{}],\"start\":[{}]}}",
            json_str(&task_text),
            json_str(&written),
            json_str(&name),
            json_str(&version),
            sealed.len(),
            json_str(&snapshot),
            json_str(&head),
            draft.map(|d| json_str(&d.id)).unwrap_or_else(|| "null".into()),
            pending.as_ref().map_or("null".into(), |p| format!("[{}]", list(p))),
            pending.as_ref().err().map_or("null".into(), |e| json_str(e)),
            logs.join(","),
            list(&missing),
            list(&start)
        );
        return 0;
    }

    println!("# Handoff: {task_text}");
    println!("Written {written}. True then; it may have moved on: run `trace status` and `git log -3` before acting.");
    println!("Project: {name} v{version} | {} log(s) | snapshot {snapshot} | HEAD {head}", sealed.len());
    let d = drafts.iter().map(|d| format!("draft {} | ", d.describe())).collect::<String>();
    let tree = match &pending {
        Err(e) => format!("{d}unknown, could not read changes: {e}"),
        Ok(p) if p.is_empty() && draft.is_none() => "clean".to_string(),
        Ok(p) => format!("{d}{} uncommitted file(s){}", p.len(), short_list(p, ": ")),
    };
    println!("Working tree: {tree}");
    println!("Read first: MAIN.md (state), AGENTS.md (how to record work).");
    for id in &missing {
        println!("{id}: no such log (check `trace history`)");
    }
    for f in &focus {
        println!();
        println!("## {} {}: {}", f.log.id, p.label(&f.log.id), f.log.title());
        let commit = f.commit.as_deref().unwrap_or("not committed");
        println!("commit: {commit} | files:{}", short_list(&f.files, " "));
        if let Some(e) = &f.evidence {
            println!("evidence: {e}");
        }
        if !f.links.is_empty() {
            println!("links: {}", f.links.join(" | "));
        }
        if !f.later.is_empty() {
            println!("changed later by: {}", f.later.join(", "));
        }
    }
    if !focus.is_empty() {
        println!("The logs' Why/What are their authors' accounts: check them against the diff.");
    }
    println!();
    println!("## Start with");
    for s in &start {
        println!("{s}");
    }
    println!("When done: `trace log \"title\"` (or finish the draft if it is yours), fill Why/What/Risk, `trace commit <id>`.");
    0
}

/// Log ids mentioned anywhere in free text, in order, without duplicates.
fn ids_in(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for word in text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '.')) {
        let w = word.trim_end_matches('.').to_ascii_lowercase();
        if logfile::parse_id(&w).is_some() && !out.contains(&w) {
            out.push(w);
        }
    }
    out
}

fn focus<'a>(root: &Path, p: &'a Project, log: &'a Log) -> Focus<'a> {
    let status = p.status(&log.id);
    let commit = p.seal(&log.id).and_then(|_| {
        util::git(root, &["log", "-1", "--format=%h", "--diff-filter=A", "--", &log.rel])
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    });
    let files = log.file_paths();
    let evidence = p.events_for(&log.id).filter(|e| e.kind == "status").last().map(|e| {
        let path = events::data_value(&e.data, "evidence").unwrap_or("-");
        let cmds = events::data_value(&e.data, "cmds").unwrap_or("?");
        let failed = events::data_value(&e.data, "failed").unwrap_or("?");
        format!("{path} ({cmds} command(s), {failed} failed)")
    });
    let mut links = Vec::new();
    for key in ["depends", "supersedes", "related"] {
        let ids = logfile::ids(log.get(key).unwrap_or(""));
        if !ids.is_empty() {
            links.push(format!("{key} {}", ids.join(", ")));
        }
    }
    let later = match p.seal_pos(&log.id) {
        Some(pos) => p
            .sealed_newest_first()
            .into_iter()
            .rev()
            .filter(|l| p.seal_pos(&l.id).is_some_and(|q| q > pos))
            .filter(|l| l.file_paths().iter().any(|f| files.contains(f)))
            .map(|l| l.id.clone())
            .collect(),
        None => Vec::new(),
    };
    Focus { log, status, commit, files, evidence, links, later }
}

fn start_steps(focus: &[Focus], has_draft: bool) -> Vec<String> {
    let mut out = Vec::new();
    for f in focus {
        out.push(format!("trace show {}", f.log.id));
        if let Some(c) = &f.commit {
            out.push(format!("git show {c}"));
        }
        if !f.files.is_empty() {
            let files: Vec<&str> = f.files.iter().take(MAX_FILES).map(String::as_str).collect();
            out.push(format!("trace regression {}", files.join(" ")));
        }
        if matches!(f.status.as_str(), "TESTED" | "FAILED") {
            out.push(format!("trace audit --rerun {}", f.log.id));
        }
    }
    if focus.is_empty() {
        out.push("trace status".into());
        out.push("trace history".into());
    }
    if has_draft {
        out.push("git diff".into());
    }
    out
}

/// `prefix` + up to MAX_FILES items, then "+N more"; empty for an empty list.
fn short_list(items: &[String], prefix: &str) -> String {
    if items.is_empty() {
        return if prefix == " " { " -".into() } else { String::new() };
    }
    let shown: Vec<&str> = items.iter().take(MAX_FILES).map(String::as_str).collect();
    let more = items.len().saturating_sub(MAX_FILES);
    let more = if more > 0 { format!(" +{more} more") } else { String::new() };
    format!("{prefix}{}{more}", shown.join(", "))
}

#[cfg(test)]
mod tests {
    use super::ids_in;

    #[test]
    fn finds_ids_in_free_text() {
        assert_eq!(ids_in("Review log1.3, then LOG2.10."), vec!["log1.3", "log2.10"]);
        assert_eq!(ids_in("log1.3 and log1.3 again; not log1 or logx.2"), vec!["log1.3"]);
    }
}
