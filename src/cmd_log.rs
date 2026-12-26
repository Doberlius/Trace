//! `trace log` (draft a log from the current diff) and `trace commit` (seal + git commit).

use crate::changes::{self, Change};
use crate::config::Config;
use crate::findings::{report, Severity};
use crate::model::{Log, Project};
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

pub struct LogArgs<'a> {
    pub title: &'a str,
    pub thread: Option<&'a str>,
    pub owner: Option<&'a str>,
    pub only: &'a [String],
}

fn typed_paths(root: &Path, cwd: &Path, typed: &[String]) -> Vec<Result<String, String>> {
    typed.iter().map(|f| util::root_relative(root, cwd, f)).collect()
}

pub fn run_log(root: &Path, cwd: &Path, a: &LogArgs, json: bool) -> i32 {
    crate::cmd_init::ensure_local_git_quiet(root);
    match draft(root, a.title, a.thread, a.owner, &typed_paths(root, cwd, a.only)) {
        Ok((id, rel, n)) => {
            if json {
                println!(
                    "{{\"ok\":true,\"id\":{},\"path\":{},\"files\":{n}}}",
                    util::json_str(&id),
                    util::json_str(&rel)
                );
            } else {
                println!("drafted {id} ({n} file(s)) at {rel}");
                let p = Project::load(root);
                if let Some(d) = p.find(&id).filter(|_| !a.only.is_empty()) {
                    print_stat(&stat(root, &["diff", "HEAD"]), &d.file_paths());
                }
                if let Some(d) = p.find(&id) {
                    for note in shared_notes(&p, d, &d.file_paths()) {
                        println!("note: {note}; to commit only your lines: {}", patch_hint(&id));
                    }
                }
                let touched = crate::cmd_hooks::pending(root);
                if !touched.is_empty() && a.only.is_empty() {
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
                            "note: not seen by the edit hook (changed by a command, a script or someone else): {}{more}; to leave some out: `trace commit {id} --only <files>`",
                            others[..others.len().min(MAX_NOTED)].join(", ")
                        );
                    }
                }
                println!("next: replace the {PLACEHOLDER} lines in Why/What/Risk, then `trace commit {id}`");
            }
            0
        }
        Err(e) => usage_err("log", e),
    }
}

/// How to commit part of a file.
fn patch_hint(id: &str) -> String {
    format!("`git diff -U0 --output=my.patch -- <file>`, delete the others' hunks from it, `trace commit {id} --patch my.patch`")
}

/// Files in `paths` that other open drafts list as well.
fn shared_notes(p: &Project, own: &Log, paths: &[String]) -> Vec<String> {
    p.drafts()
        .into_iter()
        .filter(|d| d.id != own.id)
        .filter_map(|d| {
            let theirs = d.file_paths();
            let both: Vec<&str> =
                paths.iter().filter(|f| *f != main_md::PATH && theirs.contains(f)).map(String::as_str).collect();
            let more = if both.len() > MAX_NOTED { format!(" +{} more", both.len() - MAX_NOTED) } else { String::new() };
            (!both.is_empty()).then(|| format!("{}{more} also in draft {}", both[..both.len().min(MAX_NOTED)].join(", "), d.describe()))
        })
        .collect()
}

/// (path, "+added -removed") per file, from `git diff`-like arguments.
fn stat(root: &Path, args: &[&str]) -> Vec<(String, String)> {
    let mut all = vec!["-c", "core.quotepath=off"];
    all.extend(args);
    all.extend(["--numstat", "-z", "--no-renames", "--relative"]);
    let out = util::git(root, &all).unwrap_or_default();
    out.split('\0')
        .filter_map(|l| {
            let mut parts = l.trim_start_matches('\n').splitn(3, '\t');
            let (add, del, path) = (parts.next()?, parts.next()?, parts.next()?);
            let change = if add == "-" { "binary".to_string() } else { format!("+{add} -{del}") };
            Some((path.to_string(), change))
        })
        .collect()
}

fn print_stat(stat: &[(String, String)], paths: &[String]) {
    for path in paths.iter().take(MAX_NOTED) {
        let change = stat.iter().find(|(p, _)| p == path).map_or("new", |(_, c)| c.as_str());
        println!("  {path} {change}");
    }
    if paths.len() > MAX_NOTED {
        println!("  ... +{} more", paths.len() - MAX_NOTED);
    }
}

