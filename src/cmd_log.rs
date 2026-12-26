//! `trace log` (draft a log from the current diff) and `trace commit` (seal + git commit).

use crate::changes::{self, Change};
use crate::config::Config;
use crate::findings::{report, Severity};
use crate::model::Project;
use crate::undo::Undo;
use crate::{assets, cmd_validate, events, gitcommit, logfile, main_md, util};
use std::fs;
use std::path::Path;

pub const PLACEHOLDER: &str = "TODO";
/// Paths named in the edit-hook note of `trace log`.
const MAX_NOTED: usize = 8;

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
                    let others: Vec<String> = changes::list(root, &ignore)
                        .unwrap_or_default() // the draft above just read the same list
                        .into_iter()
                        .map(|(_, path)| path)
                        .filter(|p| !touched.contains(p))
                        .collect();
                    if !others.is_empty() {
                        let more = others.len().saturating_sub(MAX_NOTED);
                        let more = if more > 0 { format!(" +{more} more") } else { String::new() };
                        println!(
                            "note: not seen by the edit hook (changed by a command, a script or someone else): {}{more}; to leave some out: `trace commit --only <files>`",
                            others[..others.len().min(MAX_NOTED)].join(", ")
                        );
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
depends: {depends}\nsupersedes: []\nrelated: []\ntests: {tests}\n---\n\
## Why\n{PLACEHOLDER}: 1-3 lines, the reason for this change.\n\
## What\n- {PLACEHOLDER}: bullets; reference the diff, never paste it.\n\
## Risk\n{PLACEHOLDER}: affected modules, rollback note.\n",
        version = cfg.get("version").unwrap_or("0.0.0"),
        base = changes::head(root),
        tests = logfile::render_list(&tests),
    );
    let text = logfile::set_files(&text, &entries(&changes));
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
    /// Commit only these root-relative files or folders; empty = every change.
    pub only: Vec<Result<String, String>>,
    /// With `only`: more paths to commit that the log does not list (a revert's files outside the root).
    pub also: Vec<String>,
}

fn entries(changes: &[Change]) -> Vec<String> {
    changes.iter().map(Change::entry).collect()
}

/// `only`: files or folders (relative to `cwd`) to commit; empty = every change.
pub fn run_commit(root: &Path, cwd: &Path, only: &[String], extra_trailers: &[String], json: bool) -> i32 {
    crate::cmd_init::ensure_local_git_quiet(root);
    let extra = Extra { only: only.iter().map(|f| util::root_relative(root, cwd, f)).collect(), ..Default::default() };
    commit_with(root, extra_trailers, &extra, json)
}

/// What `commit --only` takes.
struct Selection {
    /// Every path to commit besides Trace's own records.
    paths: Vec<String>,
    /// The part that goes in the log (config-ignored paths are committed but not listed).
    listed: Vec<Change>,
    /// Loggable changes left uncommitted.
    left: usize,
}

