---
id: log1.4
title: Milestone 5: regression, deps, snapshot
thread: log1
version: 0.1.0
base: 042c0d21131a
depends: [log1.3]
supersedes: []
related: []
files: [M SPEC.md bac0c387bc13, M src/cmd_audit.rs 0521854a9ddb, A src/cmd_deps.rs c04502410948, A src/cmd_snapshot.rs 04e1d91f67c9, M src/cmd_status.rs e68f18ea3cc6, M src/cmd_validate.rs 287c013f56a6, M src/lib.rs 252ee4ca7001, M src/main.rs 130f405b02b7, M src/main_md.rs e13ab34ca863, M tests/milestone1.rs 31ef673117a4, A tests/milestone5.rs e068d45ee1f1]
tests: [cargo test]
---
## Why
Agents need history-aware guidance before editing (regression), the log graph (deps), and a current-state page that saves new sessions from reading all logs (snapshot).
## What
- `trace regression [files]`: prior logs (fixes marked), open FAILED/NEEDS_REVISION/REJECTED, co-changed files, test commands and test files; defaults to uncommitted changes.
- `trace deps <id>`: links in both directions plus same-thread.
- `trace snapshot [--version] [--commit]`: draft/seal like logs; generated State rebuilt at seal; prose carried forward; sets config version.
- validate/audit: snapshot seals, edits after sealing are errors.
- status: snapshot draft hint; counts only code commits since last audit (fixes milestone 4 nit).
- main_md: shared `state_lines`, latest snapshot read from events.
## Risk
MAIN.md generator refactored (covered by milestone 4 tests). Rollback: revert this commit.
