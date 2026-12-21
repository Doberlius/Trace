//! Branch-safe log IDs. A new ID must be unused on *every* branch and in every
//! worktree, so parallel agents never collide when their work is merged.
//! Known IDs: this checkout + log files added on any ref + reserved refs.
//! Reservation: `git update-ref refs/trace/ids/<prefix>logT.N HEAD ""` succeeds only
//! if the ref does not exist yet; refs are shared by all worktrees, so it is atomic.

use crate::logfile;
use crate::model::Project;
use crate::util::git;
use std::collections::BTreeSet;
use std::path::Path;

const MAX_TRIES: u32 = 100;

fn prefix(root: &Path) -> String {
    crate::util::repo_info(root).prefix
}

fn ref_base(root: &Path) -> String {
    format!("refs/trace/ids/{}", prefix(root))
}

/// Every (thread, step) known anywhere: checkout, events, any branch, reservations.
pub fn known(root: &Path, p: &Project) -> BTreeSet<(u32, u32)> {
    let mut ids: BTreeSet<(u32, u32)> = p.logs.iter().map(|l| (l.thread, l.step)).collect();
    ids.extend(p.events.iter().filter_map(|e| logfile::parse_id(&e.target)));
    let base = ref_base(root);
    let refs = git(root, &["for-each-ref", "--format=%(refname) %(objectname)"]).unwrap_or_default();
    // Reservation refs are skipped as tips: they point at timestamp blobs, not commits.
    let mut tips: Vec<String> = refs
        .lines()
        .filter(|l| !l.starts_with("refs/trace/"))
        .filter_map(|l| l.split_once(' ').map(|(_, o)| o.to_string()))
        .collect();
    ids.extend(ids_on_refs(root, &mut tips));
    {
        let out: String = refs.lines().filter(|l| l.starts_with(&base)).map(|l| format!("{l}\n")).collect();
        let mut worktrees: Option<Vec<std::path::PathBuf>> = None;
        let rel = prefix(root);
        for line in out.lines() {
            let Some((name, obj)) = line.split_once(' ') else { continue };
            let Some(id) = name.strip_prefix(&base).and_then(logfile::parse_id) else { continue };
            if ids.contains(&id) {
                continue;
            }
            // A reservation counts while its draft exists in some worktree, or while it is
            // fresh (the reserving `trace log` may not have written the draft yet).
            if !stale(root, obj) {
                ids.insert(id); // fresh: its `trace log` may still be writing the draft
                continue;
            }
            let file = format!("{rel}trace/logs/log{}/log{}.{}.md", id.0, id.0, id.1);
            let live = worktrees.get_or_insert_with(|| worktree_roots(root)).iter().any(|w| w.join(&file).exists());
            if live {
                ids.insert(id);
            } else {
                let _ = git(root, &["update-ref", "-d", name]); // draft was deleted: reuse the id
            }
        }
    }
    ids
}

/// The ID `allocate` would try first, without reserving it (for previews).
pub fn peek(root: &Path, p: &Project, thread: Option<u32>) -> Result<(u32, u32), String> {
    let ids = known(root, p);
    match thread {
        None => Ok((ids.iter().map(|(t, _)| *t).max().unwrap_or(0).max(p.max_thread()) + 1, 1)),
        Some(t) => {
            let last = ids.iter().filter(|(x, _)| *x == t).map(|(_, n)| *n).max();
            let last = last.ok_or_else(|| format!("thread log{t} does not exist"))?;
            Ok((t, last + 1))
        }
    }
}

/// Pick and reserve the next ID: a new thread (`thread = None`) or the next step of one.
pub fn allocate(root: &Path, p: &Project, thread: Option<u32>) -> Result<(u32, u32), String> {
    let (mut t, mut n) = peek(root, p, thread)?;
    let base = ref_base(root);
    // The ref points at a tiny blob holding the reservation time, so stale ones can be reclaimed.
    let stamp = stamp_blob(root)?;
    for _ in 0..MAX_TRIES {
        let name = format!("{base}log{t}.{n}");
        if git(root, &["update-ref", &name, &stamp, ""]).is_ok() {
            return Ok((t, n));
        }
        // Taken by a parallel worktree/branch in the meantime: move on.
        if thread.is_none() {
            t += 1;
        } else {
            n += 1;
        }
    }
    Err("could not reserve a free log id".into())
}

