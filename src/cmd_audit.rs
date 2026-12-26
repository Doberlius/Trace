//! `trace audit`: validate, then compare the records with git and the working tree.
//! Read-only by default: findings are reported, never corrected. Two opt-in flags write:
//! `--fix-main` regenerates MAIN.md's derived block; `--record` appends an `audit` event and commits.
//! Incremental by default: checks history since the last recorded PASS audit.

use crate::changes;
use crate::cmd_log::{load_config, usage_err};
use crate::config::Config;
use crate::events::{self, Event};
use crate::findings::{report, Finding, Severity};
use crate::gitlog::{self, GitCommit};
use crate::model::Project;
use crate::undo::Undo;
use crate::{cmd_validate, gitcommit, logfile, main_md, util};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;

pub struct AuditArgs<'a> {
    pub full: bool,
    pub strict: bool,
    pub record: bool,
    pub fix_main: bool,
    /// Log ids whose stored test result is re-checked by running the tests again.
    pub rerun: &'a [String],
    pub trailers: &'a [String],
}

pub fn run(root: &Path, a: &AuditArgs, json: bool) -> i32 {
    let cfg = match load_config(root) {
        Ok(c) => c,
        Err(e) => return usage_err("audit", e),
    };
    if a.fix_main {
        match main_md::update(root) {
            Ok(true) => eprintln!("MAIN.md generated block refreshed"),
            Ok(false) => {}
            Err(e) => return usage_err("audit", format!("MAIN.md: {e}")),
        }
    }
    let (mut findings, scope) = check(root, &cfg, a.full);
    for id in a.rerun {
        findings.extend(rerun(root, &cfg, id, json));
    }
    if !json {
        println!("scope: {scope}");
    }
    let code = report("audit", &findings, json, a.strict);
    if a.record {
        let verdict = if code == 0 { "PASS" } else { "FAIL" };
        if let Err(e) = record(root, &cfg, verdict, &findings, a.trailers) {
            return usage_err("audit", format!("could not record audit: {e}"));
        }
        if !json {
            println!("recorded audit {verdict}");
        }
    }
    code
}

