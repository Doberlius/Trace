# Trace — Specification

Auditable change history for AI agents and humans. Git stores code; Trace stores *why* and *evidence* as small, token-efficient Markdown/TSV. Works with no AI connected. **Passive by design:** Trace stores, indexes and retrieves records; it never gates or blocks the work (no review verdicts, no blocking hooks, no nagging hints). Origin: `scope.md` (kept untouched; it assumed an existing harness that did not exist, so this is a fresh build).

## Principles
1. Git is the source of truth. Trace never rewrites history, never summarizes or compresses logs.
2. Sealed logs are immutable. Status changes are appended events.
3. Audit reports; it never silently fixes.
4. No database. Plain files: diffable, mergeable, greppable. (A gitignored rebuildable cache may be added only if measured slow.)
5. Deterministic CLI first; AI layers are optional add-ons.
6. Hard size limits keep every file cheap to read.

## Layout
```
MAIN.md                              generated block (version, latest per thread, how to start) + free text, ≤60 lines; rewritten by commit/verify/audit --record
trace/config                         key = value
trace/events.tsv                     the only hash chain, append-only
trace/logs/log<T>/log<T>.<N>.md      sealed logs, ≤40 lines
trace/snapshots/sNNN.md              ≤80 lines
trace/evidence/<id>-<n>.txt          test output, capped
trace/.pending                       gitignored, written by hooks
```

## IDs
`log<T>.<N>`: thread T (a feature/bug line), step N. New thread = next unused T (never reused). `--thread logT` continues it.

**Branch-safe allocation** (`src/ids.rs`): "unused" means unused anywhere: this checkout, every log file ever added on any ref (`git log --all`), and reservations. `trace log` reserves its ID with `git update-ref refs/trace/ids/logT.N HEAD ""` (create-only, atomic, shared by all worktrees), so parallel branches and worktrees never get the same ID and merges never conflict on log files. A reservation ref points at a blob holding its time; one older than 10 minutes whose draft exists in no worktree (the draft was deleted) is removed and its ID reused. Reservations are local: two machines that both create an ID before either pushes can still collide; that shows as a duplicate-ID validate ERROR at merge (Trace never renumbers).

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
tests: [cargo test anim]
---
## Why
## What      (bullets; reference the diff, never paste it)
## Risk      (affected modules, rollback note)
## Files     (generated, last: one `- <entry>` per line; not counted in limit.log)
```
`## Files` entries: `<A|M|D> <path> <git-blob-sha12|->`. Builds before 0.4.0 stored them as a `files: [..]` frontmatter line; both forms are read, and a draft keeps the form it has. Those older builds report new logs as missing `files`, so upgrade every machine. Frontmatter list items are separated by `, ` (comma + space) so commands and paths may contain bare commas; an item containing `, ` or `"` is written quoted (`"A notes, final.txt <sha>"`, `\"` and `\\` escaped); id lists (`depends`, `supersedes`, `related`) accept any comma. One log = one logical change, committed together with its code. A change too big for the limit is split into thread steps.

## events.tsv
Header line then one event per line, tab-separated:
`hash  prev  time  kind  target  data`
- `hash` = first 16 hex of SHA-256 over `prev\ttime\tkind\ttarget\tdata`.
- `prev` = hash of an earlier line (`-` only for the `init` event). Forks after branch merges are legal; rule: every `prev` must name an earlier line. `.gitattributes` sets `merge=union`.
- MAIN.md uses the `trace-main` merge driver (`MAIN.md merge=trace-main`; per-clone `merge.trace-main.driver` runs the absolute path of the binary that set it up, falling back to `trace` on PATH if that binary moved; `init`, `log` and `commit` set it when missing, so a fresh clone heals on first use). The generated block never conflicts (ours is kept); free text gets a normal 3-way merge. After a merge `status` points to `trace audit --fix-main`.
- Squash merges: a commit that adds several logs is checked against their combined net change (`log-squashed` WARN, `log-diff` ERROR on any mismatch) and counts as logged.
- kinds: `init`, `seal` (data `sha=<log sha16>`), `status` (`IMPLEMENTED|TESTED|FAILED` + evidence), `verdict` (legacy: written by earlier builds; kept as history, ignored for status), `audit`, `snapshot`, `rollback`, `version`, `baseline` (`files=<n> base=<head>`), `approval` (`head=<h> files=[<path> <bytes> <sha16>, ..] note=<text>`; never changes a status).
- A log's current status = facts only: DRAFT, IMPLEMENTED (sealed), TESTED/FAILED (latest stored test run), ROLLED_BACK.
- File hashes normalize CRLF→LF; `.gitattributes` sets `trace/** text eol=lf`.

