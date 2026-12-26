---
id: log1.24
title: List trace/config changes in logs; label the project version in status
thread: log1
version: 0.4.2
base: 18861d0acd3f
depends: [log1.23]
supersedes: []
related: []
tests: [cargo test]
---
## Why
User feedback on 0.4.1: a committed `trace/config` edit was missing from the log's file list, and `v0.1.0` in `status` (the project) looked like the tool's version.
## What
- Edits to `trace/config` are listed, counted as uncommitted and selectable with `--only`; its first appearance (setup) is not.
- audit compares listed config entries; older logs without them stay clean.
- status starts with `project v..`; version 0.4.2; test in tests/feedback.rs.
## Risk
Scripts parsing the first `status` line must expect `project ` (`--json` unchanged). 0.4.1 reports `log-diff` for logs listing trace/config: update installs. Undo: `trace rollback log1.24` (keeps trace/config as it is).
## Files
- M Cargo.toml 849ad8ca7771
- M README.md 254d3efeff56
- M SPEC.md 9054db75095a
- M src/changes.rs 7bb4e3454409
- M src/cmd_audit.rs 4901243a3b85
- M src/cmd_hooks.rs f31d6d4de653
- M src/cmd_log.rs cb7069fed559
- M src/cmd_rollback.rs 599ec549c38a
- M src/cmd_status.rs 6f891272332c
- M tests/feedback.rs e5d4c90eda54
- M tests/milestone4.rs d8d0b50c195c
- M trace/config b10d10b84077
