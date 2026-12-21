---
id: log1.6
title: Milestone 7: agent hooks, auditor subagent, README
thread: log1
version: 0.1.0
base: d91bdccbdc83
depends: [log1.5]
supersedes: []
related: []
files: [A .claude/agents/trace-auditor.md ba2aa43b76c6, A .claude/settings.json 638cdaf7d408, A AGENTS.md 927f4a2bf67f, A CLAUDE.md 43c994c2d361, A README.md cc9ba91eaba4, M SPEC.md e2ce313d210b, A src/cmd_hooks.rs afcf4967d022, M src/cmd_log.rs 0a1fe385cf17, M src/lib.rs 6ace0f63e4c0, M src/main.rs 7399f214b85c, M tests/milestone1.rs 6d1d163fb92f, A tests/milestone7.rs 84697e50e143]
tests: [cargo test]
---
## Why
Optional AI layer: Claude Code sessions should follow the workflow without being told, and an independent auditor should be able to move logs from TESTED to VERIFIED.
## What
- `trace init --hooks` (idempotent, works on existing projects): PostToolUse + Stop hooks in `.claude/settings.json` (never overwrites; manual merge if hooks exist), `trace-auditor` subagent, AGENTS.md block, `@AGENTS.md` import in CLAUDE.md.
- Hidden `trace hook post-tool|stop`: records edited files in `trace/.pending`; stop reminds once (exit 2) when changes or drafts are unlogged.
- `trace log` notes changed files the agent did not edit; `trace commit` clears `.pending`.
- README.md for humans; SPEC hooks section. All commands implemented, so the stub test is removed.
- Applied to this repo: `.claude/`, AGENTS.md, CLAUDE.md; `trace` installed on PATH.
## Risk
Hooks need `trace` on PATH (init warns). Auditor tool limits are prompt rules, not enforced. Rollback: revert this commit.
