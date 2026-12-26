# Trace

**A flight recorder for code written by AI agents (and humans).**

Your AI assistant changed 14 files yesterday. Why? Did the tests really pass, or did it just say so? Which change broke the parser, and what else did that change touch?

Git shows *what* changed. Trace also keeps **why** it changed, **proof** that it was tested, and a **tamper-evident** history. Everything is kept in small Markdown files that any person or AI can read in a few seconds, without filling up its context window.

```text
$ trace history
log1.3    TESTED         2026-12-21 Fix parser crash on empty input
log1.2    FAILED         2026-12-20 Speed up tokenizer
log1.1    TESTED         2026-12-20 Add subtract function

$ trace audit
ERROR seal-mismatch trace/logs/log1/log1.1.md: content changed after sealing
ERROR evidence-tampered trace/evidence/log1.1-1.txt: content differs from the recorded hash
WARN  unlogged-commit 3b6f71d0aff4: "sneaky divide, no log" changes 1 file(s) without a log
audit: 2 error(s), 1 warning(s)
```

## Why use it

- **You know why every change exists.** Each task gets a short note: *Why / What / Risk*. Trace fills in the changed files and their fingerprints for you.
- **"Tests pass" becomes a fact, not a claim.** `trace verify` runs your real tests and keeps the output. `trace audit --rerun` runs them again at the recorded commit to prove the stored result is true.
- **Edits to history get reported.** Every record is linked in a hash chain. If someone edits a sealed note, fakes test output, deletes a record, weakens the test config or erases commits, the audit reports it.
- **Cheap for AI.** A new session reads one page of 60 lines or less (`MAIN.md`) and looks up older notes only when needed. Trace's own instructions cost about 150 tokens per session.
- **It stays out of the way.** Trace only records. It never blocks a commit, never asks for approval of your code and never nags.
- **Nothing is summarized away.** Notes are never compressed or merged. Snapshots *point to* notes; they never replace them.
- **No server, no database, no lock-in.** It's a single Rust binary on top of Git. All records are plain text files in your repo, and it works with any AI, or none.

## With vs without Trace

The same questions, asked a week after an AI agent did the work:

| Question | Without Trace (Git only) | With Trace |
|---|---|---|
| Why did the agent change this? | A commit message like "fix bug", or a chat that's gone | A Why / What / Risk note, sealed with the commit |
| Did the tests really pass? | The agent said so | The real test output is stored; `audit --rerun` re-runs it to prove it |
| Did anyone quietly edit the history? | No built-in check | `trace audit` reports it (see below) |
| What broke here before? | Dig through `git log` by hand | `trace regression file.rs` |
| A new AI session starts | It re-reads code to rebuild context | It reads `MAIN.md` (≤60 lines), or a `trace handoff` |
| Hand a review to another agent | Paste the old chat, or explain it again | `trace handoff review log1.3`: facts, not the first agent's opinion |

### Measured

All numbers below come from the stress tests in this repo, using release builds on Windows.

| What | Result |
|---|---|
| Cost per AI session | ~150 tokens of instructions (`AGENTS.md` block) |
| Cost per task | ~4 commands, ~150 tokens of Trace output; never blocks |
| Tampering attacks detected | 12 of 12 that should be (13th, rewording a commit message, is ignored on purpose). Git alone reports none of them |
| 10 commands at once in one checkout | 8 of 8 test results kept, 0 errors (an earlier version kept 3 of 8) |
| Speed at 2,000 logs | `log` 0.36 s · `commit` 0.6 s · `status` 0.35 s · `audit` 0.8 s |
| Briefing another agent | `trace handoff`: 1.1 KB, vs 14.5 KB from `status` + `show` + `deps` + `regression` (−92%) |
| `MAIN.md` after 2,000 logs | 21 lines |

### Not measured (yet)

- **Code quality.** Whether agents write better code or finish faster with Trace. Trace makes work traceable; it doesn't make it correct.
- **Real-world use.** So far Trace has been tested on its own repo and on synthetic test projects.
- **When it adds least.** If you already write careful commit messages, run CI and review every PR, Trace adds less. It pays off most when agents make many changes, several work in parallel, work moves between sessions, or you need an audit trail you can trust.

## How it works (the 30-second version)

