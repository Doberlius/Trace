# Trace — Specification

Auditable change history for AI agents and humans. Git stores code; Trace stores *why*, *evidence*, and *verdicts* as small, token-efficient Markdown/TSV. Works with no AI connected. Origin: `scope.md` (kept untouched; it assumed an existing harness that did not exist, so this is a fresh build).

## Principles
1. Git is the source of truth. Trace never rewrites history, never summarizes or compresses logs.
2. Sealed logs are immutable. Status changes are appended events.
3. Audit reports; it never silently fixes.
4. No database. Plain files: diffable, mergeable, greppable. (A gitignored rebuildable cache may be added only if measured slow.)
5. Deterministic CLI first; AI layers are optional add-ons.
6. Hard size limits keep every file cheap to read.

## Layout
```
MAIN.md                              generated block (version, open logs, latest per thread, how to start) + free text, ≤60 lines; rewritten by commit/verify/verdict/audit --record
trace/config                         key = value
trace/events.tsv                     the only hash chain, append-only
trace/logs/log<T>/log<T>.<N>.md      sealed logs, ≤40 lines
trace/snapshots/sNNN.md              ≤80 lines
trace/evidence/<id>-<n>.txt          test output, capped
trace/.pending                       gitignored, written by hooks
```

## IDs
`log<T>.<N>`: thread T (a feature/bug line), step N. New thread = next unused T (never reused). `--thread logT` continues it.

**Branch-safe allocation** (`src/ids.rs`): "unused" means unused anywhere: this checkout, every log file ever added on any ref (`git log --all`), and reservations. `trace log` reserves its ID with `git update-ref refs/trace/ids/logT.N HEAD ""` (create-only, atomic, shared by all worktrees), so parallel branches and worktrees never get the same ID and merges never conflict on log files. Duplicate IDs (e.g. from a clone without the refs) are still a validate ERROR; Trace never renumbers.

## Log template (sealed = immutable)
```
---
id: log1.8
title: Fix animation interpolation
thread: log1
version: 1.4.0
base: 9f3c2a1
depends: [log1.7]
supersedes: []
related: [log3.2]
files: [M src/anim.rs a1b2c3, A tests/anim.rs d4e5f6]
tests: [cargo test anim]
---
## Why
## What      (bullets; reference the diff, never paste it)
## Risk      (affected modules, rollback note)
```
`files` entries: `<A|M|D> <path> <git-blob-sha12|->`. List items are separated by `, ` (comma + space) so commands and paths may contain bare commas; id lists (`depends`, `supersedes`, `related`) accept any comma. One log = one logical change, committed together with its code. A change too big for the limit is split into thread steps.

## events.tsv
Header line then one event per line, tab-separated:
`hash  prev  time  kind  target  data`
- `hash` = first 16 hex of SHA-256 over `prev\ttime\tkind\ttarget\tdata`.
- `prev` = hash of an earlier line (`-` only for the `init` event). Forks after branch merges are legal; rule: every `prev` must name an earlier line. `.gitattributes` sets `merge=union`.
- MAIN.md uses the `trace-main` merge driver (`MAIN.md merge=trace-main`; `trace init` writes the per-clone `merge.trace-main.driver = trace merge-main %O %A %B`, and re-running `trace init` in a fresh clone repairs it). The generated block never conflicts (ours is kept); free text gets a normal 3-way merge. After a merge `status` points to `trace audit --fix-main`.
- Squash merges: a commit that adds several logs is checked against their combined net change (`log-squashed` WARN, `log-diff` ERROR on any mismatch) and counts as logged.
- kinds: `init`, `seal` (data `sha=<log sha16>`), `status` (`IMPLEMENTED|TESTED|FAILED` + evidence), `verdict` (`PASS|NEEDS_REVISION|REJECTED` + note), `audit`, `snapshot`, `rollback`, `version`.
- A log's current status = its latest status/verdict event. Seal ⇒ IMPLEMENTED. Only verdict PASS ⇒ VERIFIED. REJECTED ⇒ to be rolled back or superseded.
- File hashes normalize CRLF→LF; `.gitattributes` sets `trace/** text eol=lf`.

## Commands
Default output: compact plain text. `--json` for machines. Exit: 0 ok, 1 findings, 2 usage error.

