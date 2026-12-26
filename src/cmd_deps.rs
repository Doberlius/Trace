//! `trace deps` (a log's place in the graph) and `trace regression` (what to re-check
//! before touching files). Both are read-only.

use crate::changes;
use crate::cmd_log::{load_config, usage_err};
use crate::logfile::{self, REF_FIELDS};
use crate::model::{Log, Project};
use crate::util::{self, json_str};
use std::collections::{BTreeSet, HashMap};
use std::path::Path;

const RISKY: &[&str] = &["FAILED"];
const MAX_LOGS: usize = 5;
/// Characters of an approval's words shown by `regression`; `trace show` has all of them.
const MAX_WORDS: usize = 120;
const MAX_COCHANGE: usize = 3;
const HISTORY_DEPTH: &str = "--max-count=1000";

fn refs(l: &Log, field: &str) -> Vec<String> {
    logfile::ids(l.get(field).unwrap_or(""))
}

// ---------- trace deps ----------

pub fn run_deps(root: &Path, id: &str, json: bool) -> i32 {
    let p = Project::load(root);
    let Some(log) = p.find(id) else {
        return usage_err("deps", format!("no log `{id}`"));
    };
    // Forward edges from this log, reverse edges from every other log.
    let reverse_name = |f: &str| match f {
        "depends" => "dependents",
        "supersedes" => "superseded-by",
        _ => "related-by",
    };
    let mut rows: Vec<(String, Vec<String>)> = REF_FIELDS.iter().map(|f| (f.to_string(), refs(log, f))).collect();
    for f in REF_FIELDS {
        let back: Vec<String> =
            p.logs.iter().filter(|o| refs(o, f).iter().any(|r| r == id)).map(|o| o.id.clone()).collect();
        rows.push((reverse_name(f).to_string(), back));
    }
    let thread: Vec<String> =
        p.logs.iter().filter(|o| o.thread == log.thread && o.id != id).map(|o| o.id.clone()).collect();
    rows.push(("same-thread".into(), thread));

    if json {
        let fields: Vec<String> = rows
            .iter()
            .map(|(k, v)| {
                let items: Vec<String> = v.iter().map(|x| json_str(x)).collect();
                format!("{}:[{}]", json_str(k), items.join(","))
            })
            .collect();
        println!(
            "{{\"id\":{},\"status\":{},\"title\":{},{}}}",
            json_str(id),
            json_str(&p.status(id)),
            json_str(log.title()),
            fields.join(",")
        );
        return 0;
    }
    println!("{id} {}: {}", p.label(id), log.title());
    for (name, ids) in rows.iter().filter(|(_, v)| !v.is_empty()) {
        let shown: Vec<String> = ids.iter().map(|x| format!("{x} {}", p.label(x))).collect();
        println!("  {name}: {}", shown.join(", "));
    }
    if rows.iter().all(|(_, v)| v.is_empty()) {
        println!("  no links");
    }
    0
}

// ---------- trace regression ----------

struct FileRisk {
    path: String,
    logs: Vec<String>, // "id STATUS [fix] title", newest first
    total: usize,
    open: Vec<String>,
    approved: Vec<String>, // "id: what the person said", newest first
    cochange: Vec<(String, usize)>,
    tests: BTreeSet<String>,
    test_files: Vec<String>,
}

fn clean_path(p: &str) -> String {
    p.replace('\\', "/").trim_start_matches("./").trim_end_matches('/').to_string()
}

fn matches(file: &str, query: &str) -> bool {
    file == query || file.starts_with(&format!("{query}/"))
}

/// Whole words only, so "regression" or "prefix" in a title is not a fix.
fn is_fix(title: &str) -> bool {
    const WORDS: &[&str] = &["fix", "fixes", "fixed", "fixing", "bug", "bugs", "bugfix", "hotfix", "revert", "reverts", "reverted", "regressed"];
    let t = title.to_ascii_lowercase();
    // `trace rollback` titles its log "Rollback logT.N: ..."; a feature named "rollback" is not a fix.
    t.starts_with("rollback log") || t.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| WORDS.contains(&w))
}

/// Commits as lists of paths (newest 1000 commits), for co-change counting.
fn commit_files(root: &Path, ignore: &[&str]) -> Vec<Vec<String>> {
    let prefix = util::repo_info(root).prefix;
    let out = util::git(
        root,
        &["-c", "core.quotepath=off", "log", HISTORY_DEPTH, "--no-renames", "--name-only", "--format=%x01",
          // A baseline adds every existing file at once; that is not files changing together.
          "--invert-grep", "--grep=^Trace-Log: baseline$", "--", "."],
    )
    .unwrap_or_else(|e| {
        if changes::head(root) != "-" {
            eprintln!("trace regression: could not read git history, co-changes are missing: {e}");
        }
        String::new()
    });
    out.split('\u{1}')
        .map(|chunk| {
            chunk
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(|l| l.strip_prefix(prefix.as_str()).unwrap_or(l).to_string())
                .filter(|l| !l.starts_with("trace/") && !changes::ignored(l, ignore))
                .collect::<Vec<_>>()
        })
        .filter(|c| !c.is_empty())
        .collect()
}