/// Everything changed now, minus files that other drafts picked with `--only`.
fn unclaimed_changes(root: &Path, cfg: &Config, p: &Project, own: Option<&str>) -> Result<Vec<Change>, String> {
    let mut changes = current_changes(root, cfg)?;
    for d in p.drafts().into_iter().filter(|d| Some(d.id.as_str()) != own && d.get(SCOPE).is_some()) {
        let theirs = d.file_paths();
        changes.retain(|c| !theirs.contains(&c.path));
    }
    if changes.is_empty() {
        return Err("every change belongs to another open draft (see `trace status`)".into());
    }
    Ok(changes)
}

/// `trace log --refresh <id>`: re-read the draft's files, adding those named with `--only`.
pub fn run_refresh(root: &Path, cwd: &Path, id: &str, only: &[String], json: bool) -> i32 {
    match refresh(root, id, &typed_paths(root, cwd, only)) {
        Ok(n) => {
            if json {
                println!("{{\"ok\":true,\"id\":{},\"files\":{n}}}", util::json_str(id));
            } else {
                println!("refreshed {id} ({n} file(s))");
            }
            0
        }
        Err(e) => usage_err("log", e),
    }
}

fn refresh(root: &Path, id: &str, add: &[Result<String, String>]) -> Result<usize, String> {
    let p = Project::load(root);
    let d = open_draft(&p, id)?;
    let cfg = load_config(root)?;
    let mut changes = if d.get(SCOPE).is_none() && add.is_empty() {
        unclaimed_changes(root, &cfg, &p, Some(id))?
    } else {
        let listed = d.file_paths();
        let kept = changes::list(root, &cfg.all("ignore"))?.into_iter().filter(|(_, path)| listed.contains(path)).collect();
        changes::hash(root, kept)?
    };
    if !add.is_empty() {
        changes.extend(select(root, &cfg, add)?.listed);
        changes.sort_by(|a, b| a.path.cmp(&b.path));
        changes.dedup_by(|a, b| a.path == b.path);
    }
    if changes.is_empty() {
        return Err(format!("none of {id}'s files has uncommitted changes; delete {} if it is yours and no longer needed", d.rel));
    }
    fs::write(&d.path, logfile::set_files(d.text(), &entries(&changes))).map_err(|e| e.to_string())?;
    Ok(changes.len())
}

fn open_draft<'a>(p: &'a Project, id: &str) -> Result<&'a Log, String> {
    match p.find(id) {
        Some(_) if p.seal(id).is_some() => Err(format!("{id} is already sealed; a new change needs a new log")),
        Some(d) => Ok(d),
        None => Err(format!("no draft `{id}` (see `trace status`)")),
    }
}

/// Draft-only field: the files were picked with `--only`, so the commit takes no others.
const SCOPE: &str = "scope";

