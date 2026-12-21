//! `trace log` (draft a log from the current diff) and `trace commit` (seal + git commit).

use crate::changes::{self, Change};
use crate::config::Config;
use crate::findings::{report, Severity};
use crate::model::Project;
use crate::{cmd_validate, events, logfile, util};
use std::fs;
use std::path::Path;

pub const PLACEHOLDER: &str = "TODO";

fn load_config(root: &Path) -> Result<Config, String> {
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

fn usage_err(cmd: &str, e: String) -> i32 {
    eprintln!("trace {cmd}: {e}");
    2
}

// ---------- trace log ----------

pub fn run_log(root: &Path, title: &str, thread: Option<&str>, json: bool) -> i32 {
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
                println!("next: replace the {PLACEHOLDER} lines in Why/What/Risk, then `trace commit`");
            }
            0
        }
        Err(e) => usage_err("log", e),
    }
}

fn draft(root: &Path, title: &str, thread: Option<&str>) -> Result<(String, String, usize), String> {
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

    let (t, n, depends) = match thread {
        None => (p.max_thread() + 1, 1, "[]".to_string()),
        Some(th) => {
            let t = logfile::parse_thread(th).ok_or_else(|| format!("`{th}` is not a thread (want log<T>)"))?;
            let last = p.max_step(t).ok_or_else(|| format!("thread {th} does not exist"))?;
            let dep = format!("log{t}.{last}");
            let depends = if p.find(&dep).is_some() { format!("[{dep}]") } else { "[]".into() };
            (t, last + 1, depends)
        }
    };
    let id = format!("log{t}.{n}");
    let tests: Vec<&str> = cfg.all("test");
    let text = format!(
        "---\nid: {id}\ntitle: {title}\nthread: log{t}\nversion: {version}\nbase: {base}\n\
depends: {depends}\nsupersedes: []\nrelated: []\nfiles: {files}\ntests: [{tests}]\n---\n\
## Why\n{PLACEHOLDER}: 1-3 lines, the reason for this change.\n\
## What\n- {PLACEHOLDER}: bullets; reference the diff, never paste it.\n\
## Risk\n{PLACEHOLDER}: affected modules, rollback note.\n",
        version = cfg.get("version").unwrap_or("0.0.0"),
        base = changes::head(root),
        files = changes::render(&changes),
        tests = tests.join(", "),
    );
    let dir = root.join("trace/logs").join(format!("log{t}"));
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join(format!("{id}.md"));
    fs::write(&path, text).map_err(|e| e.to_string())?;
    Ok((id, util::rel(root, &path), changes.len()))
}

// ---------- trace commit ----------

pub fn run_commit(root: &Path, json: bool) -> i32 {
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
    let body = d.text.splitn(3, "---\n").nth(2).unwrap_or("");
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
    let mut text = logfile::set_field(&d.text, "base", &changes::head(root));
    text = logfile::set_field(&text, "files", &changes::render(&changes));
    if let Err(e) = fs::write(&d.path, &text) {
        return usage_err("commit", e.to_string());
    }

    let findings = cmd_validate::check(root);
    if findings.iter().any(|f| f.sev == Severity::Error) {
        eprintln!("trace commit: refusing, validation errors:");
        return report("commit", &findings, json, false).max(1);
    }

    let events_path = root.join("trace/events.tsv");
    let before = fs::read_to_string(&events_path).unwrap_or_default();
    let sha = util::sha16(text.as_bytes());
    if let Err(e) = events::append(&events_path, "seal", &d.id, &format!("sha={sha}")) {
        return usage_err("commit", e.to_string());
    }
    let subject = format!("{}: {}", d.id, d.title());
    let trailer = format!("Trace-Log: {}", d.id);
    let result = util::git(root, &["add", "-A", "--", "."])
        .and_then(|_| util::git(root, &["commit", "-q", "-m", &subject, "-m", &trailer]));
    if let Err(e) = result {
        // Undo the seal so the draft can be fixed and committed again.
        let _ = fs::write(&events_path, before);
        let _ = if changes::head(root) == "-" {
            util::git(root, &["rm", "-r", "-q", "--cached", "--ignore-unmatch", "--", "."])
        } else {
            util::git(root, &["restore", "--staged", "--", "."])
        };
        return usage_err("commit", format!("git commit failed, seal undone: {e}"));
    }
    let commit = changes::head(root);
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
        println!("next: `trace verify {}`", d.id);
    }
    0
}
