---
id: log1.7
title: Fix trace-auditor findings on log1.1-log1.6
thread: log1
version: 0.1.0
base: aa9a6c112eb3
depends: [log1.6]
supersedes: []
related: [log1.1, log1.3, log1.4, log1.6]
files: [M src/cmd_audit.rs ce527dea853b, M src/cmd_deps.rs 6b537904d356, M src/cmd_hooks.rs c1877f609015, M src/cmd_snapshot.rs 8c9632131690, M src/cmd_status.rs e8f822786cdd, M src/gitcommit.rs d5b88cbbc681, M src/logfile.rs da99e1402449, M src/main.rs 91f4c4102a91, A tests/review_fixes.rs daccce3ba234]
tests: [cargo test]
---
## Why
trace-auditor verdicts: log1.4 and log1.6 NEEDS_REVISION, minor notes on log1.1 and log1.3.
## What
- regression: `fix` mark matches whole words; "regression"/"prefix" no longer count (log1.4).
- snapshot: refuses non-semver versions from config or draft instead of writing `version = ?` (log1.4).
- status: a snapshot draft no longer hides unlogged code changes (log1.4).
- hooks: NotebookEdit's `notebook_path` is recorded (log1.6).
- audit docs/help: `--record` and `--fix-main` are the two writing flags (log1.3).
- Test for a re-hashed last event, uncommitted and committed; findings now show event content (log1.3).
- `set_field` inserts a missing key; failed commits restore the exact previous index (log1.1).
## Risk
Small, local changes; each has a test in tests/review_fixes.rs or unit tests. Rollback: `trace rollback log1.7`.