pub fn draft(
    root: &Path,
    title: &str,
    thread: Option<&str>,
    owner: Option<&str>,
    only: &[Result<String, String>],
) -> Result<(String, String, usize), String> {
    let title = title.trim();
    let owner = owner.map(str::trim);
    if owner.is_some_and(|o| o.is_empty() || o.contains('\n')) {
        return Err("--owner must be one non-empty line".into());
    }
    if title.is_empty() || title.contains('\n') {
        return Err("title must be one non-empty line".into());
    }
    let p = Project::load(root);
    if let Some(d) = p.drafts().first().filter(|_| only.is_empty()) {
        return Err(format!(
            "draft {} is open. Yours? Fill {} and `trace commit {}`. Not yours? Leave it and draft just your files: `trace log \"title\" --owner NAME --only <files>`",
            d.describe(), d.rel, d.id
        ));
    }
    let cfg = load_config(root)?;
    let changes = if only.is_empty() {
        current_changes(root, &cfg)?
    } else {
        let listed = select(root, &cfg, only)?.listed;
        if listed.is_empty() {
            return Err(NOTHING_LISTED.into());
        }
        listed
    };

    let wanted = match thread {
        None => None,
        Some(th) => Some(logfile::parse_thread(th).ok_or_else(|| format!("`{th}` is not a thread (want log<T>)"))?),
    };
    let (t, n) = crate::ids::allocate(root, &p, wanted)?;
    // Depend on the latest sealed step of the thread in this checkout; a draft may still be deleted.
    let sealed = |l: &&Log| p.seal(&l.id).is_some();
    let depends = match wanted.and_then(|t| p.logs.iter().filter(|l| l.thread == t).filter(sealed).map(|l| l.step).max()) {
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
    let mut text = logfile::set_files(&text, &entries(&changes));
    if let Some(o) = owner {
        text = logfile::set_field(&text, "owner", o);
    }
    if !only.is_empty() {
        text = logfile::set_field(&text, SCOPE, "files");
    }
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
    /// The draft to commit; needed when it is not obvious whose draft is meant.
    pub id: Option<String>,
    /// Commit only the hunks of this patch from the files it names.
    pub patch: Option<String>,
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

pub struct CommitArgs<'a> {
    pub id: Option<&'a str>,
    /// Files or folders, relative to the current directory.
    pub only: &'a [String],
    /// Patch file, or `-` for stdin.
    pub patch: Option<&'a str>,
    pub trailers: &'a [String],
}

pub fn run_commit(root: &Path, cwd: &Path, a: &CommitArgs, json: bool) -> i32 {
    crate::cmd_init::ensure_local_git_quiet(root);
    let patch = match a.patch {
        None => None,
        Some("-") => Some(std::io::read_to_string(std::io::stdin())),
        Some(f) => Some(fs::read_to_string(cwd.join(f))),
    };
    let patch = match patch.transpose() {
        Ok(p) => p,
        Err(e) => return usage_err("commit", format!("--patch: {e} (it must be UTF-8 text; write it with `git diff --output=<file>`)")),
    };
    let extra = Extra { id: a.id.map(String::from), patch, only: typed_paths(root, cwd, a.only), ..Default::default() };
    commit_with(root, a.trailers, &extra, json)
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
    Ok(Selection { paths, listed, left })
}

const NOTHING_LISTED: &str = "--only: no changes to log (ignored paths and trace/ are excluded)";

/// Which draft a commit means. Without a name only when there is just one, nobody's name is on
/// it, and everything is committed: otherwise one agent could seal its files in another's log.
fn pick_draft<'a>(p: &'a Project, extra: &Extra) -> Result<&'a Log, String> {
    if let Some(id) = &extra.id {
        return open_draft(p, id);
    }
    let drafts = p.drafts();
    let named = |why: &str| {
        let list: Vec<String> = drafts.iter().map(|d| d.describe()).collect();
        let id = if drafts.len() == 1 { drafts[0].id.as_str() } else { "<id>" };
        Err(format!("{why}: {}. If one is yours: `trace commit {id} ...`; if not: `trace log \"title\" --owner NAME --only <files>`", list.join("; ")))
    };
    match drafts.as_slice() {
        [] => Err("no draft log; run `trace log \"title\"` first".into()),
        [d] if d.owner().is_some() => named("name the log, this draft has an owner"),
        [_] if !extra.only.is_empty() || extra.patch.is_some() => named("name the log with --only or --patch; open draft"),
        [d] => Ok(d),
        _ => named("name the log, several drafts are open"),
    }
}

/// A temporary index: HEAD plus a patch. Removed when dropped.
struct PatchIndex {
    path: std::path::PathBuf,
    changes: Vec<Change>,
}

