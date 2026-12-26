---
id: log1.22
title: Fix logs claiming files whose only change is line endings
thread: log1
version: 0.4.1
base: 63e647bc51c8
depends: [log1.21]
supersedes: []
related: []
tests: [cargo test]
---
## Why
log1.21 listed three files Git called modified though their content equals HEAD (CRLF to LF). The commit left them out, so audit reported a false `log-diff` ERROR. Found by committing log1.21; older builds have the same bug.
## What
- changes.rs: drop modified files whose hash is HEAD's, unless the file mode changed.
- audit: `log-unchanged` WARN when a listed hash is what the commit has; false claims stay `log-diff` ERROR.
- Version 0.4.1; two tests in tests/feedback.rs.
## Risk
log1.21 keeps a `log-unchanged` WARN (sealed, not rewritten). `status` may still count such files, like `git status`. Undo: `trace rollback log1.22`.
## Files
- M Cargo.toml 10e986c876b0
- M SPEC.md eee624aaceaf
- M src/changes.rs 74e6ec2c1624
- M src/cmd_audit.rs 1ac39a00180d
- M src/cmd_log.rs 09aeb1c3fca5
- M tests/feedback.rs 8320c0b93781
