---
id: log1.10
title: Drop remaining verify/test nudges from commit and regression output
thread: log1
version: 0.1.0
base: dea9f807fdd4
depends: [log1.9]
supersedes: []
related: [log1.9]
files: [M src/cmd_deps.rs 90b8639ed648, M src/cmd_log.rs bc793d8c2044, M tests/milestone2.rs 70609b0f432c, M tests/milestone5.rs c0a7ebfa28f6]
tests: [cargo test]
---
## Why
log1.9 made Trace passive, but `commit` still printed `next: trace verify` and `regression` told the agent to run tests.
## What
- `trace commit` prints only what was sealed.
- `trace regression` lists "tests used before: ..." as information, no `next:` instruction.
- Tests in milestone2/milestone5 updated.
## Risk
Output text only. Rollback: `trace rollback log1.10`.
