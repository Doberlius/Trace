//! `trace validate`: fast offline structure check. No git calls.

use crate::config::Config;
use crate::findings::{report, Finding};
use crate::logfile::{self, REF_FIELDS, REQUIRED};
use crate::{events, util};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

pub fn run(root: &Path, json: bool, strict: bool) -> i32 {
    report("validate", &check(root), json, strict)
}

/// What `trace commit` needs, in O(draft) instead of O(all logs): config, the event chain,
/// the draft in full, and any working-tree edit to an already committed record (one git call).
/// Sealed logs were checked when sealed; history is the audit's job.
pub fn check_commit(root: &Path, draft: &Path) -> Vec<Finding> {
    let mut out = Vec::new();
    let limits = check_config(root, &mut out);
    let seals = check_events(root, &mut out);
    check_logs(root, &limits, &seals, Some(draft), &mut out);
    let dirty = match util::git(root, &["status", "--porcelain=v1", "--untracked-files=no", "--", "trace/logs", "trace/snapshots", "trace/evidence", "trace/events.tsv"]) {
        Ok(d) => d,
        Err(e) => {
            out.push(Finding::error("git", "trace/", format!("could not check committed records: {e}")));
            return out;
        }
    };
    for line in dirty.lines() {
        let path = line.get(3..).unwrap_or("").trim_matches('"');
        if path == "trace/events.tsv" {
            continue; // the chain itself was just verified
        }
        let what = if path.starts_with("trace/logs/") { "sealed log" } else { "sealed record" };
        out.push(Finding::error("seal-mismatch", path, format!("{what} changed in the working tree; restore it with `git checkout -- {path}`")));
    }
    out
}

/// All structural findings for the project at `root`.
pub fn check(root: &Path) -> Vec<Finding> {
    let mut out = Vec::new();
    let limits = check_config(root, &mut out);
    let seals = check_events(root, &mut out);
    check_logs(root, &limits, &seals, None, &mut out);
    check_snapshots(root, &mut out);
    check_size(root, "MAIN.md", limits.main, true, &mut out);
    let snaps = root.join("trace").join("snapshots");
    if let Ok(rd) = fs::read_dir(&snaps) {
        let mut files: Vec<_> = rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
        files.sort();
        for f in files.iter().filter(|f| f.extension().is_some_and(|x| x == "md")) {
            check_size(root, &util::rel(root, f), limits.snapshot, false, &mut out);
        }
    }
    out
}

struct Limits {
    main: usize,
    log: usize,
    snapshot: usize,
}

fn check_config(root: &Path, out: &mut Vec<Finding>) -> Limits {
    let mut limits = Limits { main: 60, log: 40, snapshot: 80 };
    let path = "trace/config";
    let cfg = match fs::read_to_string(root.join(path)).map_err(|e| e.to_string()) {
        Ok(t) => Config::parse(&t),
        Err(e) => Err(e),
    };
    match cfg {
        Err(e) => out.push(Finding::error("config", path, e)),
        Ok(c) => {
            for (key, slot) in [
                ("limit.main", &mut limits.main),
                ("limit.log", &mut limits.log),
                ("limit.snapshot", &mut limits.snapshot),
            ] {
                match c.number(key, *slot) {
                    Ok(n) => *slot = n,
                    Err(e) => out.push(Finding::error("config", path, e)),
                }
            }
            for key in ["evidence.max_lines", "test.timeout"] {
                match c.number(key, 1) {
                    Ok(0) => out.push(Finding::error("config", path, format!("{key} must be greater than 0"))),
                    Ok(_) => {}
                    Err(e) => out.push(Finding::error("config", path, e)),
                }
            }
            if c.get("version").is_none() {
                out.push(Finding::error("config", path, "missing `version`"));
            }
        }
    }
    limits
}

/// Seal info per log id: (hashes sealed, line of first seal).
type Seals = HashMap<String, Vec<String>>;