## Commands
Default output: compact plain text. `--json` for machines. Exit: 0 ok, 1 findings, 2 usage error.

| Command | Does |
|---|---|
| `init [--hooks] [--baseline]` | git init if needed; layout, config, .gitattributes, .gitignore, MAIN.md, init event. `--hooks` (also on an existing project, idempotent): `.claude/settings.json` PostToolUse hook (records edited files; never blocks) (inserted into an existing object; if it already has hooks, printed for manual merge), AGENTS.md instruction block, `@AGENTS.md` import in CLAUDE.md. Never overwrites. `--baseline`: one commit of all current files plus a `baseline` event, trailer `Trace-Log: baseline`; refused while a draft is open. `audit` accepts such a commit without a log only if its event chain ends in that event |
| `status` | ≤6 lines: version, snapshot, last failed test runs (fact), draft, uncommitted files, last recorded audit (a plain `audit` leaves no record), `next:` bookkeeping hint only (validate errors > MAIN.md stale > snapshot draft > draft > uncommitted > nothing to record) |
| `log "title" [--thread logT] [--owner name] [--only path…]` | Draft log prefilled from uncommitted diff (+ `.pending` cross-check). `--only`: list just these files; required while another draft is open. `--owner` is kept in the log |
| `log --refresh <id> [--only path…]` | Re-read a draft's files; `--only` adds files to it |
| `commit [id] [--only path…] [--patch file]` | Validate draft, seal (event), single git commit of code + log. `--only`: files or folders relative to the current directory; the log lists just those, other changes stay as they are (staged or not); Trace's own records (and `trace/config` if never committed) always go along, so edits to MAIN.md's notes are listed too |
| `history [logT] [--file p]` | List logs, newest first; `APPROVED` after the status of an approved log (JSON: `approved`) |
| `show <id>` | One log + its events |
| `verify [id]` | Run the log's `tests`, store capped evidence, append TESTED/FAILED with evidence sha, full-output sha, `head`, `dirty`; commits only trace files |
| `approve <id> --note text [--file path…]` | Append an `approval` event to a sealed log: the words, HEAD, each file's size and hash (no copy). A statement, not a check; nothing asks for it. The status stays, with `APPROVED` shown next to it by `history`, `show`, `deps`, `regression`, `handoff` (gone once rolled back) |
| `validate` | Fast, offline structure check: frontmatter, chain, seals, unique IDs, refs, size limits |
| `audit [--full] [--strict] [--record] [--fix-main]` | validate + reality: MAIN.md block, each log's `files` vs its sealing commit (status, path, blob), unlogged commits, sealed logs/evidence modified later, removed events.tsv lines (history + working tree), evidence hashes, PASS without TESTED. Read-only; `--record` appends an `audit` event (PASS/FAIL, head) and commits; `--fix-main` regenerates MAIN.md's block. Incremental since last recorded PASS |
| `snapshot [--version x] [--commit]` | Draft sNNN.md: generated frontmatter (version, commit, events_head) + State (latest per thread) + prose (Architecture, Features, Known bugs, Outstanding tasks, Dependencies) carried from the previous snapshot or TODO. `--commit` rebuilds generated parts, refuses TODO, sets config version, seals (`snapshot` event), commits. Sealed snapshots are immutable |
| `deps <id>` | Log links both ways: depends/dependents, supersedes/superseded-by, related/related-by, same-thread |
| `regression [files…]` | Per file or folder (default: uncommitted changes): prior logs newest first (titles with fix/bug/regress marked `fix`), logs whose last test run FAILED, what a person approved (all logs, not only those listed), top co-changed files (last 1000 commits), test commands from those logs, co-changed test files |
| `handoff [task…]` | Read-only briefing (≤40 lines), stamped with the time written and a "check current state before acting" line, to paste into another agent's first message. Task words need no quotes; log ids in it (≤5) get status, commit, files, last evidence, links, later logs on the same files, and start commands (`show`, `git show`, `regression`, `audit --rerun`). No task: the open draft, else the latest log. Records nothing |
| `rollback <id> [--yes]` | Refuse dirty tree, open draft, unsealed or already rolled-back log. Show plan (commit, files, later logs on same files, dependents); confirm interactively, or `--yes` (agents only after human approval; non-interactive without it ⇒ exit 2). `git revert --no-commit` of the sealing commit, keep `trace/` + MAIN.md at HEAD (their conflicts are resolved that way), record as new log in the same thread with `supersedes: [id]` + `rollback` event (original ⇒ ROLLED_BACK) in one commit (`This reverts commit …`) that holds only the reverted files and the records; untracked files stay as they are. MAIN.md notes and `trace/config` are not reverted. Code conflict ⇒ `revert --abort`, nothing changed. Never reset/force |

