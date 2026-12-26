//! Read-only commands: `trace show` and `trace history`.

use crate::model::{Log, Project};
use crate::util::{self, json_str};
use std::path::Path;

/// Files listed by `show`; the log file itself always has all of them.
const MAX_FILES: usize = 20;

pub fn run_show(root: &Path, id: &str, json: bool) -> i32 {
    let p = Project::load(root);
    let Some(log) = p.find(id) else {
        eprintln!("trace show: no log `{id}`");
        return 2;
    };
    let status = p.status(id);
    let commit = util::git(root, &["log", "-1", "--format=%h", "--diff-filter=A", "--", &log.rel])
        .map(|s| s.trim().to_string())
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "-".into());
    let events: Vec<_> = p.events_for(id).collect();
    if json {
        let fields: Vec<String> =
            log.fields().iter().map(|(k, v)| format!("{}:{}", json_str(k), json_str(v))).collect();
        let evs: Vec<String> = events
            .iter()
            .map(|e| {
                format!(
                    "{{\"time\":{},\"kind\":{},\"data\":{},\"hash\":{}}}",
                    json_str(&e.time),
                    json_str(&e.kind),
                    json_str(&e.data),
                    json_str(&e.hash)
                )
            })
            .collect();
        println!(
            "{{\"id\":{},\"path\":{},\"status\":{},\"commit\":{},\"fields\":{{{}}},\"text\":{},\"events\":[{}]}}",
            json_str(id),
            json_str(&log.rel),
            json_str(&status),
            json_str(&commit),
            fields.join(","),
            json_str(log.text()),
            evs.join(",")
        );
    } else {
        print!("{}", crate::logfile::shorten_files(log.text(), MAX_FILES));
        println!("status: {} | commit: {commit} | path: {}", p.label(id), log.rel);
        for e in events {
            println!("  {} {} {}", e.time, e.kind, e.data);
        }
    }
    0
}

pub fn run_history(root: &Path, thread: Option<&str>, file: Option<&str>, json: bool) -> i32 {
    let p = Project::load(root);
    if let Some(th) = thread {
        if crate::logfile::parse_thread(th).is_none() {
            eprintln!("trace history: `{th}` is not a thread (want log<T>)");
            return 2;
        }
    }
    let file = file.map(|f| f.replace('\\', "/").trim_start_matches("./").trim_end_matches('/').to_string());
    let mut rows: Vec<(usize, &Log)> = p
        .logs
        .iter()
        .filter(|l| thread.is_none_or(|th| th == format!("log{}", l.thread)))
        .filter(|l| {
            file.as_deref().is_none_or(|f| {
                l.file_paths().iter().any(|x| x == f || x.starts_with(&format!("{f}/")))
            })
        })
        .map(|l| {
            // Order by position of the seal event; drafts (no seal) are newest.
            let pos = p.events.iter().position(|e| e.kind == "seal" && e.target == l.id);
            (pos.unwrap_or(usize::MAX), l)
        })
        .collect();
    rows.sort_by(|a, b| b.0.cmp(&a.0).then((b.1.thread, b.1.step).cmp(&(a.1.thread, a.1.step))));

    let date = |id: &str| p.seal(id).map(|e| e.time[..10].to_string()).unwrap_or_else(|| "-".into());
    if json {
        let items: Vec<String> = rows
            .iter()
            .map(|(_, l)| {
                format!(
                    "{{\"id\":{},\"status\":{},\"date\":{},\"title\":{},\"approved\":{}}}",
                    json_str(&l.id),
                    json_str(&p.status(&l.id)),
                    json_str(&date(&l.id)),
                    json_str(l.title()),
                    p.approval(&l.id).map_or("null".into(), json_str)
                )
            })
            .collect();
        println!("[{}]", items.join(","));
    } else if rows.is_empty() {
        println!("no logs");
    } else {
        let labels: Vec<String> = rows.iter().map(|(_, l)| p.label(&l.id)).collect();
        let width = labels.iter().map(String::len).max().unwrap_or(0).max(14);
        for ((_, l), label) in rows.iter().zip(&labels) {
            println!("{:<9} {label:<width$} {:<10} {}", l.id, date(&l.id), l.title());
        }
    }
    0
}
