---
id: log1.11
title: Fix s002 limits: quoted list items, self-healing merge driver, reclaimed IDs, audit --rerun
thread: log1
version: 0.2.0
base: a269d4ca4f73
depends: [log1.10]
supersedes: []
related: [log1.8, log1.9]
files: [M README.md 13b701eb22ad, M SPEC.md 82f27b180c37, M src/changes.rs 1d1cb911da98, M src/cmd_audit.rs 7357338f712e, M src/cmd_init.rs 6bd9abe94040, M src/cmd_log.rs 707afb949e98, M src/cmd_verify.rs 4798a8db52fc, M src/ids.rs 07078f7d509b, M src/logfile.rs 24a404f97ab3, M src/main.rs 022270e3cf17, M tests/branches.rs 0b1e14649177, A tests/limits.rs 6fafd7d5235b]
tests: [cargo test]
---
## Why
Snapshot s002 listed known limits; the user asked to fix them. Also `trace ... | head` panicked on a closed pipe.
## What
- logfile: list items containing `, ` or `"` are written quoted and parsed back; old unquoted lists parse as before.
- Merge driver: absolute path of this binary, falls back to `trace` on PATH if it moved; `log`/`commit` set it when missing (fresh clones heal).
- ids: reservations point at a timestamp blob; one older than 10 min with no draft in any worktree is reclaimed.
- `audit --rerun <id>`: re-runs the log's tests at the recorded commit in a temp worktree; `evidence-unreproducible` if the stored result is false.
- main: exit quietly when stdout is closed (old binary panicked 5/5 runs, new 0/5).
- tests/limits.rs (7 tests); SPEC/README updated.
## Risk
Rerun costs test time and is opt-in. Cross-machine ID collisions before push remain possible (validate ERROR).
Driver needs sh (git provides it). Rollback: `trace rollback log1.11`.
