---
id: log1.8
title: Stress-test fixes: branch-safe IDs, MAIN.md merge driver, squash audit, test timeout
thread: log1
version: 0.1.0
base: 177b707d5b40
depends: [log1.7]
supersedes: []
related: [log1.1, log1.3, log1.4, log1.5]
files: [M .gitattributes 6df2988e0c68, M README.md 8fe66819b38f, M SPEC.md 48c286846538, M src/changes.rs a6ee8135af9a, M src/cmd_audit.rs f81b787b8381, M src/cmd_deps.rs ea7efbbef6ec, M src/cmd_init.rs d624bef5eb1b, M src/cmd_log.rs 2a3dec59d986, M src/cmd_rollback.rs f57e1e9cd85f, M src/cmd_status.rs eb0b0a08fa66, M src/cmd_validate.rs c1a54e098f67, M src/cmd_verify.rs 0334698a89b2, M src/config.rs bf55686ab5be, A src/ids.rs bfaf8e078eb2, M src/lib.rs 785589a30c17, M src/main.rs fa4f831e17d2, M src/main_md.rs 1e8db80f151e, A tests/branches.rs e6b3226b8462, M tests/milestone1.rs ba1723f8056c, M tests/review_fixes.rs 973b40066dbd]
tests: [cargo test]
---
## Why
Stress tests in scratch repos (parallel branches, worktrees, squash, rebase, 240 logs, tampering, hung tests) found:
same new ID on two branches (add/add conflict on logs), MAIN.md block conflicting on every merge,
squash merges failing audit, nested worktree dirs crashing `trace log`, hung tests blocking `verify` forever.
## What
- ids.rs: IDs unused on any ref + reserved via create-only `refs/trace/ids/logT.N` (atomic across worktrees).
- MAIN.md `merge=trace-main` driver (`trace merge-main`): block never conflicts, notes 3-way merge; re-running `init` repairs a clone.
- status: stale MAIN.md block -> `trace audit --fix-main`.
- audit: logs added by one commit are checked as a net combined change (`log-squashed` WARN); such commits count as logged.
- audit: deleted sealed log in a `Revert ...` commit hints at `trace rollback`.
- changes: skip directory entries (nested worktrees/repos).
- verify: `test.timeout` (default 900 s) kills the process tree, run FAILED; stderr starts on its own line.
- validate: `evidence.max_lines` and `test.timeout` must be numbers > 0.
- deps: drop "rollback" from fix words (log1.7 marked "Milestone 6: rollback" as a fix); `Rollback logT.N` titles still count.
- rollback plan previews the ID `trace log` will really use; SPEC/README updated.
## Risk
ID allocation and the merge driver touch every workflow; covered by tests/branches.rs (branches, worktrees, notes merge,
rebase, squash, clone repair). Old clones lack the driver until `trace init`; then MAIN.md conflicts as before.
Perf with 240 logs: audit --full ~0.4 s, others <0.2 s. Rollback: `trace rollback log1.8`.
