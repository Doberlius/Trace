# Trace

Auditable change history for AI agents and humans. Git stores the code; Trace stores **why** each change was made and the **evidence** that it works, as small Markdown and TSV files any agent can read cheaply. It works with no AI connected. Full design: [SPEC.md](SPEC.md).

## Install

```sh
cargo install --path .     # puts `trace` on PATH (needs git)
cd your-project
trace init                 # add --hooks for the Claude Code layer
```

## The loop
Trace only records; it never blocks or asks for reviews. One log per task.


```sh
trace status                         # where things stand + the next step
trace regression src/parser.rs       # optional, before editing: past changes, failed runs, tests
# ...edit...
trace log "Fix parser crash"         # draft a log from the diff (--thread log3 continues work)
# fill Why / What / Risk in the draft
trace commit                         # seal the log, commit it together with the code
trace verify                         # optional: run tests, keep the output as evidence
trace audit                          # optional: check every record against git and the evidence
```

## Commands

| Command | Does |
|---|---|
| `init [--hooks]` | Set up `trace/`, MAIN.md, config (and optional edit-recording hook and AGENTS.md block) |
| `status` | Version, drafts, uncommitted files, failed test runs, and the next bookkeeping step |
| `log "title"` / `commit` | Draft a log from your changes / seal it into one commit with the code |
| `verify [id]` | Run tests and store the output as evidence |
| `history`, `show`, `deps` | List logs, read one, see how logs link |
| `regression [files]` | What to re-check before touching files |
| `validate` / `audit` | Quick structural check / full check against git (`--record`, `--full`, `--rerun <id>`) |
| `snapshot [--commit]` | A "where we are now" page for new sessions |
| `rollback <id>` | Undo a change's code as a new log; asks first, never rewrites history |

All commands take `--json`. Exit codes: 0 ok, 1 findings, 2 usage error.

## Branches, worktrees, merges
- Parallel branches and worktrees in one clone get distinct log IDs (reserved under `refs/trace/ids/`), so merging them never conflicts on logs.
- Several machines: run `git fetch` before `trace log`; IDs already on fetched branches are skipped. Two machines that pick the same ID offline get an add/add conflict on that log at merge (and `validate` reports `seal-dup`): nothing is lost silently, it is fixed by hand.
- MAIN.md's generated block merges via the `trace-main` driver; after a merge run `trace audit --fix-main`. In a fresh clone, run `trace init` once to register the driver.
- Squash merges are audited as one combined change; rebases keep records valid (`base-missing` WARN only).
- Undo with `trace rollback <id>`, not a plain `git revert`: the audit flags a reverted (deleted) sealed log.
- Hanging tests are killed after `test.timeout` seconds (default 900) and recorded as FAILED.

## Guarantees

- Sealed logs, snapshots, evidence and `trace/events.tsv` are append-only; `validate` and `audit` detect edits (hash chain + git history).
- A log's file list must match its commit exactly; evidence must be unchanged, and `audit --rerun <id>` re-runs the tests to prove a stored result is true.
- Nothing is summarized away: snapshots point to logs, they never replace them.
- No destructive git commands; rollback is a new commit and needs approval.
- Safe under parallel use: one writer at a time per checkout (`trace/.lock`), nothing lost when agents run commands at once.
- Manipulation is reported: weakening tests or hiding files via `trace/config`, erasing records with reset/rebase, and borrowing another log's `Trace-Log:` trailer.