Think of it as a notebook that every builder in your house must keep:

1. **Write a page** for each job: why, what, risk (`trace log`).
2. **Seal the page** with a fingerprint and commit it with the code (`trace commit`).
3. **Every seal goes onto one receipt roll** (`trace/events.tsv`), and each line contains the hash of the line before it. Tear out or rewrite a line and the chain breaks.
4. **Test runs become receipts too**, with the real output saved as evidence (`trace verify`).
5. **An inspector** compares the notebook against Git and the evidence whenever you ask (`trace audit`).
6. **A one-page cover** (`MAIN.md`) tells the next reader where things stand.

```text
your-project/
├── MAIN.md                      ← one-page overview, read first (≤60 lines)
└── trace/
    ├── config                   ← test command, ignore rules, size limits
    ├── events.tsv               ← append-only hash chain of everything that happened
    ├── logs/log1/log1.1.md      ← one note per task (≤40 lines)
    ├── evidence/log1.1-1.txt    ← real test output
    └── snapshots/s001.md        ← "where we are now" pages for new sessions (≤80 lines)
```

## Install

Requires [Rust](https://rustup.rs) and Git.

```sh
git clone https://github.com/Doberlius/Trace && cd Trace
cargo install --path . --locked      # puts `trace` on your PATH
```

Then in any project:

```sh
cd your-project
trace init            # plain setup
trace init --hooks    # setup + AI-agent instructions and edit hook (recommended with AI)
```

Then open `trace/config` and set your test command, e.g. `test = cargo test` or `test = npm test`.

## Your first change, step by step

```sh
$ trace status
project v0.1.0 | 0 log(s) | snapshot: none
draft: none | uncommitted: 0 file(s)
no recorded audit
next: nothing to record

# ...edit some code...

$ trace log "Add subtract function"
drafted log1.1 (2 file(s)) at trace/logs/log1/log1.1.md
next: replace the TODO lines in Why/What/Risk, then `trace commit log1.1`
```

Open the draft. Trace already filled in the header and the file list; you replace the three TODO lines:

```markdown
---
id: log1.1
title: Add subtract function
tests: [python test_calc.py]
...
---
## Why
Users need to subtract numbers, not only add them.
## What
- calc.py: new `subtract(a, b)`.
- test_calc.py: one test for it.
## Risk
New function only; nothing else changes. Undo: `trace rollback log1.1`.
## Files
- M calc.py d05a819021d5
- M test_calc.py df0fceffb03a
```

```sh
$ trace commit log1.1
sealed log1.1 (2 file(s)) in commit 31c7e2053fdd

$ trace verify
log1.1 TESTED: 1 command(s), 0 failed, 67 ms; evidence trace/evidence/log1.1-1.txt
```

That's the whole routine: **log → fill in → commit → (verify)**. One note per task, not per edit.

## Using it with AI assistants

Run `trace init --hooks` once. It writes:

| File | Read by | Purpose |
|---|---|---|
| `AGENTS.md` | Codex, Cursor and most coding agents | 8 lines: how to record changes here |
| `CLAUDE.md` | Claude Code | `@AGENTS.md`, so Claude loads the same rules |
| `.claude/settings.json` | Claude Code | a hook that notes every file the AI edits |

After that, a fresh AI session needs no explanation from you. It reads `MAIN.md`, runs `trace status`, does your task, then logs and commits it. You keep giving normal instructions ("fix the login bug"), and the record keeps itself.

**Passing work between agents** (or to a human reviewer) is one command:

```text
$ trace handoff review log1.12
# Handoff: review log1.12
Written 2026-12-21T14:40:12Z. True then; it may have moved on: run `trace status` and `git log -3` before acting.
Project: Trace v0.3.0 | 15 log(s) | snapshot s004 | HEAD 4c7f030
Working tree: clean
Read first: MAIN.md (state), AGENTS.md (how to record work).

## log1.12 TESTED: Stabilize for heavy workload and manipulation
commit: 927d1f6 | files: README.md, SPEC.md, src/cmd_audit.rs, … +14 more
evidence: trace/evidence/log1.12-1.txt (1 command(s), 0 failed)
links: depends log1.11 | related log1.8, log1.11
changed later by: log1.13, log1.14, log1.15

## Start with
trace show log1.12
git show 927d1f6
trace audit --rerun log1.12
```

Paste it into the new agent's first message. It gets the facts (about 250 tokens), not the previous agent's memory, which is what you want for an independent review.

If an agent forgets, nothing slips through quietly. `status` shows the uncommitted files, whatever changed them. (The edit hook only sees the AI's edit tools, not files changed by shell commands; `trace log` reads Git, so it lists both.) `audit` reports any commit without a note.

## Command reference

Every command accepts `--json`. Exit codes: **0** ok · **1** findings · **2** usage error.

### Daily use

| Command | What it does |
|---|---|
| `trace status` | One screen: version, open draft, uncommitted files, last recorded audit, and a `next:` hint for bookkeeping. |
| `trace log "title"` | Drafts a note for your current changes, with files and fingerprints filled in. `--thread log3` continues earlier work as `log3.2`, `log3.3`, … `--only <files>` lists just those and `--owner NAME` says whose draft it is, for folders shared by several agents. `--refresh <id>` re-reads a draft's files (`--only` adds some). |
| `trace commit [id]` | Checks the draft, seals it and makes **one Git commit** with code and note together. `--only <files or folders>` commits just those and leaves the rest, e.g. another agent's half-done work, uncommitted. `--patch <file>` takes only some lines of a shared file. Both need the note's id. A draft made with `--only` or `--owner` commits only its own files. `--trailer "Co-Authored-By: …"` adds commit trailers. |
| `trace verify [id]` | Runs your test command and saves the output as evidence. Marks the note **TESTED** or **FAILED**. Hung tests are killed after `test.timeout`. |
| `trace approve <id> --note "I like it" [--file shot.png]` | For results no test can judge. Stores what the person said, plus the file's size and fingerprint (not a copy). Optional; the status stays, with `APPROVED` shown next to it. |

### Looking things up

| Command | What it does |
|---|---|
| `trace history [thread]` | All notes, newest first, with status. `--file src/x.rs` shows only notes that touched a file. |
| `trace show <id>` | One full note plus everything that happened to it (sealed, tested, rolled back). |
| `trace deps <id>` | How notes connect: what it depends on, what it replaced, what came after. |
| `trace handoff [task]` | **Pass work to another agent or person.** Prints a one-screen briefing to paste into their first message: project state, and for every log id you mention its commit, files, test evidence and later changes, plus the commands to start with. `trace handoff review log1.3` · no task = continue the current work. Records nothing. |
| `trace regression [files]` | **Run before editing risky code.** Past notes on those files, failed runs, what a person approved, files that usually change together, and which tests cover them. Defaults to your uncommitted changes. |

### Checking

| Command | What it does |
|---|---|
| `trace validate` | Fast offline check: note format, hash chain, seals, IDs, size limits. `--strict` counts warnings as failures. |
| `trace audit` | Full check against Git history and evidence (see the table below). Report-only. |
| `trace audit --full` | Check all history, not just since the last recorded audit. |
| `trace audit --rerun <id>` | Re-run that note's tests at its recorded commit in a temporary worktree and compare with the stored result. Catches faked test results; reports flaky tests as flaky. |
| `trace audit --record` | Save the audit result in the chain and commit it, so later audits only check newer history. |
| `trace audit --fix-main` | Regenerate `MAIN.md`'s generated block (e.g. after a merge). |

### Milestones and undo

| Command | What it does |
|---|---|
| `trace snapshot` | Drafts a "where we are now" page (architecture, features, known bugs, open tasks) for new sessions. `--version 1.2.0` sets the version; `--commit` seals it. |
| `trace rollback <id>` | **Shows a plan only.** With `--yes` (after a human approves) it reverts that change's code as a *new* note. The original stays, marked ROLLED_BACK. Your untracked files are left alone. History is never rewritten. |
| `trace init [--hooks] [--baseline]` | One-time setup (see above). Safe to re-run; in a fresh clone it registers the `MAIN.md` merge driver. `--baseline`: in an existing project, commits everything that is there once as the starting point, without a note. |

### Note statuses

`DRAFT` → `IMPLEMENTED` (sealed) → `TESTED` or `FAILED` (by `verify`) → optionally `ROLLED_BACK`.
These are facts recorded by commands. Nobody can type "verified" by hand.

## What `trace audit` catches

| Someone… | Finding |
|---|---|
| edits a sealed note | `seal-mismatch` |
| edits stored test output | `evidence-tampered` |
| fakes a passing result (`--rerun`) | `evidence-unreproducible` |
| rewrites or reorders the event chain | `events-rewritten`, `chain-*` |
| deletes a note | `seal-missing` |
| commits code without a note | `unlogged-commit` |
| commits a note whose file list doesn't match its commit | `log-diff` |
| weakens the test command or hides folders via `trace/config` without a note | `config-changed-unlogged` |
| erases committed records with `git reset --hard` | `history-rewritten` |
| reuses another commit's `Trace-Log:` trailer | `trailer-mismatch` |
| lets `MAIN.md` drift from the records | `main-stale` |

## Configuration (`trace/config`)

```ini
version = 0.1.0
test = cargo test          # repeat the key for several commands
test.timeout = 900         # seconds before a hung test is killed
ignore = target/           # paths that never need a note (repeatable)
asset = *.blend            # big files Git ignores: record size + fingerprint (repeatable)
limit.main = 60            # max lines: MAIN.md / notes (file list not counted) / snapshots
limit.log = 40
limit.snapshot = 80
evidence.max_lines = 500
```

Changes to the test command, ignore rules or limits are themselves audited. Make them in a logged task.

**Files outside Git** (renders, videos, scenes): with `asset` patterns, each `trace commit` updates `trace/assets.tsv` with their size and fingerprint. `trace rollback` then names the ones it can't bring back. Trace never stores the files themselves, so keep your own backups.

## Teams, branches and heavy use

- **Branches and worktrees** in one clone always get distinct IDs, so merges never conflict on notes.
- **`MAIN.md` merges itself** through a built-in Git merge driver; run `trace audit --fix-main` after a merge.
- **Squash merges and rebases** are understood; records stay valid.
- **Parallel agents:** give each its own Git worktree; that keeps their work fully apart. In one shared folder, Trace's own files are safe (writers take turns through a lock file, and a crashed process's lock is taken over after 30 s), but Git can't tell whose edit is whose:
  - Each agent drafts its own files: `trace log "title" --owner A --only src/a.py`, then `trace commit log1.1`. Several drafts can be open at once.
  - Two agents in one file: `git diff -U0 --output=my.patch -- src/shared.py`, delete the other agent's hunks, `trace commit log1.1 --patch my.patch`. Without it the whole file is committed, with a note if another draft lists it or it changed after the draft was made.
- **Large histories:** measured at 2,000 notes on Windows: `log` ~0.36 s, `commit` ~0.6 s, `status` ~0.35 s, `audit` ~0.8 s.
- **Several machines:** run `git fetch` before `trace log`. If two machines pick the same ID offline, the merge stops with a conflict and `validate` reports it. Nothing is lost silently; you fix it by hand.

## Guarantees

- Sealed notes, snapshots, evidence and `trace/events.tsv` are append-only. Any edit is detected.
- A note's file list matches its commit exactly.
- Nothing is summarized or deleted. Snapshots link to notes and never replace them.
- No destructive Git commands. Rollback is a new commit and needs explicit approval.
- Works without any AI connected. It's a plain CLI on top of Git.

## Honest limits

- Trace **detects** tampering; it can't **prevent** it. Someone with write access can still change files, but the audit will say so.
- `history-rewritten` relies on Git's reflog, which expires (by default after 90 days for unreachable entries).
- Hashes prove evidence wasn't changed, not that it was true. Use `audit --rerun` for that, which costs a test run.
- `trace approve` stores what someone typed. It doesn't prove who said it.
- In a shared folder, Trace can't see that another agent's lines were already in a file you commit whole, unless that agent has a draft listing it. Check the `+/-` counts, or use worktrees.
- Trace records what happened. It does not review code quality; use pull requests or a reviewer for that.

## More

- Full design and every decision: [SPEC.md](SPEC.md)
- Trace records its own development with Trace: see `MAIN.md` and `trace history` in this repo.
- Issues and ideas: https://github.com/Doberlius/Trace/issues

## License

Apache License 2.0: see [LICENSE](LICENSE).
