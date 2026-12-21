use clap::{Parser, Subcommand};
use std::path::PathBuf;
use std::process::ExitCode;
use trace::{cmd_audit, cmd_deps, cmd_hooks, cmd_init, cmd_log, cmd_read, cmd_rollback, cmd_snapshot, cmd_status, cmd_validate, cmd_verify, util};

/// Auditable change history for AI agents and humans.
/// Exit codes: 0 ok, 1 findings, 2 usage error.
#[derive(Parser)]
#[command(name = "trace", version)]
struct Cli {
    /// Machine-readable JSON output
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Initialize tracing in the current directory (runs git init if needed)
    Init {
        /// Also install Claude Code hooks, auditor subagent, and agent instructions
        #[arg(long)]
        hooks: bool,
    },
    /// Show project state and the next step
    Status,
    /// Claude Code hook entry point (installed by `init --hooks`)
    #[command(hide = true)]
    Hook { event: String },
    /// Git merge driver for MAIN.md (configured by `init`)
    #[command(hide = true)]
    MergeMain { base: PathBuf, ours: PathBuf, theirs: PathBuf },
    /// Draft a log for the current uncommitted change
    Log {
        title: String,
        /// Continue an existing thread (e.g. log1) instead of starting a new one
        #[arg(long)]
        thread: Option<String>,
    },
    /// Seal the draft log and commit it together with the code
    Commit {
        /// Extra commit trailer, e.g. "Co-Authored-By: Name <email>" (repeatable)
        #[arg(long)]
        trailer: Vec<String>,
    },
    /// List logs, newest first
    History {
        thread: Option<String>,
        #[arg(long)]
        file: Option<String>,
    },
    /// Show one log and its events
    Show { id: String },
    /// Run the log's tests, keep the output as evidence, mark TESTED or FAILED
    Verify {
        /// Log to verify (default: the most recently sealed log)
        id: Option<String>,
        #[arg(long)]
        trailer: Vec<String>,
    },
    /// Record an auditor verdict: PASS, NEEDS_REVISION or REJECTED
    Verdict {
        id: String,
        verdict: String,
        /// Findings and the evidence they rest on
        #[arg(long)]
        note: String,
        /// Who is judging (default: $TRACE_ACTOR, then git user.name)
        #[arg(long)]
        by: Option<String>,
        #[arg(long)]
        trailer: Vec<String>,
    },
    /// Fast offline structure check of logs, events and limits
    Validate {
        /// Treat warnings as failures
        #[arg(long)]
        strict: bool,
    },
    /// Validate, then compare records against git and project state.
    /// Read-only unless --record (append result + commit) or --fix-main (regenerate MAIN.md block)
    Audit {
        /// Check all history, not just since the last recorded PASS audit
        #[arg(long)]
        full: bool,
        /// Treat warnings as failures
        #[arg(long)]
        strict: bool,
        /// Append the result to the event chain and commit it
        #[arg(long)]
        record: bool,
        /// Regenerate MAIN.md's generated block before checking
        #[arg(long)]
        fix_main: bool,
        #[arg(long)]
        trailer: Vec<String>,
    },
    /// Draft a "where we are now" page; `--commit` seals it
    Snapshot {
        /// Set the project version (MAJOR.MINOR.PATCH)
        #[arg(long)]
        version: Option<String>,
        /// Seal the filled-in draft and commit it
        #[arg(long)]
        commit: bool,
        #[arg(long)]
        trailer: Vec<String>,
    },
    /// Show a log's links: depends, supersedes, related, and the reverse
    Deps { id: String },
    /// Before editing: past logs, open issues, co-changed files and tests for these files
    Regression {
        /// Files or folders (default: your uncommitted changes)
        files: Vec<String>,
    },
    /// Undo a logged change's code with git revert, recorded as a new superseding log.
    /// Shows the plan and asks first; agents may pass --yes only after a human approved.
    Rollback {
        id: String,
        /// Skip the confirmation prompt (only after explicit human approval)
        #[arg(long)]
        yes: bool,
        #[arg(long)]
        trailer: Vec<String>,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let code = match cli.cmd {
        Cmd::Init { hooks } => {
            let mut code = 0;
            if util::find_root(&cwd).is_none() || !hooks {
                code = cmd_init::run(&cwd, cli.json && !hooks);
            }
            if code == 0 && hooks {
                code = with_root(&cwd, |r| cmd_hooks::install(r, cli.json));
            }
            code
        }
        Cmd::Hook { event } => cmd_hooks::run_hook(&event),
        Cmd::MergeMain { base, ours, theirs } => trace::main_md::merge_driver(&base, &ours, &theirs),
        Cmd::Validate { strict } => with_root(&cwd, |r| cmd_validate::run(r, cli.json, strict)),
        Cmd::Log { title, thread } => {
            with_root(&cwd, |r| cmd_log::run_log(r, &title, thread.as_deref(), cli.json))
        }
        Cmd::Commit { trailer } => with_root(&cwd, |r| cmd_log::run_commit(r, &trailer, cli.json)),
        Cmd::History { thread, file } => with_root(&cwd, |r| {
            cmd_read::run_history(r, thread.as_deref(), file.as_deref(), cli.json)
        }),
        Cmd::Show { id } => with_root(&cwd, |r| cmd_read::run_show(r, &id, cli.json)),
        Cmd::Verify { id, trailer } => {
            with_root(&cwd, |r| cmd_verify::run_verify(r, id.as_deref(), &trailer, cli.json))
        }
        Cmd::Verdict { id, verdict, note, by, trailer } => with_root(&cwd, |r| {
            let args = cmd_verify::VerdictArgs {
                id: &id,
                verdict: &verdict,
                note: &note,
                by: by.as_deref(),
                trailers: &trailer,
            };
            cmd_verify::run_verdict(r, &args, cli.json)
        }),
        Cmd::Audit { full, strict, record, fix_main, trailer } => with_root(&cwd, |r| {
            let args = cmd_audit::AuditArgs { full, strict, record, fix_main, trailers: &trailer };
            cmd_audit::run(r, &args, cli.json)
        }),
        Cmd::Status => with_root(&cwd, |r| cmd_status::run(r, cli.json)),
        Cmd::Snapshot { version, commit, trailer } => with_root(&cwd, |r| {
            let args = cmd_snapshot::SnapshotArgs { version: version.as_deref(), commit, trailers: &trailer };
            cmd_snapshot::run(r, &args, cli.json)
        }),
        Cmd::Deps { id } => with_root(&cwd, |r| cmd_deps::run_deps(r, &id, cli.json)),
        Cmd::Regression { files } => with_root(&cwd, |r| cmd_deps::run_regression(r, &files, cli.json)),
        Cmd::Rollback { id, yes, trailer } => with_root(&cwd, |r| {
            cmd_rollback::run(r, &cmd_rollback::RollbackArgs { id: &id, yes, trailers: &trailer }, cli.json)
        }),
    };
    ExitCode::from(code as u8)
}

fn with_root(cwd: &std::path::Path, f: impl FnOnce(&std::path::Path) -> i32) -> i32 {
    match util::find_root(cwd) {
        Some(root) => f(&root),
        None => {
            eprintln!("not a trace project (no trace/config here or above); run `trace init`");
            2
        }
    }
}
