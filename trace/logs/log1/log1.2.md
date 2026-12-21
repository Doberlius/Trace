---
id: log1.2
title: Milestone 3: verify, verdict, commit trailers
thread: log1
version: 0.1.0
base: 937975a9e0ba
depends: [log1.1]
supersedes: []
related: []
files: [M SPEC.md 2ca8187f40ed, M src/cmd_log.rs bc8c0a38ed97, M src/cmd_validate.rs 20cc7a1c9861, A src/cmd_verify.rs 17b01dfd8bcd, A src/gitcommit.rs 37cf9e57b4f5, M src/lib.rs 163ab6df1a5b, M src/logfile.rs 69d41a990c52, M src/main.rs 3ae9551facb2, A tests/milestone3.rs 8b2d31dd3a67]
tests: [cargo test]
---
## Why
Status claims need proof: tests must leave tamper-evident evidence, and VERIFIED needs an independent verdict.
## What
- `trace verify [id]`: runs the log's tests, writes capped evidence (head+tail), records sha, full-output sha, head, dirty flag; TESTED/FAILED; commits only trace files.
- `trace verdict`: PASS/NEEDS_REVISION/REJECTED with note and actor; PASS refused without unchanged TESTED evidence.
- `gitcommit.rs`: one commit path for commit/verify/verdict; `commit.trailer` config + `--trailer` flags; index restored on failure.
- Fix: list items split on `, ` so test commands may contain commas (found by tests); id lists accept any comma.
- SPEC updated for trailers, list separator, evidence fields.
## Risk
cmd_log commit path refactored onto gitcommit.rs; covered by milestone 2 tests. Rollback: revert this commit.
