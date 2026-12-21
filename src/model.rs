//! In-memory view of a trace project: all logs plus the event chain.

use crate::events::{self, Event};
use crate::logfile;
use crate::util;
use std::path::{Path, PathBuf};

pub struct Log {
    pub id: String,
    pub thread: u32,
    pub step: u32,
    pub path: PathBuf,
    pub rel: String,
    pub text: String,
    pub fields: Vec<(String, String)>,
}

impl Log {
    pub fn get(&self, key: &str) -> Option<&str> {
        self.fields.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }
    pub fn title(&self) -> &str {
        self.get("title").unwrap_or("")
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
}

impl Project {
    pub fn load(root: &Path) -> Project {
        let text = std::fs::read_to_string(root.join("trace/events.tsv")).unwrap_or_default();
        let (events, _) = events::parse(&text);
        let mut logs = Vec::new();
        for path in logfile::scan(root).logs {
            let stem = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            let Some((thread, step)) = logfile::parse_id(&stem) else { continue };
            let text = util::normalize(&std::fs::read_to_string(&path).unwrap_or_default());
            let fields = logfile::frontmatter(&text).unwrap_or_default();
            logs.push(Log { id: stem, thread, step, rel: util::rel(root, &path), path, text, fields });
        }
        logs.sort_by_key(|l| (l.thread, l.step));
        Project { root: root.to_path_buf(), logs, events }
    }

    pub fn find(&self, id: &str) -> Option<&Log> {
        self.logs.iter().find(|l| l.id == id)
    }

    pub fn events_for<'a>(&'a self, id: &'a str) -> impl Iterator<Item = &'a Event> + 'a {
        self.events.iter().filter(move |e| e.target == id)
    }

    pub fn seal(&self, id: &str) -> Option<&Event> {
        self.events.iter().find(|e| e.kind == "seal" && e.target == id)
    }

    /// DRAFT, IMPLEMENTED, TESTED, FAILED, VERIFIED, NEEDS_REVISION, REJECTED, ROLLED_BACK.
    pub fn status(&self, id: &str) -> String {
        let mut status = "DRAFT".to_string();
        for e in self.events_for(id) {
            let first = e.data.split(' ').next().unwrap_or("");
            status = match (e.kind.as_str(), first) {
                ("seal", _) => "IMPLEMENTED".into(),
                ("status", s) => s.into(),
                ("verdict", "PASS") => "VERIFIED".into(),
                ("verdict", v) => v.into(),
                ("rollback", _) => "ROLLED_BACK".into(),
                _ => continue,
            };
        }
        status
    }

    /// Index of the log's seal event in the chain (its position in time).
    pub fn seal_pos(&self, id: &str) -> Option<usize> {
        self.events.iter().position(|e| e.kind == "seal" && e.target == id)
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
