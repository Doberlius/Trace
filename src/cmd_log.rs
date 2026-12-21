//! `trace log` (draft a log from the current diff) and `trace commit` (seal + git commit).

use crate::changes::{self, Change};
use crate::config::Config;
use crate::findings::{report, Severity};
use crate::model::Project;
use crate::undo::Undo;
use crate::{cmd_validate, events, gitcommit, logfile, main_md, util};
use std::fs;
use std::path::Path;

pub const PLACEHOLDER: &str = "TODO";

pub fn load_config(root: &Path) -> Result<Config, String> {
    let text = fs::read_to_string(root.join("trace/config")).map_err(|e| format!("trace/config: {e}"))?;
    Config::parse(&text).map_err(|e| format!("trace/config: {e}"))
}

fn current_changes(root: &Path, cfg: &Config) -> Result<Vec<Change>, String> {
    let changes = changes::current(root, &cfg.all("ignore"))?;
    if changes.is_empty() {
        return Err("no changes to log (ignored paths and trace/ are excluded)".into());
    }
    Ok(changes)
}

pub fn usage_err(cmd: &str, e: String) -> i32 {
    eprintln!("trace {cmd}: {e}");
    2
}

// ---------- trace log ----------

pub fn run_log(root: &Path, title: &str, thread: Option<&str>, json: bool) -> i32 {
    crate::cmd_init::ensure_local_git_quiet(root);
    match draft(root, title, thread) {
        Ok((id, rel, n)) => {
            if json {
                println!(
                    "{{\"ok\":true,\"id\":{},\"path\":{},\"files\":{n}}}",
                    util::json_str(&id),
                    util::json_str(&rel)
                );
            } else {
                println!("drafted {id} ({n} file(s)) at {rel}");
                let touched = crate::cmd_hooks::pending(root);
                if !touched.is_empty() {
                    let cfg = load_config(root).ok();
                    let ignore = cfg.as_ref().map(|c| c.all("ignore")).unwrap_or_default();
                    let others: Vec<String> = changes::current(root, &ignore)
                        .unwrap_or_default()
                        .into_iter()
                        .map(|c| c.path)
                        .filter(|p| !touched.contains(p))
                        .collect();
                    if !others.is_empty() {
                        println!("note: not edited by the agent this session (check they belong here): {}", others.join(", "));
                    }
                }
                println!("next: replace the {PLACEHOLDER} lines in Why/What/Risk, then `trace commit`");
            }
            0
        }
        Err(e) => usage_err("log", e),
    }
}

pub fn draft(root: &Path, title: &str, thread: Option<&str>) -> Result<(String, String, usize), String> {
    let title = title.trim();
    if title.is_empty() || title.contains('\n') {
        return Err("title must be one non-empty line".into());
    }
    let p = Project::load(root);
    if let Some(d) = p.drafts().first() {
        return Err(format!("draft {} already exists ({}); finish it with `trace commit` or delete it", d.id, d.rel));
    }
    let cfg = load_config(root)?;
    let changes = current_changes(root, &cfg)?;

    let wanted = match thread {
        None => None,
        Some(th) => Some(logfile::parse_thread(th).ok_or_else(|| format!("`{th}` is not a thread (want log<T>)"))?),
    };
    let (t, n) = crate::ids::allocate(root, &p, wanted)?;
    // Depend on the latest step of the thread that exists in this checkout.
    let depends = match wanted.and_then(|t| p.logs.iter().filter(|l| l.thread == t).map(|l| l.step).max()) {
        Some(last) => format!("[log{t}.{last}]"),
        None => "[]".to_string(),
    };
    let id = format!("log{t}.{n}");
    let tests: Vec<&str> = cfg.all("test");
    let text = format!(
        "---\nid: {id}\ntitle: {title}\nthread: log{t}\nversion: {version}\nbase: {base}\n\
depends: {depends}\nsupersedes: []\nrelated: []\nfiles: {files}\ntests: {tests}\n---\n\
## Why\n{PLACEHOLDER}: 1-3 lines, the reason for this change.\n\
## What\n- {PLACEHOLDER}: bullets; reference the diff, never paste it.\n\
## Risk\n{PLACEHOLDER}: affected modules, rollback note.\n",
        version = cfg.get("version").unwrap_or("0.0.0"),
        base = changes::head(root),
        files = changes::render(&changes),
        tests = logfile::render_list(&tests),
    );
    let dir = root.join("trace/logs").join(format!("log{t}"));
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join(format!("{id}.md"));
    fs::write(&path, text).map_err(|e| e.to_string())?;
    Ok((id, util::rel(root, &path), changes.len()))
}