fn select(root: &Path, cfg: &Config, wanted: &[Result<String, String>]) -> Result<Selection, String> {
    use changes::CONFIG;
    let ignore = cfg.all("ignore");
    let same = |a: &str, b: &str| if cfg!(windows) { a.eq_ignore_ascii_case(b) } else { a == b };
    let all = changes::list(root, &[])?;
    let mut picked = vec![false; all.len()];
    let mut paths = Vec::new();
    for w in wanted {
        let w = w.as_ref().map_err(String::clone)?;
        let mut hit = false;
        for (i, (_, path)) in all.iter().enumerate() {
            let inside = path.get(..w.len()).is_some_and(|head| same(head, w)) && path[w.len()..].starts_with('/');
            if w.is_empty() || same(path, w) || inside {
                picked[i] = true;
                hit = true;
            }
        }
        if same(w, CONFIG) && !util::git(root, &["status", "--porcelain", "--", CONFIG])?.is_empty() {
            paths.push(CONFIG.to_string());
            hit = true;
        }
        if !hit {
            return Err(format!("--only: no uncommitted change at `{w}`"));
        }
    }
    // A clone without trace/config is not a Trace project: the first commit always brings it.
    if paths.is_empty() && util::git(root, &["ls-files", "--", CONFIG])?.is_empty() {
        paths.push(CONFIG.to_string());
    }
    let (mut listed, mut left) = (Vec::new(), 0);
    for ((status, path), picked) in all.into_iter().zip(picked) {
        let main = path == main_md::PATH;
        let ignored = path != CONFIG && !main && changes::ignored(&path, &ignore);
        // MAIN.md is in every log's commit, so edits to it are listed even when not named.
        if picked || main {
            paths.push(path.clone());
            if !ignored {
                listed.push((status, path));
            }
        } else if !ignored {
            left += 1;
        }
    }
    let listed = changes::hash(root, listed)?;
    if listed.is_empty() {
        return Err("--only: no changes to log (ignored paths and trace/ are excluded)".into());
    }
    Ok(Selection { paths, listed, left })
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
    let selected = if extra.only.is_empty() {
        current_changes(root, &cfg).map(|listed| Selection { paths: Vec::new(), listed, left: 0 })
    } else {
        select(root, &cfg, &extra.only)
    };
    let Selection { mut paths, listed: mut changes, left } = match selected {
        Ok(s) => s,
        Err(e) => return usage_err("commit", e),
    };

    // The draft is still mutable: refresh base and files so the record matches what is committed.
    let mut text = logfile::set_field(d.text(), "base", &changes::head(root));
    text = logfile::set_files(&text, &entries(&changes));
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
    undo.save(&root.join(assets::MANIFEST));
    let assets = match assets::refresh(root, &cfg) {
        Ok(n) => n,
        Err(e) => return usage_err("commit", format!("could not fingerprint `asset` files: {e}")),
    };
    let seal = |text: &str| -> Result<String, String> {
        let sha = util::sha16(text.as_bytes());
        events::append(&events_path, "seal", &d.id, &format!("sha={sha}")).map_err(|e| e.to_string())?;
        for (kind, target, data) in &extra.events {
            events::append(&events_path, kind, target, data).map_err(|e| e.to_string())?;
        }
        main_md::update(root).map_err(|e| e.to_string())?;
        Ok(sha)
    };
    let mut first_try = Undo::default();
    first_try.save(&events_path);
    let mut sealed = seal(&text);
    if let (Ok(_), Some(i)) = (&sealed, changes.iter().position(|c| c.path == main_md::PATH)) {
        // Sealing just rewrote MAIN.md's generated block, so its hash in the log is outdated.
        // The block does not depend on the log's hash: put the new one in and seal again.
        sealed = changes::hash(root, vec![('M', main_md::PATH.into())]).and_then(|now| {
            changes.splice(i..=i, now);
            text = logfile::set_files(&text, &entries(&changes));
            fs::write(&d.path, &text).map_err(|e| e.to_string())?;
            first_try.restore();
            seal(&text)
        });
    }
    let sha = match sealed {
        Ok(sha) => sha,
        Err(e) => {
            undo.restore();
            return usage_err("commit", e);
        }
    };
    let only = !extra.only.is_empty();
    if only {
        paths.extend(extra.also.iter().cloned());
        paths.extend([d.rel.clone(), "trace/events.tsv".into(), "MAIN.md".into()]);
        if assets.is_some() && root.join(assets::MANIFEST).exists() {
            paths.push(assets::MANIFEST.into());
        }
        paths.sort();
        paths.dedup();
    }
    let commit = gitcommit::Commit {
        subject: format!("{}: {}", d.id, d.title()),
        body: extra.body.clone(),
        log_id: Some(&d.id),
        paths: only.then(|| paths.clone()),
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
    crate::cmd_hooks::clear_pending(root, only.then_some(paths.as_slice()));
    if json {
        println!(
            "{{\"ok\":true,\"id\":{},\"sha\":{},\"commit\":{},\"files\":{},\"left\":{left}}}",
            util::json_str(&d.id),
            util::json_str(&sha),
            util::json_str(&commit),
            changes.len()
        );
    } else {
        println!("sealed {} ({} file(s)) in commit {commit}", d.id, changes.len());
        if left > 0 {
            println!("left uncommitted: {left} other file(s)");
        }
        if let Some(n) = assets {
            println!("fingerprinted {n} file(s) outside Git in {}", assets::MANIFEST);
        }
    }
    0
}
