---
id: log1.25
title: Show approvals, list MAIN.md notes, keep untracked files out of rollback
thread: log1
version: 0.4.3
base: feaaf059b578
depends: [log1.24]
supersedes: []
related: []
tests: [cargo test]
---
## Why
Second round of user feedback: approvals were invisible, "last audit: never" was wrong after a plain audit, MAIN.md edits were missing from logs, rollback committed untracked files.
## What
- history, show, deps, regression and handoff show APPROVED next to the status; regression and the rollback plan quote the words.
- status says "no recorded audit" or "last recorded audit: ...".
- Edits to MAIN.md's hand-written part count as changes and are listed with the committed hash; audit compares MAIN.md by name.
- rollback commits only what the revert changed plus the records, and stops if the code is already gone.
- Version 0.4.3; tests in tests/feedback.rs.
## Risk
Builds before 0.4.3 report log-diff on logs that list MAIN.md. Notes edited before verify, snapshot or audit --record still go into that commit without a log (see SPEC). Undo: revert this commit.
## Files
- M Cargo.toml e50adda2e520
- M README.md 4ad4a4719383
- M SPEC.md 1592b3d916ae
- M src/changes.rs ebc6da44b9db
- M src/cmd_audit.rs 9efd1760c998
- M src/cmd_deps.rs 90bfe8bba494
- M src/cmd_handoff.rs 4879e0a815e0
- M src/cmd_log.rs 834cd9a70a82
- M src/cmd_read.rs d8a8266cc9ce
- M src/cmd_rollback.rs d06762b85a68
- M src/cmd_status.rs 488a64c772f7
- M src/main_md.rs 0858c6649798
- M src/model.rs 46e238173fd6
- M tests/feedback.rs 99ad30cad010
- M tests/milestone4.rs 9cf28bd02a5c
- M trace/config 862448a7be71
