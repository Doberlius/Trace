//! `trace/events.tsv`: the single append-only hash chain.
//!
//! Line: `hash \t prev \t time \t kind \t target \t data`.
//! `hash` = sha16 over the other five fields joined by tabs.
//! `prev` must name an earlier line (`-` only for the `init` event),
//! so forks produced by branch merges remain valid.

use crate::util::{now_utc, sha16};
use std::path::Path;

pub const HEADER: &str = "#hash\tprev\ttime\tkind\ttarget\tdata";
pub const ROOT: &str = "-";

#[derive(Debug, Clone)]
pub struct Event {
    pub line: usize,
    pub hash: String,
    pub prev: String,
    pub time: String,
    pub kind: String,
    pub target: String,
    pub data: String,
}

pub fn compute_hash(prev: &str, time: &str, kind: &str, target: &str, data: &str) -> String {
    sha16(format!("{prev}\t{time}\t{kind}\t{target}\t{data}").as_bytes())
}

/// Tabs and newlines would break the TSV; replace them with spaces.
fn clean(s: &str) -> String {
    s.replace(['\t', '\r', '\n'], " ")
}

/// Build a complete event line (without trailing newline).
pub fn format_line(prev: &str, time: &str, kind: &str, target: &str, data: &str) -> String {
    let (kind, target, data) = (clean(kind), clean(target), clean(data));
    let hash = compute_hash(prev, time, &kind, &target, &data);
    format!("{hash}\t{prev}\t{time}\t{kind}\t{target}\t{data}")
}

/// Parse lines. Malformed lines are returned as (line number, message).
pub fn parse(text: &str) -> (Vec<Event>, Vec<(usize, String)>) {
    let mut events = Vec::new();
    let mut bad = Vec::new();
    for (i, raw) in text.lines().enumerate() {
        let line = raw.trim_end_matches('\r');
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() != 6 {
            bad.push((i + 1, format!("expected 6 tab-separated fields, found {}", f.len())));
            continue;
        }
        events.push(Event {
            line: i + 1,
            hash: f[0].into(),
            prev: f[1].into(),
            time: f[2].into(),
            kind: f[3].into(),
            target: f[4].into(),
            data: f[5].into(),
        });
    }
    (events, bad)
}

/// Value of `key=value` inside an event's data field.
pub fn data_value<'a>(data: &'a str, key: &str) -> Option<&'a str> {
    data.split(' ').find_map(|kv| kv.strip_prefix(key)?.strip_prefix('='))
}

/// New file content holding only the header and the `init` event.
pub fn genesis(data: &str) -> String {
    format!("{HEADER}\n{}\n", format_line(ROOT, &now_utc(), "init", "-", data))
}

/// Append an event after the current head (last line). Returns the new event's hash.
pub fn append(path: &Path, kind: &str, target: &str, data: &str) -> std::io::Result<String> {
    let text = std::fs::read_to_string(path)?;
    let (events, _) = parse(&text);
    let prev = events.last().map(|e| e.hash.clone()).unwrap_or_else(|| ROOT.into());
    let line = format_line(&prev, &now_utc(), kind, target, data);
    let mut out = text;
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(&line);
    out.push('\n');
    std::fs::write(path, out)?;
    Ok(line[..16].to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_roundtrip() {
        let l = format_line("-", "2026-01-01T00:00:00Z", "init", "-", "a\tb");
        let (ev, bad) = parse(&format!("{HEADER}\n{l}\n"));
        assert!(bad.is_empty());
        assert_eq!(ev[0].data, "a b");
        assert_eq!(ev[0].hash, compute_hash("-", &ev[0].time, "init", "-", "a b"));
    }

    #[test]
    fn data_values() {
        assert_eq!(data_value("sha=abc evidence=x.txt", "evidence"), Some("x.txt"));
        assert_eq!(data_value("sha=abc", "nope"), None);
    }
}
