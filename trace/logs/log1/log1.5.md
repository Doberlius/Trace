---
id: log1.5
title: Milestone 6: rollback
thread: log1
version: 0.1.0
base: 3badc5d7579b
depends: [log1.4]
supersedes: []
related: []
files: [M SPEC.md fd207e5d3beb, M src/cmd_audit.rs 5fa62646b403, M src/cmd_log.rs 593944f2651b, A src/cmd_rollback.rs 4da2a7566d01, M src/cmd_snapshot.rs 56df79f39f39, M src/cmd_verify.rs 5aeef8e0f276, M src/gitcommit.rs 17b330ed1110, M src/lib.rs 398536d62ac8, M src/main.rs 8eefa3c7d8fd, M tests/milestone1.rs ef2585b6f984, A tests/milestone6.rs a097da2bd1ae]
tests: [cargo test]
---
## Why
Safe recovery: undo a logged change without rewriting history, only with explicit approval.
## What
- `trace rollback <id> [--yes]`: plan (commit, files, later logs, dependents), interactive confirm or `--yes`; non-interactive without it is refused.
- Reverts code only (`git revert --no-commit`, trace/ and MAIN.md kept at HEAD); recorded as a new log that supersedes the original plus a `rollback` event, in one commit.
- Code conflicts abort the revert and suggest rolling back later logs first.
- `trace commit` refactored (`commit_with`) to take extra events and a commit body; gitcommit gains `body`.
- Audit: rollback events must target sealed logs.
- Fix found by tests: MAIN.md conflicts during revert no longer block rollback.
## Risk
cmd_log commit path refactored (covered by milestone 2-6 tests). Rollback: revert this commit.
