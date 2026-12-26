<!-- trace:agents:begin -->
## Trace: how changes are recorded here
Trace stores a record of each change; it never blocks your task. Context: `MAIN.md`, `trace status`.
- Before editing, optional: `trace regression <files>` and `trace show <id>` for past work on those files.
- After a task: `trace log "title"` (`--thread logN` to continue earlier work), replace the TODO lines, `trace commit <id>`. One log per task, not per edit.
- Others working in this folder? `trace log "title" --owner NAME --only <your files>`, and commit only your own draft. Shared file: `trace commit <id> --patch <file>` takes just your lines.
- Optional: `trace verify` stores test output as evidence.
Never edit sealed logs, evidence, snapshots or `trace/events.tsv`. Never run `trace rollback --yes` without the user's approval.
<!-- trace:agents:end -->
