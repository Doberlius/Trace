//! Log files: `trace/logs/log<T>/log<T>.<N>.md` with a `key: value` frontmatter.

use std::path::{Path, PathBuf};

pub const REQUIRED: &[&str] = &[
    "id", "title", "thread", "version", "base", "depends", "supersedes", "related", "files",
    "tests",
];
pub const REF_FIELDS: &[&str] = &["depends", "supersedes", "related"];

/// `log<T>.<N>` -> (T, N).
pub fn parse_id(s: &str) -> Option<(u32, u32)> {
    let (t, n) = s.strip_prefix("log")?.split_once('.')?;
    let digits = |x: &str| !x.is_empty() && x.bytes().all(|b| b.is_ascii_digit());
    if !digits(t) || !digits(n) {
        return None;
    }
    Some((t.parse().ok()?, n.parse().ok()?))
}

/// `log<T>` -> T.
pub fn parse_thread(s: &str) -> Option<u32> {
    let t = s.strip_prefix("log")?;
    if t.is_empty() || !t.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    t.parse().ok()
}

/// Heading of the changed-file list, one `- <entry>` per line, at the end of a log.
/// Logs from builds before 0.4.0 keep the list in a `files:` frontmatter line instead.
const FILES: &str = "## Files";

/// Line range [start, end) of the `## Files` section, heading included.
pub fn files_section(text: &str) -> Option<(usize, usize)> {
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.iter().rposition(|l| l.trim_end() == FILES)?;
    let entries = lines[start + 1..].iter().take_while(|l| l.starts_with("- ")).count();
    Some((start, start + 1 + entries))
}

/// Ordered fields, with `files` taken from either place it can be stored.
pub fn frontmatter(text: &str) -> Result<Vec<(String, String)>, String> {
    let mut fields = header(text)?;
    if !fields.iter().any(|(k, _)| k == "files") {
        if let Some((start, end)) = files_section(text) {
            let entries: Vec<&str> = text.lines().take(end).skip(start + 1).map(|l| l[2..].trim_end()).collect();
            fields.push(("files".into(), render_list(&entries)));
        }
    }
    Ok(fields)
}

/// Replace a draft's file list where it is stored; append the section when it is missing.
pub fn set_files(text: &str, entries: &[String]) -> String {
    if header(text).is_ok_and(|f| f.iter().any(|(k, _)| k == "files")) {
        return set_field(text, "files", &render_list(entries));
    }
    let lines: Vec<&str> = text.lines().collect();
    let (start, end) = files_section(text).unwrap_or((lines.len(), lines.len()));
    let mut out: Vec<String> = lines[..start].iter().map(|l| l.to_string()).collect();
    out.push(FILES.into());
    out.extend(entries.iter().map(|e| format!("- {e}")));
    out.extend(lines[end..].iter().map(|l| l.to_string()));
    out.join("\n") + "\n"
}

/// Lines a person wrote or reads as prose: everything but the generated file list.
pub fn prose_lines(text: &str) -> usize {
    text.lines().count() - files_section(text).map_or(0, |(start, end)| end - start)
}

/// The text with at most `max` file entries shown, for terminals and context windows.
pub fn shorten_files(text: &str, max: usize) -> String {
    let more = |n: usize| format!("... +{} more", n - max);
    let section = files_section(text);
    let mut out = String::new();
    let mut in_header = true;
    for (i, line) in text.lines().enumerate() {
        in_header = in_header && (i == 0 || line != "---");
        if let Some((start, end)) = section.filter(|(s, e)| i > s + max && i < *e) {
            if i == start + max + 1 && end - start - 1 > max {
                out.push_str(&format!("- {}\n", more(end - start - 1)));
            }
            continue;
        }
        match line.strip_prefix("files: ").filter(|_| in_header).map(list) {
            Some(items) if items.len() > max => {
                out.push_str(&format!("files: [{}, {}]\n", items[..max].join(", "), more(items.len())));
            }
            _ => {
                out.push_str(line);
                out.push('\n');
            }
        }
    }
    out
}

/// Text must start with a `---` line and contain a closing `---`.
fn header(text: &str) -> Result<Vec<(String, String)>, String> {
    let mut lines = text.lines();
    if lines.next().map(str::trim_end) != Some("---") {
        return Err("missing opening `---`".into());
    }
    let mut fields = Vec::new();
    for line in lines {
        let line = line.trim_end();
        if line == "---" {
            return Ok(fields);
        }
        let (k, v) = line
            .split_once(':')
            .ok_or_else(|| format!("frontmatter line without `:`: `{line}`"))?;
        fields.push((k.trim().to_string(), v.trim().to_string()));
    }
    Err("missing closing `---`".into())
}

