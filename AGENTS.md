<!-- trace:agents:begin -->
## Trace: how changes are recorded here
Every change is recorded with Trace (`trace --help`). Start with `MAIN.md` and `trace status`; follow its `next:` line.
1. Before editing: `trace regression <files>`; read relevant logs with `trace show <id>`.
2. After editing: `trace log "title"` (`--thread logN` to continue earlier work), replace the TODO lines, `trace commit`.
3. `trace verify`. If FAILED: read the evidence file, fix, and log the fix.
4. Ask an independent reviewer (the `trace-auditor` subagent, or a human) for `trace verdict`. Never give your own work PASS.
5. Run `trace audit` before you finish.
Never edit sealed logs, evidence, snapshots or `trace/events.tsv`. Never run `trace rollback --yes` without the user's approval.
<!-- trace:agents:end -->