// ---------- trace commit ----------

/// Extra records written atomically with the seal (used by rollback).
#[derive(Default)]
pub struct Extra {
    /// (kind, target, data) events appended right after the seal.
    pub events: Vec<(String, String, String)>,
    pub body: Option<String>,
}

pub fn run_commit(root: &Path, extra_trailers: &[String], json: bool) -> i32 {
    crate::cmd_init::ensure_local_git_quiet(root);
    commit_with(root, extra_trailers, &Extra::default(), json)
}

pub fn commit_with(root: &Path, extra_trailers: &[String], extra: &Extra, json: bool) -> i32 {
    let p = Project::load(root);
    let drafts = p.drafts();
    let d = match drafts.as_slice() {
        [] => return usage_err("commit", "no draft log; run `trace log \"title\"` first".into()),
        [d] => *d,
        many => {
            let ids: Vec<&str> = many.iter().map(|d| d.id.as_str()).collect();
            return usage_err("commit", format!("several drafts ({}); keep exactly one", ids.join(", ")));
        }
    };
    let body = d.text().splitn(3, "---\n").nth(2).unwrap_or("");
    let unfilled = body.lines().any(|l| {
        let l = l.trim_start().trim_start_matches("- ");
        l.starts_with(&format!("{PLACEHOLDER}:"))
    });
    if unfilled {
        return usage_err("commit", format!("{} still has {PLACEHOLDER} lines; fill Why/What/Risk", d.rel));
    }
    let cfg = match load_config(root) {
        Ok(c) => c,
        Err(e) => return usage_err("commit", e),
    };
    let changes = match current_changes(root, &cfg) {
        Ok(c) => c,
        Err(e) => return usage_err("commit", e),
    };

    // The draft is still mutable: refresh base and files so the record matches what is committed.
    let mut text = logfile::set_field(d.text(), "base", &changes::head(root));
    text = logfile::set_field(&text, "files", &changes::render(&changes));
    if let Err(e) = fs::write(&d.path, &text) {
        return usage_err("commit", e.to_string());
    }

    let findings = cmd_validate::check_commit(root, &d.path);
    if findings.iter().any(|f| f.sev == Severity::Error) {
        eprintln!("trace commit: refusing, validation errors:");
        return report("commit", &findings, json, false).max(1);
    }

    let events_path = root.join("trace/events.tsv");
    let mut undo = Undo::default();
    undo.save(&events_path);
    undo.save(&root.join("MAIN.md"));
    let sha = util::sha16(text.as_bytes());
    let written = events::append(&events_path, "seal", &d.id, &format!("sha={sha}"))
        .and_then(|_| {
            for (kind, target, data) in &extra.events {
                events::append(&events_path, kind, target, data)?;
            }
            Ok(())
        })
        .and_then(|_| main_md::update(root));
    if let Err(e) = written {
        undo.restore();
        return usage_err("commit", e.to_string());
    }
    let commit = gitcommit::Commit {
        subject: format!("{}: {}", d.id, d.title()),
        body: extra.body.clone(),
        log_id: Some(&d.id),
        paths: None,
        trailers: gitcommit::trailers(&cfg, extra_trailers),
    };
    let commit = match gitcommit::run(root, &commit) {
        Ok(c) => c,
        Err(e) => {
            // Undo the seal so the draft can be fixed and committed again.
            undo.restore();
            return usage_err("commit", format!("git commit failed, seal undone: {e}"));
        }
    };
    crate::cmd_hooks::clear_pending(root);
    if json {
        println!(
            "{{\"ok\":true,\"id\":{},\"sha\":{},\"commit\":{},\"files\":{}}}",
            util::json_str(&d.id),
            util::json_str(&sha),
            util::json_str(&commit),
            changes.len()
        );
    } else {
        println!("sealed {} ({} file(s)) in commit {commit}", d.id, changes.len());
    }
    0
}