fn check_events(root: &Path, out: &mut Vec<Finding>) -> Seals {
    let path = "trace/events.tsv";
    let mut seals = Seals::new();
    let text = match fs::read_to_string(root.join(path)) {
        Ok(t) => t,
        Err(e) => {
            out.push(Finding::error("events-missing", path, e.to_string()));
            return seals;
        }
    };
    if text.lines().next().map(|l| l.trim_end_matches('\r')) != Some(events::HEADER) {
        out.push(Finding::error("events-header", path, "first line must be the header"));
    }
    let (evs, bad) = events::parse(&text);
    for (line, msg) in bad {
        out.push(Finding::error("events-format", format!("{path}:{line}"), msg));
    }
    let mut seen: HashSet<&str> = HashSet::new();
    let mut roots = 0;
    for e in &evs {
        let at = format!("{path}:{}", e.line);
        let expect = events::compute_hash(&e.prev, &e.time, &e.kind, &e.target, &e.data);
        if e.hash != expect {
            out.push(Finding::error("chain-hash", &at, "hash does not match content (line edited?)"));
        }
        if !valid_time(&e.time) {
            out.push(Finding::error("events-time", &at, format!("bad time `{}`", e.time)));
        }
        if e.prev == events::ROOT {
            roots += 1;
            if e.kind != "init" || roots > 1 {
                out.push(Finding::error("chain-root", &at, "only one `init` event may start the chain"));
            }
        } else if !seen.contains(e.prev.as_str()) {
            out.push(Finding::error("chain-prev", &at, format!("prev `{}` is not an earlier event", e.prev)));
        }
        if !seen.insert(&e.hash) {
            out.push(Finding::error("chain-dup", &at, format!("duplicate event hash `{}`", e.hash)));
        }
        if e.kind == "seal" {
            if logfile::parse_id(&e.target).is_none() {
                out.push(Finding::error("seal-target", &at, format!("`{}` is not a log id", e.target)));
            }
            let sha = events::data_value(&e.data, "sha").unwrap_or("").to_string();
            seals.entry(e.target.clone()).or_default().push(sha);
        }
    }
    if roots == 0 && !evs.is_empty() {
        out.push(Finding::error("chain-root", path, "no `init` event"));
    }
    seals
}

/// `YYYY-MM-DDTHH:MM:SSZ`
fn valid_time(t: &str) -> bool {
    let b = t.as_bytes();
    b.len() == 20
        && b.iter().enumerate().all(|(i, c)| match i {
            4 | 7 => *c == b'-',
            10 => *c == b'T',
            13 | 16 => *c == b':',
            19 => *c == b'Z',
            _ => c.is_ascii_digit(),
        })
}

