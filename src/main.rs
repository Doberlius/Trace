use clap::{Parser, Subcommand};
use std::path::PathBuf;
use std::process::ExitCode;
use trace::{cmd_init, cmd_log, cmd_read, cmd_validate, util};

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
    /// Draft a log for the current uncommitted change
    Log {
        title: String,
        /// Continue an existing thread (e.g. log1) instead of starting a new one
        #[arg(long)]
        thread: Option<String>,
    },
    /// Seal the draft log and commit it together with the code
    Commit,
    /// List logs, newest first
    History {
        thread: Option<String>,
        #[arg(long)]
        file: Option<String>,
    },
    /// Show one log and its events
    Show { id: String },
    /// Run configured tests and record evidence
    Verify { id: Option<String> },
    /// Record an auditor verdict: PASS, NEEDS_REVISION or REJECTED
    Verdict {
        id: String,
        verdict: String,
        #[arg(long)]
        note: String,
    },
    /// Fast offline structure check of logs, events and limits
    Validate {
        /// Treat warnings as failures
        #[arg(long)]
        strict: bool,
    },
    /// Validate, then compare records against git and project state
    Audit {
        #[arg(long)]
        full: bool,
        #[arg(long)]
        strict: bool,
    },
    /// Write a new project snapshot
    Snapshot {
        #[arg(long)]
        version: Option<String>,
    },
    /// Show a log's dependency graph
    Deps { id: String },
    /// List regression risks for files about to change
    Regression { files: Vec<String> },
    /// Revert a logged change with git revert (asks for confirmation)
    Rollback {
        id: String,
        #[arg(long)]
        yes: bool,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let code = match cli.cmd {
        Cmd::Init { hooks: true } => todo_cmd("init --hooks", 7),
        Cmd::Init { hooks: false } => cmd_init::run(&cwd, cli.json),
        Cmd::Validate { strict } => with_root(&cwd, |r| cmd_validate::run(r, cli.json, strict)),
        Cmd::Log { title, thread } => {
            with_root(&cwd, |r| cmd_log::run_log(r, &title, thread.as_deref(), cli.json))
        }
        Cmd::Commit => with_root(&cwd, |r| cmd_log::run_commit(r, cli.json)),
        Cmd::History { thread, file } => with_root(&cwd, |r| {
            cmd_read::run_history(r, thread.as_deref(), file.as_deref(), cli.json)
        }),
        Cmd::Show { id } => with_root(&cwd, |r| cmd_read::run_show(r, &id, cli.json)),
        Cmd::Verify { .. } => todo_cmd("verify", 3),
        Cmd::Verdict { .. } => todo_cmd("verdict", 3),
        Cmd::Audit { .. } => todo_cmd("audit", 4),
        Cmd::Status => todo_cmd("status", 4),
        Cmd::Snapshot { .. } => todo_cmd("snapshot", 5),
        Cmd::Deps { .. } => todo_cmd("deps", 5),
        Cmd::Regression { .. } => todo_cmd("regression", 5),
        Cmd::Rollback { .. } => todo_cmd("rollback", 6),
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

fn todo_cmd(name: &str, milestone: u8) -> i32 {
    eprintln!("trace {name}: not implemented yet (milestone {milestone}, see SPEC.md)");
    2
}
