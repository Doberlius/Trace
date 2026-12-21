---
id: log1.16
title: Add trace handoff: read-only briefing for another agent
thread: log1
version: 0.3.0
base: 4c7f0301265c
depends: [log1.15]
supersedes: []
related: [log1.12]
files: [M README.md 43ab640a7112, M SPEC.md debfc51bbdfa, A src/cmd_handoff.rs bb9d06f2f342, M src/lib.rs 132d46f79c1c, M src/main.rs 3306cfffc06c, A tests/handoff.rs 7f87e169ca39]
tests: [cargo test]
---
## Why
User wanted an easy way to pass work to a fresh agent (e.g. an independent review) without retyping context.
## What
- `trace handoff [task...]`: quotes optional; log ids in the task (max 5) get status, commit, files, evidence, links, later logs on the same files.
- No task: hands off the open draft, else continues after the latest log. Unknown ids are named, not fatal.
- Ends with start commands (show, git show, regression, audit --rerun) and how to record. `--json` supported.
- Read-only, <=40 lines (~1 KB). tests/handoff.rs (4) + ids_in unit test; README and SPEC entries.
## Risk
New read-only command; nothing else changes. Rollback: `trace rollback log1.16`.