const STALE_SECS: u64 = 600;

fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn stamp_blob(root: &Path) -> Result<String, String> {
    let path = std::env::temp_dir().join(format!("trace-reserve-{}.txt", std::process::id()));
    std::fs::write(&path, format!("reserved {}\n", now_secs())).map_err(|e| e.to_string())?;
    let out = git(root, &["hash-object", "-w", &path.to_string_lossy()]);
    let _ = std::fs::remove_file(&path);
    Ok(out?.trim().to_string())
}

/// Older than STALE_SECS, or an old-style reservation (pointing at a commit, no time).
fn stale(root: &Path, obj: &str) -> bool {
    match git(root, &["cat-file", "-p", obj]) {
        Ok(t) => match t.strip_prefix("reserved ").and_then(|x| x.trim().parse::<u64>().ok()) {
            Some(at) => now_secs().saturating_sub(at) > STALE_SECS,
            None => true,
        },
        Err(_) => true,
    }
}

fn worktree_roots(root: &Path) -> Vec<std::path::PathBuf> {
    let mut v: Vec<std::path::PathBuf> = git(root, &["worktree", "list", "--porcelain"])
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.strip_prefix("worktree "))
        .map(std::path::PathBuf::from)
        .collect();
    v.push(crate::util::repo_info(root).toplevel);
    v
}

/// Log ids added on any ref. Cached in the git dir together with the ref tips it covered,
/// so each call only scans commits that are new since (O(new commits), not O(history)).
/// A missing, stale or corrupt cache just means one full scan.
fn ids_on_refs(root: &Path, tips: &mut Vec<String>) -> BTreeSet<(u32, u32)> {
    let logs_dir = format!("{}trace/logs/", prefix(root));
    if let Ok(h) = git(root, &["rev-parse", "-q", "--verify", "HEAD"]) {
        tips.push(h.trim().to_string());
    }
    tips.sort();
    tips.dedup();
    let cache = crate::util::git_path(root, "trace-ids");
    let cached = cache.as_ref().and_then(|c| std::fs::read_to_string(c).ok()).and_then(|t| {
        let mut lines = t.lines();
        let old: Vec<String> = lines.next()?.strip_prefix("tips ")?.split(' ').filter(|s| !s.is_empty()).map(String::from).collect();
        let ids: BTreeSet<(u32, u32)> = lines.filter_map(logfile::parse_id).collect();
        Some((old, ids))
    });
    let scan = |exclude: &[String]| -> Option<BTreeSet<(u32, u32)>> {
        let mut args: Vec<&str> = vec!["log", "--format=", "--name-only", "--diff-filter=A"];
        if tips.is_empty() {
            return Some(BTreeSet::new());
        }
        args.extend(tips.iter().map(String::as_str));
        if !exclude.is_empty() {
            args.push("--not");
            args.extend(exclude.iter().map(String::as_str));
        }
        args.extend(["--", "."]);
        let out = git(root, &args).ok()?;
        Some(
            out.lines()
                .filter(|l| l.starts_with(&logs_dir))
                .filter_map(|l| l.rsplit('/').next()?.strip_suffix(".md"))
                .filter_map(logfile::parse_id)
                .collect(),
        )
    };
    let ids = match cached {
        // Old tips that no longer exist (gc after a branch delete) make git fail: rescan fully.
        Some((old, mut ids)) => match scan(&old) {
            Some(new) => {
                ids.extend(new);
                ids
            }
            None => scan(&[]).unwrap_or_default(),
        },
        None => scan(&[]).unwrap_or_default(),
    };
    if let Some(c) = cache {
        let body: Vec<String> = ids.iter().map(|(t, n)| format!("log{t}.{n}")).collect();
        let _ = crate::util::write_atomic(&c, &format!("tips {}\n{}\n", tips.join(" "), body.join("\n")));
    }
    ids
}