pub fn run_regression(root: &Path, files: &[String], json: bool) -> i32 {
    let cfg = match load_config(root) {
        Ok(c) => c,
        Err(e) => return usage_err("regression", e),
    };
    let ignore = cfg.all("ignore");
    let queries: Vec<String> = if files.is_empty() {
        match changes::list(root, &ignore) {
            Ok(c) if !c.is_empty() => c.into_iter().map(|(_, path)| path).collect(),
            Err(e) => return usage_err("regression", format!("could not read changes: {e}")),
            _ => return usage_err("regression", "name the files you are about to change (or have uncommitted changes)".into()),
        }
    } else {
        files.iter().map(|f| clean_path(f)).collect()
    };

    let p = Project::load(root);
    let sealed = p.sealed_newest_first();
    let history = commit_files(root, &ignore);
    let mut risks = Vec::new();
    for q in &queries {
        let touching: Vec<&&Log> =
            sealed.iter().filter(|l| l.file_paths().iter().any(|f| matches(f, q))).collect();
        let logs = touching
            .iter()
            .take(MAX_LOGS)
            .map(|l| {
                let fix = if is_fix(l.title()) { " fix" } else { "" };
                format!("{} {}{fix}: {}", l.id, p.label(&l.id), l.title())
            })
            .collect();
        let open = touching
            .iter()
            .filter(|l| RISKY.contains(&p.status(&l.id).as_str()))
            .map(|l| format!("{} {}", l.id, p.status(&l.id)))
            .collect();
        // From every log on the file, not only the few listed above.
        let approved = touching
            .iter()
            .filter_map(|l| {
                let words = p.approval(&l.id)?;
                let more = if words.chars().count() > MAX_WORDS { "..." } else { "" };
                Some(format!("{}: {}{more}", l.id, words.chars().take(MAX_WORDS).collect::<String>()))
            })
            .collect();
        let mut counts: HashMap<&str, usize> = HashMap::new();
        for commit in history.iter().filter(|c| c.iter().any(|f| matches(f, q))) {
            for f in commit.iter().filter(|f| !matches(f, q)) {
                *counts.entry(f.as_str()).or_default() += 1;
            }
        }
        let mut cochange: Vec<(String, usize)> = counts.into_iter().map(|(f, n)| (f.to_string(), n)).collect();
        cochange.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        let tests: BTreeSet<String> =
            touching.iter().flat_map(|l| logfile::list(l.get("tests").unwrap_or(""))).collect();
        let test_files: Vec<String> =
            cochange.iter().filter(|(f, _)| f.contains("test")).take(MAX_COCHANGE).map(|(f, _)| f.clone()).collect();
        cochange.truncate(MAX_COCHANGE);
        risks.push(FileRisk { path: q.clone(), logs, total: touching.len(), open, approved, cochange, tests, test_files });
    }

    if json {
        let items: Vec<String> = risks
            .iter()
            .map(|r| {
                let arr = |v: &[String]| v.iter().map(|x| json_str(x)).collect::<Vec<_>>().join(",");
                let co: Vec<String> = r.cochange.iter().map(|(f, n)| format!("{{\"path\":{},\"count\":{n}}}", json_str(f))).collect();
                let tests: Vec<String> = r.tests.iter().cloned().collect();
                format!(
                    "{{\"path\":{},\"logs\":[{}],\"total_logs\":{},\"open_issues\":[{}],\"approved\":[{}],\"changes_with\":[{}],\"tests\":[{}],\"test_files\":[{}]}}",
                    json_str(&r.path),
                    arr(&r.logs),
                    r.total,
                    arr(&r.open),
                    arr(&r.approved),
                    co.join(","),
                    arr(&tests),
                    arr(&r.test_files)
                )
            })
            .collect();
        println!("[{}]", items.join(","));
        return 0;
    }
    let mut all_tests = BTreeSet::new();
    for r in &risks {
        println!("{}", r.path);
        if r.logs.is_empty() && r.cochange.is_empty() {
            println!("  no history: new file or never logged");
            continue;
        }
        if !r.logs.is_empty() {
            let more = r.total.saturating_sub(MAX_LOGS);
            let more = if more > 0 { format!(" (+{more} older)") } else { String::new() };
            println!("  logs: {}{more}", r.logs.join("; "));
        }
        if !r.open.is_empty() {
            println!("  open issues: {}", r.open.join(", "));
        }
        if !r.approved.is_empty() {
            let more = r.approved.len().saturating_sub(MAX_LOGS);
            let more = if more > 0 { format!(" (+{more} older)") } else { String::new() };
            println!("  approved by a person: {}{more}", r.approved[..r.approved.len().min(MAX_LOGS)].join("; "));
        }
        if !r.cochange.is_empty() {
            let co: Vec<String> = r.cochange.iter().map(|(f, n)| format!("{f} ({n})")).collect();
            println!("  changes with: {}", co.join(", "));
        }
        if !r.tests.is_empty() {
            println!("  tests: {}", r.tests.iter().cloned().collect::<Vec<_>>().join(", "));
        }
        if !r.test_files.is_empty() {
            println!("  test files: {}", r.test_files.join(", "));
        }
        all_tests.extend(r.tests.iter().cloned());
    }
    if !all_tests.is_empty() {
        println!("tests used before: {}", all_tests.into_iter().collect::<Vec<_>>().join(", "));
    }
    0
}

#[cfg(test)]
mod tests {
    use super::is_fix;

    #[test]
    fn fix_words_are_whole_words() {
        assert!(is_fix("Fix parser crash") && is_fix("hotfix: login") && is_fix("Rollback log1.2: x"));
        assert!(!is_fix("Milestone 5: regression, deps, snapshot") && !is_fix("Add prefix trie") && !is_fix("debugger"));
        assert!(!is_fix("Milestone 6: rollback"));
        assert!(is_fix("Fixing login") && is_fix("Reverted cache") && is_fix("Parser regressed"));
    }
}
