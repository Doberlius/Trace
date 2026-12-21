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
    git(root, &["rev-parse", "--show-prefix"])
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

fn ref_base(root: &Path) -> String {
    format!("refs/trace/ids/{}", prefix(root))
}

/// Every (thread, step) known anywhere: checkout, events, any branch, reservations.
pub fn known(root: &Path, p: &Project) -> BTreeSet<(u32, u32)> {
    let mut ids: BTreeSet<(u32, u32)> = p.logs.iter().map(|l| (l.thread, l.step)).collect();
    ids.extend(p.events.iter().filter_map(|e| logfile::parse_id(&e.target)));
    let logs_dir = format!("{}trace/logs/", prefix(root));
    if let Ok(out) = git(
        root,
        &[
            "log",
            "--all",
            "--format=",
            "--name-only",
            "--diff-filter=A",
            "--",
            ".",
        ],
    ) {
        ids.extend(
            out.lines()
                .filter(|l| l.starts_with(&logs_dir))
                .filter_map(|l| l.rsplit('/').next()?.strip_suffix(".md"))
                .filter_map(logfile::parse_id),
        );
    }
    let base = ref_base(root);
    if let Ok(out) = git(root, &["for-each-ref", "--format=%(refname)", &base]) {
        ids.extend(
            out.lines()
                .filter_map(|r| logfile::parse_id(r.strip_prefix(&base)?)),
        );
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
    let has_head = git(root, &["rev-parse", "--verify", "-q", "HEAD"]).is_ok();
    if !has_head {
        return Ok((t, n)); // nothing to anchor a ref to yet; single checkout anyway
    }
    let base = ref_base(root);
    for _ in 0..MAX_TRIES {
        let name = format!("{base}log{t}.{n}");
        if git(root, &["update-ref", &name, "HEAD", ""]).is_ok() {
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
