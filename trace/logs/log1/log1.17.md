---
id: log1.17
title: handoff: stamp time written and warn to check current state
thread: log1
version: 0.3.0
base: d1c56f9e60a6
depends: [log1.16]
supersedes: []
related: []
files: [M README.md f7667eada9bb, M SPEC.md 05a3488f6ac0, M src/cmd_handoff.rs bc7023f9e058, M tests/handoff.rs 737f21de7c06]
tests: [cargo test]
---
## Why
Borrowed from Matt Pocock's /handoff skill: a briefing is true when written, and state may move on before it is read.
## What
- Second line: `Written <UTC time>. True then; it may have moved on: run trace status and git log -3 before acting.`
- `--json` gains `written`. Tests assert both; README example and SPEC entry updated.
## Risk
One extra output line in a read-only command. Rollback: `trace rollback log1.17`.