/// Replace one frontmatter field's value (drafts only; sealed logs are immutable).
/// A missing key is added at the end of the frontmatter.
pub fn set_field(text: &str, key: &str, value: &str) -> String {
    let prefix = format!("{key}:");
    let mut in_fm = false;
    let mut done = false;
    let mut out = String::with_capacity(text.len() + key.len() + value.len() + 3);
    for (i, line) in text.lines().enumerate() {
        let fence = line.trim_end() == "---";
        if fence && i > 0 && in_fm && !done {
            out.push_str(&format!("{key}: {value}\n"));
            done = true;
        }
        if fence {
            in_fm = i == 0;
        }
        if in_fm && !done && line.starts_with(&prefix) {
            out.push_str(&format!("{key}: {value}"));
            done = true;
        } else {
            out.push_str(line);
        }
        out.push('\n');
    }
    out
}

/// Drop a frontmatter field (drafts only).
pub fn remove_field(text: &str, key: &str) -> String {
    let prefix = format!("{key}:");
    let mut fences = 0;
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        fences += usize::from(line.trim_end() == "---");
        if fences != 1 || !line.starts_with(&prefix) {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

/// `[a, b]` -> ["a", "b"]. Items are separated by `, ` (comma + space) so that
/// commands and paths may contain bare commas. A bare value is a one-element list.
pub fn list(v: &str) -> Vec<String> {
    split_list(v, ", ")
}

/// Log-id lists (`depends` etc.): ids never contain commas, so any comma separates.
pub fn ids(v: &str) -> Vec<String> {
    split_list(v, ",")
}

/// Split on `sep` outside double quotes. A quoted item (`"a, b"`) keeps its separators;
/// `\"` and `\\` escape inside quotes. Unquoted lists parse exactly as before.
fn split_list(v: &str, sep: &str) -> Vec<String> {
    let v = v.trim();
    let inner = v.strip_prefix('[').and_then(|x| x.strip_suffix(']')).unwrap_or(v);
    let mut items = Vec::new();
    let (mut cur, mut quoted, mut in_q) = (String::new(), false, false);
    let mut rest = inner;
    while let Some(c) = rest.chars().next() {
        if in_q {
            if c == '\\' && rest.len() > 1 {
                let next = rest[1..].chars().next().unwrap_or('\\');
                cur.push(next);
                rest = &rest[1 + next.len_utf8()..];
                continue;
            }
            if c == '"' {
                in_q = false;
            } else {
                cur.push(c);
            }
        } else if c == '"' && cur.trim().is_empty() {
            cur.clear();
            in_q = true;
            quoted = true;
        } else if rest.starts_with(sep) {
            push_item(&mut items, &cur, quoted);
            cur.clear();
            quoted = false;
            rest = &rest[sep.len()..];
            continue;
        } else {
            cur.push(c);
        }
        rest = &rest[c.len_utf8()..];
    }
    push_item(&mut items, &cur, quoted);
    items
}

fn push_item(items: &mut Vec<String>, cur: &str, quoted: bool) {
    let item = if quoted { cur.to_string() } else { cur.trim().to_string() };
    if !item.is_empty() {
        items.push(item);
    }
}

/// One list item as written: quoted only when it contains `, ` or a quote.
pub fn quote_item(s: &str) -> String {
    if s.contains(", ") || s.contains('"') || s.starts_with(' ') || s.ends_with(' ') {
        format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
    } else {
        s.to_string()
    }
}

/// `[a, b]` with items quoted as needed.
pub fn render_list<S: AsRef<str>>(items: &[S]) -> String {
    let v: Vec<String> = items.iter().map(|s| quote_item(s.as_ref())).collect();
    format!("[{}]", v.join(", "))
}

/// A `files` entry: `<A|M|D> <path> <sha12|->`. Paths may contain spaces.
pub fn valid_file_entry(e: &str) -> bool {
    let mut parts = e.split(' ');
    let status = parts.next().unwrap_or("");
    let rest: Vec<&str> = parts.collect();
    if !matches!(status, "A" | "M" | "D") || rest.len() < 2 {
        return false;
    }
    let sha = rest[rest.len() - 1];
    sha == "-" || (sha.len() >= 7 && sha.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// Every `.md` file one level under each `trace/logs/*` directory, plus stray files.
pub struct Scan {
    pub logs: Vec<PathBuf>,
    pub stray: Vec<PathBuf>,
}

pub fn scan(root: &Path) -> Scan {
    let mut logs = Vec::new();
    let mut stray = Vec::new();
    let base = root.join("trace").join("logs");
    for entry in read_sorted(&base) {
        if entry.is_dir() {
            for f in read_sorted(&entry) {
                if f.extension().is_some_and(|x| x == "md") && f.is_file() {
                    logs.push(f);
                } else if !is_keep(&f) {
                    stray.push(f);
                }
            }
        } else if !is_keep(&entry) {
            stray.push(entry);
        }
    }
    Scan { logs, stray }
}

fn is_keep(p: &Path) -> bool {
    p.file_name().is_some_and(|n| n == ".gitkeep")
}

fn read_sorted(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| rd.filter_map(|e| e.ok().map(|e| e.path())).collect())
        .unwrap_or_default();
    v.sort();
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids() {
        assert_eq!(parse_id("log1.8"), Some((1, 8)));
        assert_eq!(parse_id("log12.30"), Some((12, 30)));
        for bad in ["log1", "log.1", "logx.1", "lg1.1", "log1.", "log1.2.3"] {
            assert_eq!(parse_id(bad), None, "{bad}");
        }
        assert_eq!(parse_thread("log4"), Some(4));
        assert_eq!(parse_thread("log4.1"), None);
    }

    #[test]
    fn frontmatter_and_lists() {
        let fm = frontmatter("---\nid: log1.1\ndepends: [log1.0, log2.3]\n---\nbody").unwrap();
        assert_eq!(fm[0], ("id".into(), "log1.1".into()));
        assert_eq!(list(&fm[1].1), vec!["log1.0", "log2.3"]);
        assert!(list("[]").is_empty());
        assert_eq!(list("[for /L %i in (1,1,5) do echo, cargo test]"), vec!["for /L %i in (1,1,5) do echo", "cargo test"]);
        assert_eq!(super::ids("[log1.1,log2.2]"), vec!["log1.1", "log2.2"]);
        assert!(frontmatter("id: x").is_err());
        assert!(frontmatter("---\nid: x\n").is_err());
    }

    #[test]
    fn quoted_items_round_trip() {
        let items = ["A my, file.rs abc", "cmd /C \"x, y\"", "plain"];
        let text = render_list(&items);
        assert_eq!(text, r#"["A my, file.rs abc", "cmd /C \"x, y\"", plain]"#);
        assert_eq!(list(&text), items);
        assert_eq!(list("[a, b,c]"), ["a", "b,c"], "unquoted lists parse as before");
    }

    #[test]
    fn set_field_replaces_or_inserts() {
        let t = "---\nid: a\nbase: x\n---\nbase: body\n";
        assert_eq!(set_field(t, "base", "y"), "---\nid: a\nbase: y\n---\nbase: body\n");
        assert_eq!(set_field(t, "new", "v"), "---\nid: a\nbase: x\nnew: v\n---\nbase: body\n");
    }

    #[test]
    fn files_live_at_the_end_or_in_old_frontmatter() {
        let new = "---\nid: a\n---\n## Why\nx\n## Files\n- M a, b.rs 0123456\n- D c.rs -\nkept\n";
        let get = |t: &str| list(&frontmatter(t).unwrap().into_iter().find(|(k, _)| k == "files").unwrap().1);
        assert_eq!(get(new), ["M a, b.rs 0123456", "D c.rs -"]);
        assert_eq!(prose_lines(new), 6);
        let set = set_files(new, &["A z.rs 0123456".into()]);
        assert!(set.ends_with("x\n## Files\n- A z.rs 0123456\nkept\n"), "{set}");
        let old = "---\nid: a\nfiles: [M a.rs 0123456, D b.rs -]\n---\n## Why\nx\n";
        assert_eq!(get(old).len(), 2);
        assert!(set_files(old, &["A z.rs 0123456".into()]).contains("\nfiles: [A z.rs 0123456]\n"));
        assert!(set_files("---\nid: a\n---\nx\n", &["D q -".into()]).ends_with("x\n## Files\n- D q -\n"));
        assert!(shorten_files(new, 1).ends_with("- M a, b.rs 0123456\n- ... +1 more\nkept\n"));
        assert!(shorten_files(old, 1).contains("files: [M a.rs 0123456, ... +1 more]\n"));
        assert_eq!(shorten_files(new, 2), new);
        assert_eq!(shorten_files(old, 2), old);
    }

    #[test]
    fn file_entries() {
        assert!(valid_file_entry("M src/a.rs a1b2c3d"));
        assert!(valid_file_entry("A my dir/x.rs a1b2c3d4e5f6"));
        assert!(valid_file_entry("D old.rs -"));
        assert!(!valid_file_entry("X a.rs -"));
        assert!(!valid_file_entry("M a.rs"));
        assert!(!valid_file_entry("M a.rs zz"));
    }
}
