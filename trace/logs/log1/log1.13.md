---
id: log1.13
title: Document cross-machine log ID collisions (keep ID format)
thread: log1
version: 0.2.0
base: 73d65d298b6c
depends: [log1.12]
supersedes: []
related: []
files: [M README.md fcab4caa7169, M SPEC.md 9fcdfec33375]
tests: [cargo test]
---
## Why
User chose to keep the `log<T>.<N>` format; README wrongly claimed merges never conflict on logs.
## What
- README: IDs are unique per clone; `git fetch` before `trace log` on several machines; collisions show as add/add conflict + `seal-dup`.
- SPEC Concurrency: the decision, how a collision shows, and how to resolve it.
## Risk
Docs only. Rollback: `trace rollback log1.13`.
