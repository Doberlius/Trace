---
id: log1.26
title: Keep parallel agents' work in their own logs: named commits, several drafts, --patch
thread: log1
version: 0.5.0
base: 4d6f16c27cdb
depends: [log1.25]
supersedes: []
related: []
tests: [cargo test]
---
## Why
A test with several agents in one folder showed that commit --only could seal one agent's files in another agent's log, that shared files mixed work silently, and that one draft blocked everyone.
## What
- commit takes the log id; it is required with --only or --patch, for owned drafts and when several drafts are open.
- Files that are not in the draft are refused; log --refresh adds them.
- log --owner and --only allow several open drafts, each listing only its own files.
- commit --patch commits only the chosen lines of a shared file, through a temporary index.
- Partial commits print +/- per file and note files that changed after the draft or that another draft lists.
- Messages, status and handoff show a draft's title, owner and age, and no longer tell everyone to commit it.
- README, SPEC and the AGENTS.md block updated; version 0.5.0; tests in tests/parallel.rs.
## Risk
Breaking: commit --only without an id now exits 2 and says what to type. File claims before editing were not built. Lines already in a file taken whole are only noticed when another draft lists that file. Undo: revert this commit.
## Files
- M AGENTS.md 92c008a5c813
- M Cargo.toml d2a76e623970
- M README.md 95fbad6377f2
- M SPEC.md 33790318a42c
- M src/cmd_handoff.rs a1eed6a2374a
- M src/cmd_hooks.rs 08fa8bfe055c
- M src/cmd_init.rs 5bd789a557db
- M src/cmd_log.rs 90adb21e75aa
- M src/cmd_rollback.rs 9d0efd2240d3
- M src/cmd_status.rs 11745ec33d1b
- M src/gitcommit.rs 01927e52a0de
- M src/logfile.rs fe50fe63e263
- M src/main.rs b753a3c11404
- M src/model.rs 7298152e621d
- M src/util.rs b9bbe25d7822
- M tests/feedback.rs b656c73e3d62
- M tests/milestone2.rs 6e360f923a37
- M tests/milestone4.rs 2c60159222d6
- A tests/parallel.rs 8d29e4a068bb
- M trace/config 12ecfcd96ccb
