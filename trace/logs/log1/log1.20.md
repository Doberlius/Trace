---
id: log1.20
title: CI: executable failing hooks on unix, run all test files, every branch
thread: log1
version: 0.3.0
base: 56a4e6ce7d8f
depends: [log1.19]
supersedes: []
related: []
files: [M .github/workflows/ci.yml cb1a4d445a0a, M tests/common/mod.rs 32d3526e7c51, M tests/milestone2.rs 38a814f4f36b, M tests/review_fixes.rs 9e52d043bb71]
tests: [cargo test]
---
## Why
First CI run: Linux and macOS failed `failed_git_commit_undoes_seal`; unix git skips a hook without the executable bit, so the test's failing pre-commit hook never ran. Windows passed.
## What
- tests/common: `failing_hook()` writes the hook and sets mode 755 on unix; used by milestone2 and review_fixes.
- ci.yml: `--no-fail-fast` (first run stopped after one test file); runs on pushes to any branch.
## Risk
Test-only and CI config; Trace code unchanged. Rollback: `trace rollback log1.20`.