| Command | Does |
|---|---|
| `init [--hooks]` | git init if needed; layout, config, .gitattributes, .gitignore, MAIN.md, init event. `--hooks` (also on an existing project, idempotent): `.claude/settings.json` PostToolUse + Stop hooks (inserted into an existing object; if it already has hooks, printed for manual merge), `.claude/agents/trace-auditor.md`, AGENTS.md instruction block, `@AGENTS.md` import in CLAUDE.md. Never overwrites |
| `status` | ≤6 lines: version, snapshot, open logs, draft, uncommitted files, last audit, `next:` hint (priority: validate errors > draft > uncommitted > FAILED > NEEDS_REVISION > REJECTED > IMPLEMENTED > TESTED > audit > all clear) |
| `log "title" [--thread logT]` | Draft log prefilled from uncommitted diff (+ `.pending` cross-check) |
| `commit` | Validate draft, seal (event), single git commit of code + log |
| `history [logT] [--file p]` | List logs, newest first |
| `show <id>` | One log + its events |
| `verify [id]` | Run the log's `tests`, store capped evidence, append TESTED/FAILED with evidence sha, full-output sha, `head`, `dirty`; commits only trace files |
| `verdict <id> <PASS\|NEEDS_REVISION\|REJECTED> --note [--by]` | Append auditor verdict (AI or human). PASS refused unless latest run is TESTED and its evidence file is unchanged |
| `validate` | Fast, offline structure check: frontmatter, chain, seals, unique IDs, refs, size limits |
| `audit [--full] [--strict] [--record] [--fix-main]` | validate + reality: MAIN.md block, each log's `files` vs its sealing commit (status, path, blob), unlogged commits, sealed logs/evidence modified later, removed events.tsv lines (history + working tree), evidence hashes, PASS without TESTED. Read-only; `--record` appends an `audit` event (PASS/FAIL, head) and commits; `--fix-main` regenerates MAIN.md's block. Incremental since last recorded PASS |
| `snapshot [--version x] [--commit]` | Draft sNNN.md: generated frontmatter (version, commit, events_head) + State (open logs, threads) + prose (Architecture, Features, Known bugs, Outstanding tasks, Dependencies) carried from the previous snapshot or TODO. `--commit` rebuilds generated parts, refuses TODO, sets config version, seals (`snapshot` event), commits. Sealed snapshots are immutable |
| `deps <id>` | Log links both ways: depends/dependents, supersedes/superseded-by, related/related-by, same-thread |
| `regression [files…]` | Per file or folder (default: uncommitted changes): prior logs newest first (titles with fix/bug/regress marked `fix`), open FAILED/NEEDS_REVISION/REJECTED logs, top co-changed files (last 1000 commits), test commands from those logs, co-changed test files |
| `rollback <id> [--yes]` | Refuse dirty tree, open draft, unsealed or already rolled-back log. Show plan (commit, files, later logs on same files, dependents); confirm interactively, or `--yes` (agents only after human approval; non-interactive without it ⇒ exit 2). `git revert --no-commit` of the sealing commit, keep `trace/` + MAIN.md at HEAD (their conflicts are resolved that way), record as new log in the same thread with `supersedes: [id]` + `rollback` event (original ⇒ ROLLED_BACK) in one commit (`This reverts commit …`). Code conflict ⇒ `revert --abort`, nothing changed. Never reset/force |

## Hooks (`trace hook <event>`, hidden)
- `post-tool`: adds the edited file (relative to root, not `trace/`) to `trace/.pending`. `trace log` notes changed files the agent did not edit; `trace commit` clears the list. Always exit 0.
- `stop`: if a draft is open or changed files have no log, prints a reminder and exits 2 (Claude continues once); silent when `stop_hook_active`, clean, or outside a trace project.

## Findings severity
- ERROR (exit 1): broken chain/hash, missing ref, test claim without evidence, edited generated MAIN.md block, size limit exceeded, duplicate ID.
- WARN (exit 0 unless `--strict`): unlogged commit, commit hash lost to rebase, stale IMPLEMENTED, unsealed draft.

## config (`key = value`, repeat key for lists)
```
version = 0.1.0
test = cargo test
ignore = target/
limit.main = 60
limit.log = 40
limit.snapshot = 80
evidence.max_lines = 500
test.timeout = 900                   # seconds per test command; the process tree is killed, run = FAILED
commit.trailer = Reviewed-By: Name   # optional, repeatable
```
`commit`, `verify`, `verdict` also take `--trailer "Key: value"` (repeatable), e.g. per-agent `Co-Authored-By`. Every Trace commit carries `Trace-Log: <id>`.

## Auditor (two layers)
1. `trace audit` — deterministic, always available.
2. Optional `trace-auditor` subagent: receives only a log ID, read-only tools + `trace`/`git`, must cite evidence, records via `trace verdict`.

## Agent workflow
`trace status` → `trace regression <files>` → edit → `trace log` → `trace commit` → `trace verify` → `trace audit` → auditor `trace verdict`.

## Build
Rust, one crate, deps `clap` + `sha2`; dev-dep `tempfile`. Integration tests drive the real binary against temp git repos. Milestones:
1. init + validate  2. log/commit/show/history  3. verify/verdict  4. audit/MAIN.md gen/status  5. regression/deps/snapshot  6. rollback  7. init --hooks
Trace logs its own development from milestone 2.
