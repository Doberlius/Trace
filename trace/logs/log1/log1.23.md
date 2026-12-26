---
id: log1.23
title: Ignore feedback.md.txt
thread: log1
version: 0.4.1
base: ff73938dd449
depends: [log1.22]
supersedes: []
related: []
tests: [cargo test]
---
## Why
User request: keep the local feedback notes out of Git.
## What
- .gitignore: add `feedback.md.txt`.
## Risk
None for the code. Undo: `trace rollback log1.23`.
## Files
- M .gitignore fde02e1eb5a9
