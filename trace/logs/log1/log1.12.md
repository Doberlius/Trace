---
id: log1.12
title: Stabilize for heavy workload and manipulation: write lock, tamper checks, scale caches
thread: log1
version: 0.2.0
base: 4c58f0e43b03
depends: [log1.11]
supersedes: []
related: [log1.8, log1.11]
files: [M README.md 858984912e38, M SPEC.md bce955ac692a, M src/changes.rs c137288be46c, M src/cmd_audit.rs 482108015485, M src/cmd_deps.rs d3a788fdede1, M src/cmd_hooks.rs 2ca7dbb805ba, M src/cmd_init.rs b9148106df1d, M src/cmd_log.rs 3f807287f00a, M src/cmd_read.rs aae11ed2b48b, M src/cmd_status.rs b5b38090a852, M src/cmd_validate.rs 307b52a34355, M src/cmd_verify.rs 00bf2a8206d6, M src/gitcommit.rs bbb414f6bfc8, M src/gitlog.rs fab8aa3988d0, M src/ids.rs b79d71c0bd27, M src/lib.rs e215df1d1d7b, A src/lock.rs ddc5e0c17d61, M src/main.rs a930dc7926f8, M src/main_md.rs 3db0baf97c96, M src/model.rs 3b3315c8be97, M src/util.rs a3e40b77cb47, A tests/heavy.rs 01fe949e090a]
tests: [cargo test]
---
## Why
Stress: parallel writers in one checkout lost records (5/10 commands failed; undo wiped others' events).
Attacks undetected: weakening tests/ignore via trace/config, reset --hard erasing records, borrowed Trace-Log trailer.
At 2000 logs, per-command cost grew with history (log+commit 0.9 -> 1.6 s).
## What
- lock.rs: trace/.lock (atomic create, 5 s heartbeat, stale after 30 s, jittered wait); writers lock, verify only to record; never staged.
- audit: config-changed(-unlogged), history-rewritten (reflog), trailer-mismatch; rerun re-checks twice (rerun-flaky).
- Scale: indexed Project lookups, lazy log text, commit validates only the draft + one git status for edited records.
- Git-dir caches: trace-ids (incremental id scan), trace-append-ok (incremental append-only check); one cached rev-parse.
- util: utc_to_unix, git_path, write_atomic, repo_info. tests/heavy.rs (9 tests); SPEC/README.
## Risk
Lock: a process stuck >30 s without heartbeat is assumed dead. Caches are local; deleting them only costs a full scan.
Reflog checks need an unexpired reflog. Rollback: `trace rollback log1.12`.
