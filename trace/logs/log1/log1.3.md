---
id: log1.3
title: Milestone 4: audit, status, generated MAIN.md
thread: log1
version: 0.1.0
base: 09b4c2bd4976
depends: [log1.2]
supersedes: []
related: []
files: [M SPEC.md 529a23509bc5, A src/cmd_audit.rs 74f78bfea906, M src/cmd_init.rs 1421e12151c1, M src/cmd_log.rs f65477775d7d, A src/cmd_status.rs 74cc9613036b, M src/cmd_verify.rs 4d80097eb294, M src/gitcommit.rs f913ecb65339, A src/gitlog.rs e5f77952a3a6, M src/lib.rs 0f70322e2053, M src/main.rs 34485ff7101d, A src/main_md.rs b64abaafd921, M src/model.rs 109ea3f5f37c, A src/undo.rs 0c130e59df50, M tests/common/mod.rs 8f426a542ac8, M tests/milestone1.rs d4dfbcfc3e35, A tests/milestone4.rs 6887e9383d6e]
tests: [cargo test]
---
## Why
Records must be checked against reality (git, evidence, MAIN.md), and a new session needs a one-glance state with the next step.
## What
- `trace audit`: validate + log files vs sealing commit blobs, unlogged commits, rewritten logs/evidence/events (history and working tree), evidence hashes, PASS without TESTED; incremental since last PASS; `--record`, `--fix-main`.
- `trace status`: version, open logs, draft, uncommitted, last audit, prioritized `next:` hint.
- `main_md.rs`: generated MAIN.md block (open logs, latest per thread), refreshed by commit/verify/verdict/audit --record; inserted into existing MAIN.md without markers.
- `gitlog.rs` (one git call per question), `undo.rs` (restore files when a step fails); gitcommit log id optional.
- Closes the gap noted in milestone 1: a re-hashed last events line is caught as a removed line.
## Risk
commit/verify/verdict now also write MAIN.md; covered by milestone 2-4 tests. Rollback: revert this commit.