/// Re-run a log's tests on the exact commit its latest stored result names, in a throwaway
/// worktree outside the project, and compare. Catches a fabricated TESTED/FAILED claim:
/// matching hashes prove the evidence is unchanged, not that it is true. Writes nothing.
fn rerun(root: &Path, cfg: &Config, id: &str, json: bool) -> Vec<Finding> {
    let p = Project::load(root);
    let at = format!("{id} (rerun)");
    let Some(last) = p.events.iter().rev().find(|e| e.kind == "status" && e.target == id) else {
        return vec![Finding::warn("rerun", &at, "no stored test result to re-check")];
    };
    let claimed = last.data.split(' ').next().unwrap_or("?").to_string();
    let head = events::data_value(&last.data, "head").unwrap_or("-").to_string();
    if gitlog::all_hashes(root).iter().all(|h| !h.starts_with(&head)) {
        return vec![Finding::error("rerun", &at, format!("recorded head {head} is not a commit in this repository"))];
    }
    let tests: Vec<String> = match p.find(id).map(|l| logfile::list(l.get("tests").unwrap_or(""))) {
        Some(t) if !t.is_empty() => t,
        _ => cfg.all("test").into_iter().map(String::from).collect(),
    };
    let dir = std::env::temp_dir().join(format!("trace-rerun-{}-{id}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let dir_s = dir.to_string_lossy().to_string();
    if let Err(e) = util::git(root, &["worktree", "add", "--detach", "-f", &dir_s, &head]) {
        return vec![Finding::error("rerun", &at, format!("could not check out {head}: {e}"))];
    }
    let prefix = util::repo_info(root).prefix;
    let work = dir.join(prefix.trim());
    let timeout = std::time::Duration::from_secs(cfg.number("test.timeout", 900).unwrap_or(900) as u64);
    let run_once = || tests.iter().filter(|t| crate::cmd_verify::shell(t, &work, timeout).code != Some(0)).count();
    let mut failed = run_once();
    let first = if failed == 0 { "TESTED" } else { "FAILED" };
    // A disagreement is re-checked twice: consistent = false claim, varying = flaky tests.
    let mut outcomes = vec![first];
    if first != claimed {
        for _ in 0..2 {
            failed = run_once();
            outcomes.push(if failed == 0 { "TESTED" } else { "FAILED" });
        }
    }
    let _ = util::git(root, &["worktree", "remove", "--force", &dir_s]);
    let _ = util::git(root, &["worktree", "prune"]);
    let actual = if failed == 0 { "TESTED" } else { "FAILED" };
    let dirty = events::data_value(&last.data, "dirty") == Some("yes");
    if !json {
        println!("rerun {id} at {head}: stored {claimed}, now {actual} ({} command(s), {failed} failed)", tests.len());
    }
    if outcomes.iter().any(|o| *o == claimed) && outcomes.iter().any(|o| *o != claimed) {
        return vec![Finding::warn("rerun-flaky", &at, format!("tests are flaky at {head}: runs gave {}", outcomes.join(", ")))];
    }
    match (actual == claimed, dirty) {
        (true, _) => vec![],
        (false, true) => vec![Finding::warn(
            "rerun",
            &at,
            format!("stored {claimed} was run on uncommitted changes; clean {head} gives {actual}"),
        )],
        (false, false) => vec![Finding::error(
            "evidence-unreproducible",
            &at,
            format!("stored {claimed} at {head}, but the same tests now give {actual}"),
        )],
    }
}

/// Append an `audit` event at the current HEAD and commit it with MAIN.md.
fn record(root: &Path, cfg: &Config, verdict: &str, findings: &[Finding], trailers: &[String]) -> Result<(), String> {
    let errors = findings.iter().filter(|f| f.sev == Severity::Error).count();
    let data = format!(
        "{verdict} head={} errors={errors} warnings={}",
        changes::head(root),
        findings.len() - errors
    );
    let events_path = root.join("trace/events.tsv");
    let mut undo = Undo::default();
    undo.save(&events_path);
    undo.save(&root.join("MAIN.md"));
    let result = events::append(&events_path, "audit", "-", &data)
        .and_then(|_| main_md::update(root))
        .map_err(|e| e.to_string())
        .and_then(|_| {
            gitcommit::run(
                root,
                &gitcommit::Commit {
                    subject: format!("audit: {verdict}"),
                    body: None,
                    log_id: None,
                    paths: Some(vec!["trace/events.tsv".into(), "MAIN.md".into()]),
                    trailers: gitcommit::trailers(cfg, trailers),
                },
            )
        });
    if result.is_err() {
        undo.restore();
    }
    result.map(|_| ())
}

/// Last recorded PASS audit: (event index, head commit).
pub fn baseline(p: &Project) -> Option<(usize, String)> {
    p.events.iter().enumerate().rev().find_map(|(i, e)| {
        (e.kind == "audit" && e.data.starts_with("PASS"))
            .then(|| events::data_value(&e.data, "head").map(|h| (i, h.to_string())))
            .flatten()
            .filter(|(_, h)| h != "-")
    })
}

/// All findings plus a one-line description of what was checked.
pub fn check(root: &Path, cfg: &Config, full: bool) -> (Vec<Finding>, String) {
    let mut out = cmd_validate::check(root);
    let p = Project::load(root);
    let ignore = cfg.all("ignore");
    if let Some(f) = main_md::check_with(root, &p) {
        out.push(f);
    }

    // Scope: everything, or only what happened after the last PASS audit.
    let mut first_event = 0;
    let mut range: Option<String> = None;
    let mut scope = "full history".to_string();
    if !full {
        if let Some((pos, head)) = baseline(&p) {
            if gitlog::is_ancestor(root, &head) {
                first_event = pos + 1;
                range = Some(format!("{head}..HEAD"));
                scope = format!("since audit at {head} (use --full for everything)");
            } else {
                out.push(Finding::warn("baseline-lost", "trace/events.tsv", format!("last audit head {head} is not in history (rebase?); checking everything")));
            }
        }
    }
    let has_head = changes::head(root) != "-";

    // Working tree: uncommitted code with no draft to explain it.
    match changes::list(root, &ignore) {
        Ok(pending) if !pending.is_empty() && p.drafts().is_empty() => {
            out.push(Finding::warn("pending-changes", ".", format!("{} changed file(s) have no draft log; run `trace log \"title\"`", pending.len())));
        }
        Ok(_) => {}
        Err(e) => out.push(Finding::error("git", ".", format!("could not read changes: {e}"))),
    }

    let commits = if has_head {
        match gitlog::commits(root, range.as_deref()) {
            Ok(c) => c,
            Err(e) => {
                out.push(Finding::error("git", ".", e));
                Vec::new()
            }
        }
    } else {
        Vec::new()
    };
    let after = after_init(commits.clone(), range.is_some());
    let baselines: HashSet<&str> = after.iter().filter(|c| is_baseline(root, c)).map(|c| c.hash.as_str()).collect();
    check_commits(&after, &ignore, &baselines, &mut out);
    check_config_changes(root, &after, &mut out);
    if has_head {
        let since = if range.is_some() { p.events.get(first_event.saturating_sub(1)).map(|e| e.time.clone()) } else { None };
        check_reflog(root, &p, since.as_deref(), &mut out);
    }
    if has_head {
        check_append_only(root, range.as_deref(), full, &mut out);
    }
    check_logs_against_commits(root, &p, &commits, first_event, &ignore, &mut out);
    check_evidence(root, &p.events[first_event.min(p.events.len())..], &p, &mut out);
    (out, scope)
}

/// Drop commits from before Trace was set up (up to and including the one adding events.tsv).
fn after_init(commits: Vec<GitCommit>, incremental: bool) -> Vec<GitCommit> {
    if incremental {
        return commits;
    }
    let init = commits
        .iter()
        .position(|c| c.changes.iter().any(|ch| ch.status == 'A' && ch.path == "trace/events.tsv"));
    match init {
        Some(i) => commits.into_iter().skip(i + 1).collect(),
        None => commits,
    }
}

fn is_log_path(path: &str) -> Option<String> {
    let rest = path.strip_prefix("trace/logs/")?;
    let (_, file) = rest.split_once('/')?;
    let id = file.strip_suffix(".md")?;
    logfile::parse_id(id).map(|_| id.to_string())
}

/// Made by `trace init --baseline`: the trailer alone is not enough, the commit must also
/// carry the `baseline` event as the newest line of its event chain.
fn is_baseline(root: &Path, c: &GitCommit) -> bool {
    c.trace_log.as_deref() == Some(crate::cmd_init::BASELINE)
        && c.changes.iter().any(|ch| ch.path == "trace/events.tsv")
        && util::git(root, &["show", &format!("{}:{}trace/events.tsv", c.hash, util::repo_info(root).prefix)])
            .is_ok_and(|t| events::parse(&t).0.last().is_some_and(|e| e.kind == crate::cmd_init::BASELINE))
}

/// Code commits need a log; sealed logs and evidence must never be modified or deleted.
fn check_commits(commits: &[GitCommit], ignore: &[&str], baselines: &HashSet<&str>, out: &mut Vec<Finding>) {
    for c in commits {
        let short = &c.hash[..12.min(c.hash.len())];
        let code: Vec<&str> = c
            .changes
            .iter()
            .filter(|ch| !ch.path.starts_with("trace/") && !changes::ignored(&ch.path, ignore))
            .filter(|_| !baselines.contains(c.hash.as_str()))
            .map(|ch| ch.path.as_str())
            .collect();
        // A commit that adds logs (e.g. a squash merge) is logged even without a trailer;
        // log-diff checks that the logs match it.
        let adds_log = c.changes.iter().any(|ch| ch.status == 'A' && is_log_path(&ch.path).is_some());
        if c.trace_log.is_none() && !adds_log && !code.is_empty() {
            out.push(Finding::warn("unlogged-commit", short, format!("\"{}\" changes {} file(s) without a log", c.subject, code.len())));
        }
        // Only a log's own sealing commit may carry its trailer together with code changes.
        if let Some(id) = c.trace_log.as_deref().filter(|_| !code.is_empty()) {
            let seals_it = c.changes.iter().any(|ch| ch.status == 'A' && is_log_path(&ch.path).as_deref() == Some(id));
            if !seals_it {
                out.push(Finding::error(
                    "trailer-mismatch",
                    short,
                    format!("\"{}\" claims `Trace-Log: {id}` but changes code outside {id}'s sealing commit", c.subject),
                ));
            }
        }
        for ch in c.changes.iter().filter(|ch| ch.status != 'A') {
            if is_log_path(&ch.path).is_some() {
                out.push(Finding::error("log-rewritten", &ch.path, format!(
                    "sealed log {} in commit {short}{}",
                    verb(ch.status),
                    if c.subject.starts_with("Revert ") { " (plain `git revert`? undo with `trace rollback <id>`)" } else { "" }
                )));
            } else if ch.path.starts_with("trace/snapshots/") && ch.path.ends_with(".md") {
                out.push(Finding::error("snapshot-rewritten", &ch.path, format!("sealed snapshot {} in commit {short}", verb(ch.status))));
            } else if ch.path.starts_with("trace/evidence/") && !ch.path.ends_with(".gitkeep") {
                out.push(Finding::error("evidence-rewritten", &ch.path, format!("evidence {} in commit {short}", verb(ch.status))));
            }
        }
    }
}

fn verb(status: char) -> &'static str {
    if status == 'D' {
        "deleted"
    } else {
        "modified"
    }
}

/// events.tsv only ever gains lines, in history and in the working tree.
/// The history part is O(commits x file size), so a clean result is remembered per clone
/// (`.git/trace-append-ok` = HEAD that checked clean). Later audits diff only newer commits;
/// `--full`, or a checkpoint that history no longer reaches (rewrite), checks everything.
fn check_append_only(root: &Path, range: Option<&str>, full: bool, out: &mut Vec<Finding>) {
    let path = "trace/events.tsv";
    let checkpoint_file = util::git_path(root, "trace-append-ok");
    let checkpoint = checkpoint_file
        .as_ref()
        .and_then(|f| std::fs::read_to_string(f).ok())
        .map(|s| s.trim().to_string())
        .filter(|c| !full && !c.is_empty() && gitlog::is_ancestor(root, c));
    let range = match (range, &checkpoint) {
        (Some(r), _) => r.to_string(),
        (None, Some(c)) => format!("{c}..HEAD"),
        (None, None) => "HEAD".to_string(),
    };
    let before = out.len();
    let history = gitlog::removed_lines(root, Some(&range), path);
    let working = gitlog::removed_lines(root, None, path);
    for result in [history, working] {
        match result {
            Ok(removed) => {
                for (commit, line) in removed.iter().take(5) {
                    // time kind target data (hashes omitted), shortened for token economy
                    let what: String = line.split('\t').skip(2).collect::<Vec<_>>().join(" ").chars().take(100).collect();
                    out.push(Finding::error("events-rewritten", path, format!("{commit} removed or changed: {what}")));
                }
            }
            Err(e) => out.push(Finding::error("git", path, e)),
        }
    }
    if out.len() == before {
        if let (Some(f), Ok(head)) = (checkpoint_file, util::git(root, &["rev-parse", "HEAD"])) {
            let _ = util::write_atomic(&f, head.trim());
        }
    }
}

/// Each sealed log's `files` must equal what its sealing commit actually changed.
fn check_logs_against_commits(
    root: &Path,
    p: &Project,
    commits: &[GitCommit],
    first_event: usize,
    ignore: &[&str],
    out: &mut Vec<Finding>,
) {
    let mut sealing: HashMap<String, &GitCommit> = HashMap::new();
    for c in commits {
        for ch in c.changes.iter().filter(|ch| ch.status == 'A') {
            if let Some(id) = is_log_path(&ch.path) {
                sealing.insert(id, c);
            }
        }
    }
    let all = gitlog::all_hashes(root);
    // Group in-scope logs by the commit that adds them (seal order is kept).
    let mut groups: Vec<(&GitCommit, Vec<&crate::model::Log>)> = Vec::new();
    for seal in p.events.iter().skip(first_event).filter(|e| e.kind == "seal") {
        let Some(log) = p.find(&seal.target) else { continue }; // validate reports this
        if let Some(base) = log.get("base").filter(|b| *b != "-") {
            if !all.iter().any(|h| h.starts_with(base)) {
                out.push(Finding::warn("base-missing", &log.rel, format!("base {base} not in history (rebased?)")));
            }
        }
        let Some(commit) = sealing.get(&log.id) else {
            out.push(Finding::error("log-uncommitted", &log.rel, "sealed but no commit adds this log"));
            continue;
        };
        match groups.iter_mut().find(|(c, _)| c.hash == commit.hash) {
            Some((_, logs)) if !logs.iter().any(|l| l.id == log.id) => logs.push(log),
            Some(_) => {}
            None => groups.push((commit, vec![log])),
        }
    }
    for (commit, logs) in groups {
        // MAIN.md is compared by name only: merges, squashes and rebases regenerate its block.
        // It counts when a log lists it; other commits change just the block (or were made by
        // builds before 0.4.3, which never listed it).
        let is_main = |e: &str| e.split(' ').nth(1) == Some(main_md::PATH);
        let entry = |e: String| if is_main(&e) { main_md::PATH.to_string() } else { e };
        let claimed: BTreeSet<String> = net_claims(&logs).into_iter().map(entry).collect();
        let lists_main = claimed.contains(main_md::PATH);
        let actual: BTreeSet<String> = commit
            .changes
            .iter()
            .filter(|ch| match ch.path.as_str() {
                changes::CONFIG => true,
                main_md::PATH => lists_main,
                p => !p.starts_with("trace/") && !changes::ignored(p, ignore),
            })
            .map(|ch| entry(format!("{} {} {}", ch.status, ch.path, ch.sha)))
            .collect();
        let short = &commit.hash[..12];
        let rel = &logs[0].rel;
        if logs.len() > 1 {
            let ids: Vec<&str> = logs.iter().map(|l| l.id.as_str()).collect();
            out.push(Finding::warn(
                "log-squashed",
                rel,
                format!("commit {short} adds {} logs ({}); checked as one combined change", ids.len(), ids.join(", ")),
            ));
        }
        // Builds before 0.4.1 also listed files Git called modified though only their line endings
        // differed. The recorded hash is what the commit has, so nothing false was claimed.
        let (unchanged, missing): (Vec<&String>, Vec<&String>) =
            claimed.difference(&actual).partition(|entry| is_content_at(root, &commit.hash, entry));
        if !unchanged.is_empty() {
            out.push(Finding::warn("log-unchanged", rel, format!("lists files commit {short} did not change: {}", sample(&unchanged))));
        }
        // Builds before 0.4.2 never listed trace/config; `config-changed` reports those edits.
        let is_config = |e: &str| e.split(' ').nth(1) == Some(changes::CONFIG);
        let extra: Vec<&String> = actual.difference(&claimed).filter(|e| !is_config(e)).collect();
        if !missing.is_empty() {
            out.push(Finding::error("log-diff", rel, format!("claims changes not in commit {short}: {}", sample(&missing))));
        }
        if !extra.is_empty() {
            out.push(Finding::error("log-diff", rel, format!("commit {short} has unlisted changes: {}", sample(&extra))));
        }
    }
}

/// Whether an `M path sha` entry names exactly the content `commit` has at that path.
fn is_content_at(root: &Path, commit: &str, entry: &str) -> bool {
    let Some((path, sha)) = entry.strip_prefix("M ").and_then(|e| e.rsplit_once(' ')) else { return false };
    let prefix = util::repo_info(root).prefix;
    sha.len() >= 7 && util::git(root, &["rev-parse", "--verify", "-q", &format!("{commit}:{prefix}{path}")]).is_ok_and(|h| h.starts_with(sha))
}

/// The net file changes of logs applied in order (one log: exactly its `files`).
/// A then D cancels out; D then A is a modification; the last blob wins.
fn net_claims(logs: &[&crate::model::Log]) -> BTreeSet<String> {
    let mut net: std::collections::BTreeMap<String, (char, char, String)> = Default::default();
    for log in logs {
        for entry in logfile::list(log.get("files").unwrap_or("")) {
            let Some((st, rest)) = entry.split_once(' ') else { continue };
            let Some((path, sha)) = rest.rsplit_once(' ') else { continue };
            let st = st.chars().next().unwrap_or('M');
            net.entry(path.to_string())
                .and_modify(|e| {
                    e.1 = st;
                    e.2 = sha.to_string();
                })
                .or_insert((st, st, sha.to_string()));
        }
    }
    net.into_iter()
        .filter_map(|(path, (first, last, sha))| {
            let st = match (first, last) {
                ('A', 'D') => return None,
                ('A', _) => 'A',
                (_, 'D') => 'D',
                _ => 'M',
            };
            Some(format!("{st} {path} {sha}"))
        })
        .collect()
}

fn sample(items: &[&String]) -> String {
    let shown: Vec<&str> = items.iter().take(3).map(|s| s.as_str()).collect();
    let more = items.len().saturating_sub(3);
    if more > 0 {
        format!("{} (+{more} more)", shown.join("; "))
    } else {
        shown.join("; ")
    }
}

/// Config keys that change what is tested, hidden or limited. `version` is not one of them.
const GUARDED: &[&str] = &["test", "ignore", "test.timeout", "evidence.max_lines", "limit.main", "limit.log", "limit.snapshot"];

fn config_at(root: &Path, rev: &str) -> Option<Config> {
    let prefix = util::repo_info(root).prefix;
    let text = util::git(root, &["show", &format!("{rev}:{}trace/config", prefix.trim())]).ok()?;
    Config::parse(&text).ok()
}

/// Weakening tests or hiding files through trace/config must be visible: an unlogged
/// change to a guarded key is an ERROR, a logged one a WARN that says what changed.
fn check_config_changes(root: &Path, commits: &[GitCommit], out: &mut Vec<Finding>) {
    for c in commits.iter().filter(|c| c.changes.iter().any(|ch| ch.path == "trace/config" && ch.status == 'M')) {
        let (Some(old), Some(new)) = (config_at(root, &format!("{}^", c.hash)), config_at(root, &c.hash)) else { continue };
        let mut diffs = Vec::new();
        for key in GUARDED {
            let (a, b) = (old.all(key), new.all(key));
            if a != b {
                diffs.push(format!("{key}: [{}] -> [{}]", a.join(" | "), b.join(" | ")));
            }
        }
        if diffs.is_empty() {
            continue;
        }
        let short = &c.hash[..12];
        let logged = c.trace_log.is_some() || c.changes.iter().any(|ch| ch.status == 'A' && is_log_path(&ch.path).is_some());
        let msg = format!("\"{}\" changed trace/config: {}", c.subject, diffs.join("; "));
        out.push(if logged { Finding::warn("config-changed", short, msg) } else { Finding::error("config-changed-unlogged", short, msg) });
    }
}

/// Branch tips that history no longer reaches (reset, rebase, amend) are kept in the reflog.
/// Any event they held that is gone now was erased by rewriting history.
fn check_reflog(root: &Path, p: &Project, since: Option<&str>, out: &mut Vec<Finding>) {
    let Ok(branch) = util::git(root, &["symbolic-ref", "-q", "HEAD"]) else { return };
    let Ok(log) = util::git(root, &["reflog", "show", "--date=unix", "--format=%H %gd", "-n", "500", branch.trim()]) else { return };
    let since = since.and_then(util::utc_to_unix);
    let reachable: std::collections::HashSet<String> = gitlog::all_hashes(root).into_iter().collect();
    let current: std::collections::HashSet<&str> = p.events.iter().map(|e| e.hash.as_str()).collect();
    let prefix = util::repo_info(root).prefix;
    let mut seen = std::collections::HashSet::new();
    for line in log.lines() {
        let Some((hash, sel)) = line.split_once(' ') else { continue };
        if reachable.contains(hash) || !seen.insert(hash.to_string()) {
            continue;
        }
        // Incremental audits only look at reflog entries newer than the last PASS audit.
        let when = sel.split_once('{').and_then(|(_, t)| t.trim_end_matches('}').parse::<i64>().ok()).unwrap_or(i64::MAX);
        if since.is_some_and(|s| when < s) {
            continue;
        }
        let Ok(text) = util::git(root, &["show", &format!("{hash}:{}trace/events.tsv", prefix.trim())]) else { continue };
        let (old, _) = events::parse(&text);
        let lost: Vec<&Event> = old.iter().filter(|e| !current.contains(e.hash.as_str())).collect();
        if let Some(first) = lost.first() {
            out.push(Finding::error(
                "history-rewritten",
                &hash[..12],
                format!(
                    "abandoned tip (reflog {sel}) held {} event(s) no longer in history, e.g. {} {} {}",
                    lost.len(),
                    first.kind,
                    first.target,
                    first.data.chars().take(40).collect::<String>()
                ),
            ));
        }
    }
}

/// Stored test results need intact evidence.
fn check_evidence(root: &Path, scope: &[Event], p: &Project, out: &mut Vec<Finding>) {
    for e in scope {
        let at = format!("trace/events.tsv:{}", e.line);
        if matches!(e.kind.as_str(), "status" | "verdict" | "rollback" | "approval") && p.seal(&e.target).is_none() {
            out.push(Finding::error("event-target", &at, format!("{} for unsealed or unknown log {}", e.kind, e.target)));
            continue;
        }
        if e.kind == "status" {
            let (Some(rel), Some(sha)) = (events::data_value(&e.data, "evidence"), events::data_value(&e.data, "sha")) else {
                out.push(Finding::error("test-claim", &at, format!("{} claims a result without evidence", e.target)));
                continue;
            };
            match util::file_sha16(&root.join(rel)) {
                Err(_) => out.push(Finding::error("evidence-missing", rel, format!("evidence for {} is gone", e.target))),
                Ok(got) if got != sha => out.push(Finding::error("evidence-tampered", rel, "content differs from the recorded hash")),
                Ok(_) => {}
            }
        }
    }
}
