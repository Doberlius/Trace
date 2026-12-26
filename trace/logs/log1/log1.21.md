---
id: log1.21
title: Fix feedback: report unreadable changes, big changes on Windows, commit --only, baseline, approve, assets
thread: log1
version: 0.4.0
base: 55f5a2d34228
depends: [log1.20]
supersedes: []
related: []
tests: [cargo test]
---
## Why
User feedback from real use (feedback.md.txt, 0.1.0 builds): over 1,000 changed files made `git hash-object` exceed Windows' command-line limit; `log` failed, while status said 0 files, handoff "clean" and audit "ok". It also asked for partial commits, a baseline, approvals, fingerprints of files outside Git, a readable file list and distinguishable builds.
## What
- Unknown is not zero: status/handoff/audit say "could not read changes"; verify stops before the tests.
- File lists go to git on stdin (hashing and commits). Replaces the batching fix in D:/Tools/trace (4d2e771); its test is kept.
- `commit --only`, `init --baseline`, `approve`; `asset` patterns write trace/assets.tsv, rollback names what it cannot restore.
- File list moved to `## Files` at the end of a log, one per line, not counted in limit.log; `show` prints 20.
- `--version` names the source commit (build.rs); version 0.4.0.
- Edit hook still cannot see shell changes: note reworded, reason in SPEC. Tests: tests/feedback.rs.
## Risk
Builds before 0.4.0 report new logs as missing `files`: reinstall trace everywhere. Old logs still read and audit clean. `rollback` still commits untracked files along with the revert. Undo: `trace rollback log1.21`.
## Files
- M AGENTS.md e150ca4b3831
- M Cargo.toml 6436056e4a8f
- M README.md 9c8854013954
- M SPEC.md c30c577e13a5
- A build.rs 1a336f75bc0a
- A src/assets.rs 917cb53d6d5e
- M src/changes.rs 1742f83e1ab2
- A src/cmd_approve.rs 0b828153470b
- M src/cmd_audit.rs d41930dbac42
- M src/cmd_deps.rs da3126578432
- M src/cmd_handoff.rs 3fe9b201c669
- M src/cmd_hooks.rs 903fc16f71bb
- M src/cmd_init.rs 90f6cde07baf
- M src/cmd_log.rs c4feb62a5419
- M src/cmd_read.rs a935c66afbe3
- M src/cmd_rollback.rs fedacceb2feb
- M src/cmd_snapshot.rs 8c9632131690
- M src/cmd_status.rs 506b3cfbe530
- M src/cmd_validate.rs 8a84f2912a11
- M src/cmd_verify.rs f44f8df2f514
- M src/config.rs 392b3f3c4ebf
- M src/events.rs e617e2b5397e
- M src/findings.rs 18f60691b121
- M src/gitcommit.rs ceef74c4cf22
- M src/lib.rs 983ef0d8c23d
- M src/logfile.rs 8e8bb3cb14e1
- M src/main.rs 913585800231
- M src/util.rs 5ae7abb26abd
- A tests/feedback.rs e968aeb4f517
- M tests/limits.rs 801f51710007
- M tests/milestone2.rs 170e283284f6
- M tests/milestone6.rs 71008443e9b4
- M tests/milestone7.rs 49d182c2b850
