---
id: log1.9
title: Make Trace passive: remove verdicts, auditor agent, blocking hook, review hints
thread: log1
version: 0.1.0
base: 256b844ff9f0
depends: [log1.8]
supersedes: []
related: [log1.2, log1.7, log1.8]
files: [D .claude/agents/trace-auditor.md -, M .claude/settings.json 6edf211311b0, M AGENTS.md f099639c531e, M README.md ac3fc120e0fc, M SPEC.md 8b43fbf91cd8, M src/cmd_audit.rs dce52055bbc0, M src/cmd_deps.rs fc0504287179, M src/cmd_hooks.rs ef7f32e31a37, M src/cmd_init.rs c44b604939b3, M src/cmd_status.rs 5dfc51c398e9, M src/cmd_verify.rs 63196b912052, M src/main.rs 788ccd6e9601, M src/main_md.rs 4294aeef1d29, M src/model.rs 05100cc5ca35, M tests/branches.rs 67340812b25a, M tests/milestone3.rs 1a6dce7c416e, M tests/milestone4.rs 9dbcc92b5179, M tests/milestone5.rs 51d393eea4bf, M tests/milestone7.rs 854947bdafe5, M tests/review_fixes.rs 232512bd71d4]
tests: [cargo test]
---
## Why
User decision: Trace must only store, index and retrieve records, never intervene in the agent's task.
Review loops (NEEDS_REVISION -> fix log -> review) cost ~30-55k tokens per log and pulled focus from user work.
Also fixes log1.8 review: merge-driver tests ran `trace` from PATH, not the build under test.
## What
- Removed `trace verdict`, VERIFIED/NEEDS_REVISION/REJECTED statuses; old verdict events stay valid history, ignored for status.
- Removed trace-auditor agent and the blocking Stop hook from `init --hooks` (`hook stop` is a no-op for old installs); this repo's copies updated.
- status/MAIN.md: no "open" review queue; `next:` gives bookkeeping steps only, else "nothing to record"; failed runs shown as a fact.
- audit: dropped `untested` WARN and `verdict-unbacked`; all integrity checks kept, still report-only.
- AGENTS.md block: passive, one log per task, verify optional.
- Merge driver registered as the absolute path of the binary running `init`; test asserts it is the built binary.
- is_fix also matches fixing/reverted/regressed (log1.7 review note). SPEC/README updated.
## Risk
Behaviour change: nothing signals "reviewed" anymore; review belongs outside Trace (PRs, humans).
Driver path breaks if the binary moves; re-run `trace init`. 91 tests pass; verdict tests replaced by history-only test.
Rollback: `trace rollback log1.9`.
