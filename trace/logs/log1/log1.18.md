---
id: log1.18
title: Add GitHub Actions CI on Linux, Windows and macOS
thread: log1
version: 0.3.0
base: 7b9ec6f662bd
depends: [log1.17]
supersedes: []
related: []
files: [A .github/workflows/ci.yml 12ff2ba7874b]
tests: [cargo test]
---
## Why
Trace had only ever run on Windows; Linux/macOS paths (process-group kill, paths) were untested, and nothing re-ran tests on push.
## What
- .github/workflows/ci.yml: on push to main and PRs, matrix ubuntu/windows/macos (fail-fast off).
- Steps: full-history checkout, stable Rust + clippy, cache, git identity, `cargo test --locked`, clippy `-D warnings`.
- Then installs trace and runs `trace validate` + `trace audit --full` on this repo's own records.
## Risk
CI only; no code change. First Linux/macOS run may expose real bugs. Rollback: `trace rollback log1.18`.
