---
id: log1.19
title: README: with vs without Trace, measured results, what is not measured
thread: log1
version: 0.3.0
base: b9ce244df901
depends: [log1.18]
supersedes: []
related: [log1.12, log1.16]
files: [M README.md bde0fbbffdd1]
tests: [cargo test]
---
## Why
User asked to show in the README what Trace changes compared with Git alone, with numbers.
## What
- README "With vs without Trace": 6 questions answered without and with Trace.
- "Measured": token cost, attacks detected, concurrency, speed at 2,000 logs, handoff size, MAIN.md size.
- "Not measured (yet)": code quality, real-world use, when Trace adds least.
## Risk
Docs only. Numbers come from the stress runs recorded in log1.11, log1.12 and log1.16. Rollback: `trace rollback log1.19`.