/// `only`: check just this file in depth; the other logs contribute their ids (from file
/// names, no reads), which is enough for references, duplicates and orphan seals.
fn check_logs(root: &Path, limits: &Limits, seals: &Seals, only: Option<&Path>, out: &mut Vec<Finding>) {
    let scan = logfile::scan(root);
    for s in &scan.stray {
        out.push(Finding::warn("log-stray", util::rel(root, s), "not a log file in a thread folder"));
    }
    let mut ids: HashMap<String, String> = HashMap::new();
    let mut refs: Vec<(String, String, String)> = Vec::new(); // (path, field, ref)
    if let Some(only) = only {
        for p in scan.logs.iter().filter(|p| p.as_path() != only) {
            let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            ids.insert(stem, util::rel(root, p));
        }
    }

    for p in scan.logs.iter().filter(|p| only.is_none_or(|o| p.as_path() == o)) {
        let at = util::rel(root, p);
        let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let dir = p
            .parent()
            .and_then(|d| d.file_name())
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        match logfile::parse_id(&stem) {
            Some((t, _)) if dir == format!("log{t}") => {}
            _ => out.push(Finding::error("log-path", &at, "expected trace/logs/log<T>/log<T>.<N>.md")),
        }
        let text = match fs::read_to_string(p) {
            Ok(t) => util::normalize(&t),
            Err(e) => {
                out.push(Finding::error("log-read", &at, e.to_string()));
                continue;
            }
        };
        let lines = logfile::prose_lines(&text);
        if lines > limits.log {
            out.push(Finding::error("size-limit", &at, format!("{lines} lines > limit {}", limits.log)));
        }

        match seals.get(&stem).map(Vec::as_slice) {
            None | Some([]) => out.push(Finding::warn("unsealed", &at, "draft: not sealed yet")),
            Some([sha]) => {
                if *sha != util::sha16(text.as_bytes()) {
                    out.push(Finding::error("seal-mismatch", &at, "content changed after sealing"));
                }
            }
            Some(_) => out.push(Finding::error("seal-dup", &at, "sealed more than once")),
        }

        let fm = match logfile::frontmatter(&text) {
            Ok(fm) => fm,
            Err(e) => {
                out.push(Finding::error("log-frontmatter", &at, e));
                continue;
            }
        };
        let get = |k: &str| fm.iter().find(|(key, _)| key == k).map(|(_, v)| v.as_str());
        for k in REQUIRED {
            if get(k).is_none() {
                out.push(Finding::error("log-field", &at, format!("missing `{k}`")));
            }
        }
        if let Some(id) = get("id") {
            if id != stem {
                out.push(Finding::error("log-id", &at, format!("id `{id}` does not match file name")));
            }
            if let Some(prev) = ids.insert(id.to_string(), at.clone()) {
                out.push(Finding::error("log-dup", &at, format!("id `{id}` also used by {prev}")));
            }
        }
        if let Some(th) = get("thread") {
            if th != dir || logfile::parse_thread(th).is_none() {
                out.push(Finding::error("log-thread", &at, format!("thread `{th}` does not match folder `{dir}`")));
            }
        }
        if let Some(files) = get("files") {
            for f in logfile::list(files).iter().filter(|f| !logfile::valid_file_entry(f)) {
                out.push(Finding::error("log-files", &at, format!("bad entry `{f}` (want `A|M|D path sha|-`)")));
            }
        }
        for field in REF_FIELDS {
            for r in get(field).map(logfile::ids).unwrap_or_default() {
                refs.push((at.clone(), field.to_string(), r));
            }
        }
    }

    for (at, field, r) in refs {
        if logfile::parse_id(&r).is_none() {
            out.push(Finding::error("log-ref", &at, format!("{field}: `{r}` is not a log id")));
        } else if !ids.contains_key(&r) {
            out.push(Finding::error("log-ref", &at, format!("{field}: `{r}` does not exist")));
        }
    }
    let mut orphan: Vec<&String> = seals.keys().filter(|id| !ids.contains_key(*id)).collect();
    orphan.sort();
    for id in orphan {
        out.push(Finding::error("seal-missing", "trace/events.tsv", format!("sealed log `{id}` has no file")));
    }
}

fn check_size(root: &Path, rel: &str, limit: usize, required: bool, out: &mut Vec<Finding>) {
    match fs::read_to_string(root.join(rel)) {
        Ok(t) => {
            let n = t.lines().count();
            if n > limit {
                out.push(Finding::error("size-limit", rel, format!("{n} lines > limit {limit}")));
            }
        }
        Err(_) if required => out.push(Finding::error("missing", rel, "file not found")),
        Err(_) => {}
    }
}

/// Sealed snapshots are immutable like logs; drafts are a warning.
fn check_snapshots(root: &Path, out: &mut Vec<Finding>) {
    let text = fs::read_to_string(root.join("trace/events.tsv")).unwrap_or_default();
    let mut seals: HashMap<String, Vec<String>> = HashMap::new();
    for e in events::parse(&text).0.into_iter().filter(|e| e.kind == "snapshot") {
        let sha = events::data_value(&e.data, "sha").unwrap_or("").to_string();
        seals.entry(e.target).or_default().push(sha);
    }
    let files = crate::cmd_snapshot::files(root);
    for (id, path) in &files {
        let at = util::rel(root, path);
        match seals.get(id).map(Vec::as_slice) {
            None | Some([]) => out.push(Finding::warn("unsealed", &at, "snapshot draft: run `trace snapshot --commit`")),
            Some([sha]) => {
                if util::file_sha16(path).ok().as_deref() != Some(sha.as_str()) {
                    out.push(Finding::error("seal-mismatch", &at, "snapshot changed after sealing"));
                }
            }
            Some(_) => out.push(Finding::error("seal-dup", &at, "snapshot sealed more than once")),
        }
    }
    let mut missing: Vec<&String> = seals.keys().filter(|id| !files.iter().any(|(f, _)| f == *id)).collect();
    missing.sort();
    for id in missing {
        out.push(Finding::error("seal-missing", "trace/events.tsv", format!("sealed snapshot `{id}` has no file")));
    }
}