## Hooks (`trace hook <event>`, hidden)
- `post-tool`: adds the edited file (relative to root, not `trace/`) to `trace/.pending`. Shell commands and scripts are not seen: attributing their changes would mean running `git status` around every command and would still blame the wrong agent when several work at once. The log itself is built from Git and misses nothing; `trace log` only names files the hook did not see. `trace commit` clears the committed paths from the list. Always exit 0.
- `stop`: no-op kept for older installs; never blocks.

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
asset = *.blend                      # optional, repeatable, same patterns as `ignore`; see Files outside Git
commit.trailer = Reviewed-By: Name   # optional, repeatable
```
`commit`, `verify` (and `audit --record`) also take `--trailer "Key: value"` (repeatable), e.g. per-agent `Co-Authored-By`. Every Trace commit carries `Trace-Log: <id>`.

## Checks (report only)
`trace validate` and `trace audit` compare records with git and evidence and report findings; they never block other commands. Hashes prove evidence is unchanged, not that it is true: `trace audit --rerun <id>` re-runs the log's tests at its recorded commit in a temporary worktree outside the project and reports `evidence-unreproducible` if the result differs (opt-in, costs test time, writes nothing; a disagreement is re-run twice and reported as `rerun-flaky` if results vary). Review by people or agents happens outside Trace (e.g. pull requests).

Manipulation checks in `audit`:
- `config-changed-unlogged` ERROR / `config-changed` WARN: a commit changed a guarded key (`test`, `ignore`, `test.timeout`, `evidence.max_lines`, `limit.*`) without / with a log. `version` is not guarded.
- `history-rewritten` ERROR: a branch tip in the reflog that history no longer reaches (reset, rebase, amend) held events that are gone. Rewording a commit loses nothing and is not flagged. Incremental audits only read reflog entries newer than the last PASS audit; an expired or deleted reflog cannot be checked.
- `trailer-mismatch` ERROR: a commit carries `Trace-Log: <id>` with code changes but is not that log's sealing commit.

## Several agents in one checkout
- Any number of drafts may be open. A draft made with `--only` holds the field `scope: files` until it is sealed.
- `commit` needs the id with `--only` or `--patch`, when the draft has an owner, and when several drafts are open. Messages name a draft by title, owner and age.
- `commit <id>` takes everything only if it is the one open draft and has neither owner nor scope. Otherwise it takes the draft's listed files (for a draft without scope: minus files other scoped drafts list).
- A file missing from the draft is refused (exit 2); `log --refresh` adds it. Config-ignored files and MAIN.md notes are exempt.
- Such commits print `+added -removed` per file, and a note for a file that changed after the draft was made or that another open draft lists too. Notes, not refusals: Git cannot tell whose lines they are.
- `--patch` applies a `git diff` to a temporary index made from HEAD and commits that, so only its lines go in; Git hooks run as usual, the files in the checkout are untouched. It cannot name `trace/` or MAIN.md.
- Not built: claiming files before editing. A snapshot at claim time cannot separate two agents editing at once; worktrees can.

## MAIN.md notes
The hand-written part of MAIN.md is a change like any other: it counts as uncommitted and the sealing log lists `MAIN.md` with the committed hash, even though `ignore` names it. A commit that changes only the generated block does not list it. `audit` checks it by name, not hash (merges and squashes regenerate the block). Notes edited before a `verify`, `snapshot --commit` or `audit --record` go into that commit, without a log. Builds before 0.4.3 never listed it (their logs still audit clean) and report `log-diff` for logs that do.

## Settings changes
An edit to `trace/config` is listed in the log like any other file, even though `ignore = trace/` covers its folder; the file first appearing with `init` is not. Builds before 0.4.2 left it out (their logs still audit clean) and report `log-diff` for logs that list it.

## Unknown is not zero
Files Git calls modified whose content equals HEAD (only line endings differ) are not listed in a log, because the commit will not contain them; a new file mode still counts. Logs from builds before 0.4.1 may list such files: `audit` reports `log-unchanged` WARN when the recorded hash is what the commit has, `log-diff` ERROR otherwise.

If Git cannot list the changes, `status`, `handoff` and `audit` say "could not read changes" (JSON: `null` plus an error field; `audit` ERROR) and `verify` stops before running tests. Long file lists go to Git on stdin, never as arguments (Windows limits a command line to 32,767 characters).

## Files outside Git
With `asset` patterns, `commit` rewrites `trace/assets.tsv` (sha16 of the raw bytes, size, path) for matching Git-ignored files, in the same Git commit as the log. The version at any commit shows what existed then. An unreadable file is listed as `unreadable` with a warning. Hashes are cached by size + mtime in `.git/trace-assets`. `rollback` names files whose fingerprint changed with the log: they are not restored.

## Concurrency
Writers (`log`, `commit`, `audit --record/--fix-main`, `snapshot`, `rollback`, the edit hook, and the recording step of `verify`) take `trace/.lock` (atomic create, gitignored, never staged). A 5 s heartbeat keeps it fresh; a lock not refreshed for 30 s belongs to a crashed process and is taken over. Waiters back off with jitter up to 10 min. `verify` runs tests unlocked, so parallel test runs stay parallel. Separate worktrees have separate locks and share ID reservations.

Across clones IDs are unique only for what each clone has fetched; a free ID cannot be guaranteed offline without a format change (decided: keep `log<T>.<N>`). A collision shows as an add/add merge conflict on the log file plus `seal-dup`/`log-dup` from `validate`; resolve by hand (abort the merge, re-record the unpushed task under a new ID). Mitigation: `git fetch` before `trace log`.

## Scale
Per-clone caches live in the git dir (never committed; deleting them only costs one full scan): `trace-ids` (log ids seen on all refs + the ref tips covered, so `trace log` scans only new commits) and `trace-append-ok` (last HEAD whose events.tsv history checked append-only, so `audit` diffs only newer commits; `--full` ignores it, a rewrite invalidates it). Log text is read lazily; `commit` validates the draft in depth and detects edits to committed records with one `git status`. Measured at 2000 logs (Windows, release): log ~0.36 s, commit ~0.6 s, status ~0.35 s, audit ~0.8 s.

## Agent workflow
`trace status` → (optional `trace regression <files>`) → edit → `trace log` → `trace commit`; one log per task. Optional: `trace verify`.

## Build
Rust, one crate, deps `clap` + `sha2`; dev-dep `tempfile`. Integration tests drive the real binary against temp git repos. Milestones:
1. init + validate  2. log/commit/show/history  3. verify (verdict removed in log1.9)  4. audit/MAIN.md gen/status  5. regression/deps/snapshot  6. rollback  7. init --hooks
Trace logs its own development from milestone 2.
