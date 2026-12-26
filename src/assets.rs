//! Fingerprints of files Git ignores (renders, videos, scenes), chosen with `asset` patterns
//! in trace/config. Each `trace commit` rewrites `trace/assets.tsv` with their size and hash,
//! so every log's commit says which versions existed then. Contents are never stored.
//! No `asset` line in the config = nothing here runs.

use crate::config::Config;
use crate::{changes, util};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::time::UNIX_EPOCH;

pub const MANIFEST: &str = "trace/assets.tsv";
const HEADER: &str = "# files outside Git at this commit: sha256 (first 16 hex), bytes, path";
/// Per-clone cache in the git dir, so unchanged gigabytes are not read again.
const CACHE: &str = "trace-assets";

/// Rewrite the manifest. `None` = no `asset` patterns; else the number of files listed.
pub fn refresh(root: &Path, cfg: &Config) -> Result<Option<usize>, String> {
    let patterns = cfg.all("asset");
    if patterns.is_empty() {
        return Ok(None);
    }
    let listed = util::git(root, &["ls-files", "-z", "--others", "--ignored", "--exclude-standard", "--", "."])?;
    let mut paths: Vec<&str> = listed
        .split('\0')
        .filter(|p| !p.is_empty() && !p.ends_with('/') && !p.starts_with("trace/") && changes::ignored(p, &patterns))
        .collect();
    paths.sort_unstable();

    let cache_file = util::git_path(root, CACHE);
    let cached = cache_file.as_ref().and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default();
    // path -> "size\tmtime", sha
    let known: HashMap<&str, (&str, &str)> = cached
        .lines()
        .filter_map(|l| {
            let (sha, rest) = l.split_once('\t')?;
            let (stamp, path) = rest.rsplit_once('\t')?;
            Some((path, (stamp, sha)))
        })
        .collect();
    let (mut manifest, mut cache) = (format!("{HEADER}\n"), String::new());
    for path in &paths {
        let full = root.join(path);
        let meta = std::fs::metadata(&full);
        let size = meta.as_ref().map_or("?".to_string(), |m| m.len().to_string());
        let mtime = meta.ok().and_then(|m| m.modified().ok()?.duration_since(UNIX_EPOCH).ok());
        let stamp = mtime.map(|t| format!("{size}\t{}", t.as_nanos()));
        let sha = match known.get(path).filter(|(s, _)| Some(*s) == stamp.as_deref()) {
            Some((_, sha)) => sha.to_string(),
            None => match util::raw_sha16(&full) {
                Ok(sha) => sha,
                Err(e) => {
                    eprintln!("warn: {path}: could not read, recorded as `unreadable`: {e}");
                    manifest.push_str(&format!("unreadable\t{size}\t{path}\n"));
                    continue;
                }
            },
        };
        manifest.push_str(&format!("{sha}\t{size}\t{path}\n"));
        if let Some(stamp) = stamp {
            cache.push_str(&format!("{sha}\t{stamp}\t{path}\n"));
        }
    }
    let file = root.join(MANIFEST);
    if std::fs::read_to_string(&file).map(|t| util::normalize(&t)).ok().as_deref() != Some(manifest.as_str()) {
        std::fs::write(&file, manifest).map_err(|e| format!("{MANIFEST}: {e}"))?;
    }
    if let Some(f) = cache_file {
        let _ = util::write_atomic(&f, &cache);
    }
    Ok(Some(paths.len()))
}

/// Files whose fingerprint changed in `commit`; empty when either side has no manifest.
pub fn changed_in(root: &Path, commit: &str) -> Vec<String> {
    let prefix = util::repo_info(root).prefix;
    let at = |rev: String| util::git(root, &["show", &format!("{rev}:{prefix}{MANIFEST}")]);
    let (Ok(old), Ok(new)) = (at(format!("{commit}^")), at(commit.to_string())) else { return Vec::new() };
    let (old, new) = (parse(&old), parse(&new));
    let mut out: Vec<String> = new.iter().filter(|(p, v)| old.get(*p) != Some(v)).map(|(p, _)| p.to_string()).collect();
    out.extend(old.keys().filter(|p| !new.contains_key(*p)).map(|p| p.to_string()));
    out.sort();
    out
}

fn parse(text: &str) -> BTreeMap<&str, &str> {
    text.lines().filter(|l| !l.starts_with('#')).filter_map(|l| l.rsplit_once('\t').map(|(v, path)| (path, v))).collect()
}
