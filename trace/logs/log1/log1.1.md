---
id: log1.1
title: Milestone 2: log, commit, show, history
thread: log1
version: 0.1.0
base: 18c941aec9c6
depends: []
supersedes: []
related: []
files: [A .gitattributes ac0de5e03fc3, A src/changes.rs 0a51da1d3614, A src/cmd_log.rs 5797c0574b91, A src/cmd_read.rs 3d7a3f8fa997, M src/lib.rs e4c0910089ed, M src/logfile.rs 9d9623422b02, M src/main.rs 06ee257554be, A src/model.rs 346f6342c709, A tests/common/mod.rs a462721a50d2, M tests/milestone1.rs 815d850c857d, A tests/milestone2.rs a54cafec25c0]
tests: [cargo test]
---
## Why
Core loop: agents draft a log from the real git diff, explain it, and seal it in the same commit as the code.
## What
- `trace log`: next thread/step ID, files list with blob hashes from `git status`, TODO placeholders.
- `trace commit`: refuses unfilled drafts and validation errors; refreshes base/files; seals; one git commit with `Trace-Log:` trailer; undoes the seal if git commit fails.
- `trace show`, `trace history` (thread and --file filters, newest first), text and --json.
- `model.rs` (project view, status derivation), `changes.rs` (diff + ignore patterns).
- Placeholder check matches only `TODO:` lines, so prose may mention TODO (found while dogfooding).
- Trace initialized on its own repo (.gitattributes, MAIN.md, trace/).
## Risk
New commands only; init/validate behavior unchanged. Rollback: revert this commit.
