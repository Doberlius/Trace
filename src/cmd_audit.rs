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
use std::collections::{BTreeSet, HashMap};
use std::path::Path;

pub struct AuditArgs<'a> {
    pub full: bool,
    pub strict: bool,
    pub record: bool,
    pub fix_main: bool,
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
    let (findings, scope) = check(root, &cfg, a.full);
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
    if let Some(f) = main_md::check(root) {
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
    if let Ok(pending) = changes::current(root, &ignore) {
        if !pending.is_empty() && p.drafts().is_empty() {
            out.push(Finding::warn("pending-changes", ".", format!("{} changed file(s) have no draft log; run `trace log \"title\"`", pending.len())));
        }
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
    check_commits(&after, &ignore, &mut out);
    if has_head {
        check_append_only(root, range.as_deref(), &mut out);
    }
    check_logs_against_commits(root, &p, &commits, first_event, &ignore, &mut out);
    check_evidence(root, &p.events[first_event.min(p.events.len())..], &p, &mut out);
    check_untested(&p, &mut out);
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

/// Code commits need a log; sealed logs and evidence must never be modified or deleted.
fn check_commits(commits: &[GitCommit], ignore: &[&str], out: &mut Vec<Finding>) {
    for c in commits {
        let short = &c.hash[..12.min(c.hash.len())];
        let code: Vec<&str> = c
            .changes
            .iter()
            .filter(|ch| !ch.path.starts_with("trace/") && !changes::ignored(&ch.path, ignore))
            .map(|ch| ch.path.as_str())
            .collect();
        if c.trace_log.is_none() && !code.is_empty() {
            out.push(Finding::warn("unlogged-commit", short, format!("\"{}\" changes {} file(s) without a log", c.subject, code.len())));
        }
        for ch in c.changes.iter().filter(|ch| ch.status != 'A') {
            if is_log_path(&ch.path).is_some() {
                out.push(Finding::error("log-rewritten", &ch.path, format!("sealed log {} in commit {short}", verb(ch.status))));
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
fn check_append_only(root: &Path, range: Option<&str>, out: &mut Vec<Finding>) {
    let path = "trace/events.tsv";
    let history = gitlog::removed_lines(root, Some(range.unwrap_or("HEAD")), path);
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
    let in_scope = p.events.iter().skip(first_event).filter(|e| e.kind == "seal");
    for seal in in_scope {
        let Some(log) = p.find(&seal.target) else { continue }; // validate reports this
        let Some(commit) = sealing.get(&log.id) else {
            out.push(Finding::error("log-uncommitted", &log.rel, "sealed but no commit adds this log"));
            continue;
        };
        let claimed: BTreeSet<String> = logfile::list(log.get("files").unwrap_or("")).into_iter().collect();
        let actual: BTreeSet<String> = commit
            .changes
            .iter()
            .filter(|ch| !ch.path.starts_with("trace/") && !changes::ignored(&ch.path, ignore))
            .map(|ch| format!("{} {} {}", ch.status, ch.path, ch.sha))
            .collect();
        let short = &commit.hash[..12];
        let missing: Vec<&String> = claimed.difference(&actual).collect();
        let extra: Vec<&String> = actual.difference(&claimed).collect();
        if !missing.is_empty() {
            out.push(Finding::error("log-diff", &log.rel, format!("claims changes not in commit {short}: {}", sample(&missing))));
        }
        if !extra.is_empty() {
            out.push(Finding::error("log-diff", &log.rel, format!("commit {short} has unlisted changes: {}", sample(&extra))));
        }
        if let Some(base) = log.get("base").filter(|b| *b != "-") {
            if !all.iter().any(|h| h.starts_with(base)) {
                out.push(Finding::warn("base-missing", &log.rel, format!("base {base} not in history (rebased?)")));
            }
        }
    }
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

/// Test claims need intact evidence; PASS needs a TESTED run before it.
fn check_evidence(root: &Path, scope: &[Event], p: &Project, out: &mut Vec<Finding>) {
    for e in scope {
        let at = format!("trace/events.tsv:{}", e.line);
        if matches!(e.kind.as_str(), "status" | "verdict" | "rollback") && p.seal(&e.target).is_none() {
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
        if e.kind == "verdict" && e.data.starts_with("PASS") {
            let last_run = p
                .events
                .iter()
                .take_while(|x| x.line < e.line)
                .filter(|x| x.kind == "status" && x.target == e.target)
                .last();
            if !last_run.is_some_and(|r| r.data.starts_with("TESTED")) {
                out.push(Finding::error("verdict-unbacked", &at, format!("PASS for {} without a preceding TESTED run", e.target)));
            }
        }
    }
}

fn check_untested(p: &Project, out: &mut Vec<Finding>) {
    for l in p.sealed_newest_first() {
        if p.status(&l.id) == "IMPLEMENTED" {
            out.push(Finding::warn("untested", &l.rel, format!("{} has no test run; `trace verify {}`", l.id, l.id)));
        }
    }
}