impl Drop for PatchIndex {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn apply_patch(root: &Path, patch: &str) -> Result<PatchIndex, String> {
    let path = util::git_path(root, &format!("trace-index-{}", std::process::id())).ok_or("no git directory")?;
    let mut index = PatchIndex { path, changes: Vec::new() };
    let run = |args: &[&str], input: &str| util::git_index(root, args, input.to_string(), Some(&index.path));
    run(&["read-tree", "HEAD"], "")?;
    run(&["apply", "--cached", "--recount", "--unidiff-zero", "--whitespace=nowarn", "-"], patch)
        .map_err(|e| format!("--patch does not apply to the last commit: {e}"))?;
    let out = run(&["diff", "--cached", "--raw", "--no-abbrev", "--no-renames", "--relative", "-z", "HEAD"], "")?;
    let mut parts = out.split('\0');
    let mut changes = Vec::new();
    while let (Some(meta), Some(path)) = (parts.next(), parts.next()) {
        let fields: Vec<&str> = meta.split(' ').collect();
        let (Some(sha), Some(status)) = (fields.get(3), fields.get(4).and_then(|s| s.chars().next())) else { continue };
        let sha = if status == 'D' { "-".to_string() } else { sha[..12.min(sha.len())].to_string() };
        changes.push(Change { status: if matches!(status, 'A' | 'D') { status } else { 'M' }, path: path.to_string(), sha });
    }
    if changes.is_empty() {
        return Err("--patch changes nothing in this project".into());
    }
    if let Some(c) = changes.iter().find(|c| c.path.starts_with("trace/") || c.path == main_md::PATH) {
        return Err(format!("--patch cannot change {}, Trace writes it", c.path));
    }
    index.changes = changes;
    Ok(index)
}

/// What a commit that does not take everything takes: the named files, else the draft's own.
fn partial(root: &Path, cfg: &Config, p: &Project, d: &Log, extra: &Extra, patched: &[Change]) -> Result<Selection, String> {
    let in_patch = |path: &str| patched.iter().any(|c| c.path == path);
    let wanted: Vec<Result<String, String>> = if !extra.only.is_empty() {
        extra.only.clone()
    } else if extra.patch.is_some() && d.get(SCOPE).is_none() {
        Vec::new()
    } else {
        let mut own = d.file_paths();
        if d.get(SCOPE).is_none() {
            // Drafted without --only, so it listed everything there was: not what others picked.
            for o in p.drafts().iter().filter(|o| o.id != d.id && o.get(SCOPE).is_some()) {
                let theirs = o.file_paths();
                own.retain(|f| !theirs.contains(f));
            }
        }
        let now = changes::list(root, &[])?;
        own.into_iter().filter(|f| !in_patch(f) && now.iter().any(|(_, path)| path == f)).map(Ok).collect()
    };
    let mut s = select(root, cfg, &wanted)?;
    if let Some(both) = s.paths.iter().find(|f| in_patch(f)) {
        return Err(format!("{both} is in both --only and --patch; name it once"));
    }
    // A file that changed only after the draft was made was never part of what it describes.
    let known = d.file_paths();
    let foreign: Vec<&str> = s
        .listed
        .iter()
        .chain(patched)
        .map(|c| c.path.as_str())
        .filter(|f| *f != main_md::PATH && !known.iter().any(|k| k == f) && !changes::ignored(f, &cfg.all("ignore")))
        .collect();
    if !foreign.is_empty() {
        let shown = foreign[..foreign.len().min(MAX_NOTED)].join(" ");
        return Err(format!(
            "not in draft {}: {shown}. Nothing committed. If the draft and the files are yours: `trace log --refresh {} --only {shown}`, then commit again",
            d.describe(), d.id
        ));
    }
    // `select` counted patched files as left; they are only if the checkout holds more.
    let on_disk: Vec<(char, String)> =
        patched.iter().filter(|c| root.join(&c.path).exists()).map(|c| ('A', c.path.clone())).collect();
    let on_disk = changes::hash(root, on_disk)?;
    let done = |c: &Change| if c.sha == "-" { !root.join(&c.path).exists() } else { on_disk.iter().any(|o| o.path == c.path && o.sha == c.sha) };
    let ignore = cfg.all("ignore");
    s.left -= patched.iter().filter(|c| !changes::ignored(&c.path, &ignore) && done(c)).count().min(s.left);
    s.listed.extend(patched.iter().filter(|c| !changes::ignored(&c.path, &ignore)).cloned());
    s.listed.sort_by(|a, b| a.path.cmp(&b.path));
    if s.listed.iter().all(|c| c.path == main_md::PATH && !known.contains(&c.path)) {
        return Err(if extra.only.is_empty() {
            format!("none of the files in draft {} has uncommitted changes left (committed with another log?); if it is yours, delete {} or `trace log --refresh {} --only <files>`", d.describe(), d.rel, d.id)
        } else {
            NOTHING_LISTED.into()
        });
    }
    Ok(s)
}

pub fn commit_with(root: &Path, extra_trailers: &[String], extra: &Extra, json: bool) -> i32 {
    let p = Project::load(root);
    let d = match pick_draft(&p, extra) {
        Ok(d) => d,
        Err(e) => return usage_err("commit", e),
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
    let index = match extra.patch.as_deref().map(|t| apply_patch(root, t)).transpose() {
        Ok(i) => i,
        Err(e) => return usage_err("commit", e),
    };
    let patched: &[Change] = index.as_ref().map_or(&[], |i| &i.changes);
    // Everything goes in only while nobody else can be at work here.
    let only = !extra.only.is_empty()
        || index.is_some()
        || d.get(SCOPE).is_some()
        || d.owner().is_some()
        || p.drafts().len() > 1;
    let selected = if only {
        partial(root, &cfg, &p, d, extra, patched)
    } else {
        current_changes(root, &cfg).map(|listed| Selection { paths: Vec::new(), listed, left: 0 })
    };
    let Selection { mut paths, listed: mut changes, left } = match selected {
        Ok(s) => s,
        Err(e) => return usage_err("commit", e),
    };

    let mut notes = Vec::new();
    if only {
        let whole: Vec<String> =
            changes.iter().map(|c| c.path.clone()).filter(|f| !patched.iter().any(|c| c.path == *f)).collect();
        let before = d.file_hashes();
        let since: Vec<&str> = changes
            .iter()
            .filter(|c| c.path != main_md::PATH && whole.contains(&c.path) && before.get(&c.path).is_some_and(|sha| *sha != c.sha))
            .map(|c| c.path.as_str())
            .collect();
        if !since.is_empty() {
            let more = if since.len() > MAX_NOTED { format!(" +{} more", since.len() - MAX_NOTED) } else { String::new() };
            notes.push(format!("changed after the draft was made, maybe by someone else: {}{more}", since[..since.len().min(MAX_NOTED)].join(", ")));
        }
        notes.extend(shared_notes(&p, d, &whole).into_iter().map(|n| format!("committed whole, but {n}")));
    }

    // The draft is still mutable: refresh base and files so the record matches what is committed.
    let mut text = logfile::set_field(&logfile::remove_field(d.text(), SCOPE), "base", &changes::head(root));
    text = logfile::set_files(&text, &entries(&changes));
    let mut draft = Undo::default(); // a failed commit must not lose which files were picked
    draft.save(&d.path);
    if let Err(e) = fs::write(&d.path, &text) {
        return usage_err("commit", e.to_string());
    }

    let findings = cmd_validate::check_commit(root, &d.path);
    if findings.iter().any(|f| f.sev == Severity::Error) {
        draft.restore();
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
        Err(e) => {
            draft.restore();
            return usage_err("commit", format!("could not fingerprint `asset` files: {e}"));
        }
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
            draft.restore();
            return usage_err("commit", e);
        }
    };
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
    let prepared: Vec<String> = patched.iter().map(|c| c.path.clone()).collect();
    let result = match &index {
        Some(i) => gitcommit::run_from(root, &commit, &i.path, &prepared),
        None => gitcommit::run(root, &commit),
    };
    let commit = match result {
        Ok(c) => c,
        Err(e) => {
            // Undo the seal so the draft can be fixed and committed again.
            undo.restore();
            draft.restore();
            return usage_err("commit", format!("git commit failed, seal undone: {e}"));
        }
    };
    crate::cmd_hooks::clear_pending(root, only.then_some(paths.as_slice()));
    if json {
        println!(
            "{{\"ok\":true,\"id\":{},\"sha\":{},\"commit\":{},\"files\":{},\"left\":{left},\"notes\":[{}]}}",
            util::json_str(&d.id),
            util::json_str(&sha),
            util::json_str(&commit),
            changes.len(),
            notes.iter().map(|n| util::json_str(n)).collect::<Vec<_>>().join(",")
        );
    } else {
        println!("sealed {} ({} file(s)) in commit {commit}", d.id, changes.len());
        if only {
            let paths: Vec<String> = changes.iter().map(|c| c.path.clone()).collect();
            print_stat(&stat(root, &["show", "--format=", "HEAD"]), &paths);
        }
        for n in &notes {
            println!("note: {n}");
        }
        if left > 0 {
            println!("left uncommitted: {left} other file(s)");
        }
        if let Some(n) = assets {
            println!("fingerprinted {n} file(s) outside Git in {}", assets::MANIFEST);
        }
    }
    0
}
