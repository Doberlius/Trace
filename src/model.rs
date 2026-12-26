//! In-memory view of a trace project: all logs plus the event chain.

use crate::events::{self, Event};
use crate::logfile;
use crate::util;
use std::cell::OnceCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// A log file. Its text is read on first use: listing thousands of logs (status, IDs,
/// MAIN.md) touches only file names and the event chain, not every file's content.
pub struct Log {
    pub id: String,
    pub thread: u32,
    pub step: u32,
    pub path: PathBuf,
    pub rel: String,
    text: OnceCell<String>,
    fields: OnceCell<Vec<(String, String)>>,
}

impl Log {
    pub fn text(&self) -> &str {
        self.text.get_or_init(|| util::normalize(&std::fs::read_to_string(&self.path).unwrap_or_default()))
    }
    pub fn fields(&self) -> &[(String, String)] {
        self.fields.get_or_init(|| logfile::frontmatter(self.text()).unwrap_or_default())
    }
    pub fn get(&self, key: &str) -> Option<&str> {
        self.fields().iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }
    pub fn title(&self) -> &str {
        self.get("title").unwrap_or("")
    }
    /// Who the draft belongs to (`trace log --owner`).
    pub fn owner(&self) -> Option<&str> {
        self.get("owner").filter(|o| !o.is_empty())
    }
    /// Seconds since the file was created (or last written, where that is all there is).
    pub fn age(&self) -> u64 {
        std::fs::metadata(&self.path)
            .and_then(|m| m.created().or_else(|_| m.modified()))
            .ok()
            .and_then(|t| t.elapsed().ok())
            .map_or(0, |d| d.as_secs())
    }
    /// A draft as messages name it, so an agent can tell whether it is its own.
    pub fn describe(&self) -> String {
        let owner = self.owner().map(|o| format!("owner {o}, ")).unwrap_or_default();
        format!("{} \"{}\" ({owner}{} old)", self.id, self.title(), util::short_age(self.age()))
    }
    /// Recorded hash of each file in `files`.
    pub fn file_hashes(&self) -> HashMap<String, String> {
        logfile::list(self.get("files").unwrap_or(""))
            .iter()
            .filter_map(|e| e.split_once(' ')?.1.rsplit_once(' '))
            .map(|(path, sha)| (path.to_string(), sha.to_string()))
            .collect()
    }
    /// Paths named in `files` (status and hash stripped).
    pub fn file_paths(&self) -> Vec<String> {
        logfile::list(self.get("files").unwrap_or(""))
            .iter()
            .filter_map(|e| {
                let (_, rest) = e.split_once(' ')?;
                let (path, _) = rest.rsplit_once(' ')?;
                Some(path.to_string())
            })
            .collect()
    }
}

pub struct Project {
    pub root: PathBuf,
    pub logs: Vec<Log>,
    pub events: Vec<Event>,
    /// Indexes built once at load, so per-log lookups stay O(1) with thousands of logs.
    by_id: HashMap<String, usize>,
    by_target: HashMap<String, Vec<usize>>,
}

impl Project {
    pub fn load(root: &Path) -> Project {
        let text = std::fs::read_to_string(root.join("trace/events.tsv")).unwrap_or_default();
        let (events, _) = events::parse(&text);
        let mut logs = Vec::new();
        for path in logfile::scan(root).logs {
            let stem = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            let Some((thread, step)) = logfile::parse_id(&stem) else { continue };
            logs.push(Log {
                id: stem,
                thread,
                step,
                rel: util::rel(root, &path),
                path,
                text: OnceCell::new(),
                fields: OnceCell::new(),
            });
        }
        logs.sort_by_key(|l| (l.thread, l.step));
        let by_id = logs.iter().enumerate().map(|(i, l)| (l.id.clone(), i)).collect();
        let mut by_target: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, e) in events.iter().enumerate() {
            by_target.entry(e.target.clone()).or_default().push(i);
        }
        Project { root: root.to_path_buf(), logs, events, by_id, by_target }
    }

    pub fn find(&self, id: &str) -> Option<&Log> {
        self.by_id.get(id).map(|&i| &self.logs[i])
    }

    pub fn events_for<'a>(&'a self, id: &'a str) -> impl Iterator<Item = &'a Event> + 'a {
        self.by_target.get(id).into_iter().flatten().map(move |&i| &self.events[i])
    }

    pub fn seal(&self, id: &str) -> Option<&Event> {
        let i = self.by_target.get(id)?.iter().copied().find(|&i| self.events[i].kind == "seal")?;
        Some(&self.events[i])
    }

    /// DRAFT, IMPLEMENTED, TESTED, FAILED, ROLLED_BACK. Facts only: old `verdict` events
    /// stay in the chain as history but do not change a log's status.
    pub fn status(&self, id: &str) -> String {
        let mut status = "DRAFT".to_string();
        for e in self.events_for(id) {
            let first = e.data.split(' ').next().unwrap_or("");
            status = match (e.kind.as_str(), first) {
                ("seal", _) => "IMPLEMENTED".into(),
                ("status", s) => s.into(),
                ("rollback", _) => "ROLLED_BACK".into(),
                _ => continue,
            };
        }
        status
    }

    /// The latest words of approval recorded with `trace approve`; none once rolled back.
    pub fn approval(&self, id: &str) -> Option<&str> {
        let e = self.by_target.get(id)?.iter().rev().map(|&i| &self.events[i]).find(|e| e.kind == "approval")?;
        (self.status(id) != "ROLLED_BACK").then(|| e.data.split_once("] note=").map_or("", |(_, note)| note))
    }

    /// Status for people to read: `APPROVED` is added next to it, it never replaces it.
    pub fn label(&self, id: &str) -> String {
        let mark = if self.approval(id).is_some() { " APPROVED" } else { "" };
        self.status(id) + mark
    }

    /// Index of the log's seal event in the chain (its position in time).
    pub fn seal_pos(&self, id: &str) -> Option<usize> {
        self.by_target.get(id)?.iter().copied().find(|&i| self.events[i].kind == "seal")
    }

    /// Sealed logs, most recently sealed first.
    pub fn sealed_newest_first(&self) -> Vec<&Log> {
        let mut v: Vec<(usize, &Log)> =
            self.logs.iter().filter_map(|l| Some((self.seal_pos(&l.id)?, l))).collect();
        v.sort_by_key(|(pos, _)| std::cmp::Reverse(*pos));
        v.into_iter().map(|(_, l)| l).collect()
    }

    pub fn drafts(&self) -> Vec<&Log> {
        self.logs.iter().filter(|l| self.seal(&l.id).is_none()).collect()
    }

    /// Highest thread number ever used (files or seal events); threads are never reused.
    pub fn max_thread(&self) -> u32 {
        let from_logs = self.logs.iter().map(|l| l.thread);
        let from_events = self
            .events
            .iter()
            .filter_map(|e| logfile::parse_id(&e.target).map(|(t, _)| t));
        let from_dirs = std::fs::read_dir(self.root.join("trace/logs"))
            .into_iter()
            .flatten()
            .filter_map(|e| logfile::parse_thread(&e.ok()?.file_name().to_string_lossy()));
        from_logs.chain(from_events).chain(from_dirs).max().unwrap_or(0)
    }

    pub fn max_step(&self, thread: u32) -> Option<u32> {
        let from_logs = self.logs.iter().filter(|l| l.thread == thread).map(|l| l.step);
        let from_events = self
            .events
            .iter()
            .filter_map(|e| logfile::parse_id(&e.target))
            .filter(|(t, _)| *t == thread)
            .map(|(_, n)| n);
        from_logs.chain(from_events).max()
    }
}
