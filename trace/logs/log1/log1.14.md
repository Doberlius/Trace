---
id: log1.14
title: Rewrite README: pitch, walkthrough, full command reference
thread: log1
version: 0.3.0
base: 3b56ea7a4dcc
depends: [log1.13]
supersedes: []
related: []
files: [M README.md 1ef686dc20ba]
tests: [cargo test]
---
## Why
User asked for a README that explains every component and command and makes people want to use it.
## What
- README.md rewritten: pitch with real output, benefits, notebook analogy, file layout, install.
- First-change walkthrough, AI-assistant setup, full command reference with flags, statuses.
- Audit findings table, config, teams/scale numbers (from log1.12), guarantees, honest limits.
## Risk
Docs only. Claims checked against `--help`, init re-run and `history --file`. Rollback: `trace rollback log1.14`.
