<!-- trace:agents:begin -->
## Trace: how changes are recorded here
Trace stores a record of each change; it never blocks your task. Context: `MAIN.md`, `trace status`.
- Before editing, optional: `trace regression <files>` and `trace show <id>` for past work on those files.
- After a task: `trace log "title"` (`--thread logN` to continue earlier work), replace the TODO lines, `trace commit` (`--only <files>` if the tree also holds someone else's unfinished work). One log per task, not per edit.
- Optional: `trace verify` stores test output as evidence.
Never edit sealed logs, evidence, snapshots or `trace/events.tsv`. Never run `trace rollback --yes` without the user's approval.
<!-- trace:agents:end -->
