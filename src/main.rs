use clap::{Parser, Subcommand};
use std::path::PathBuf;
use std::process::ExitCode;
use trace::{cmd_approve, cmd_audit, cmd_deps, cmd_handoff, cmd_hooks, cmd_init, cmd_log, cmd_read, cmd_rollback, cmd_snapshot, cmd_status, cmd_validate, cmd_verify, util};

/// Auditable change history for AI agents and humans.
/// Exit codes: 0 ok, 1 findings, 2 usage error.
#[derive(Parser)]
#[command(name = "trace", version = env!("TRACE_VERSION"))]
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
        /// Also install the Claude Code edit-recording hook and agent instructions
        #[arg(long)]
        hooks: bool,
        /// Existing project: commit all current files once as the starting point, without a log
        #[arg(long)]
        baseline: bool,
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
        #[arg(required_unless_present = "refresh")]
        title: Option<String>,
        /// Continue an existing thread (e.g. log1) instead of starting a new one
        #[arg(long)]
        thread: Option<String>,
        /// Who the draft belongs to, when several agents share this folder
        #[arg(long, value_name = "NAME")]
        owner: Option<String>,
        /// List only these files or folders; needed while another draft is open
        #[arg(long, value_name = "PATH", num_args = 1..)]
        only: Vec<String>,
        /// Re-read this draft's files instead of making a new one; --only adds files to it
        #[arg(long, value_name = "ID", conflicts_with_all = ["title", "thread", "owner"])]
        refresh: Option<String>,
    },
    /// Seal the draft log and commit it together with the code
    Commit {
        /// The draft to commit. Needed with --only or --patch, when the draft has an owner,
        /// and when several drafts are open
        id: Option<String>,
        /// Commit only these files or folders; everything else stays uncommitted
        #[arg(long, value_name = "PATH", num_args = 1..)]
        only: Vec<String>,
        /// Commit only the changes in this patch (from `git diff`, - for stdin) from the files it
        /// names, e.g. when two agents edited one file
        #[arg(long, value_name = "FILE")]
        patch: Option<String>,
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
    /// Print a short briefing for another agent or person: `trace handoff review log1.3`.
    /// Log ids in the task get their commit, files, evidence and later changes. Read-only
    Handoff {
        /// What the next agent should do (quotes optional). Default: continue the open draft or latest log
        task: Vec<String>,
    },
    /// Optional: run the configured tests and store their output as evidence (TESTED/FAILED)
    Verify {
        /// Log to verify (default: the most recently sealed log)
        id: Option<String>,
        #[arg(long)]
        trailer: Vec<String>,
    },
    /// Optional: record that a person approved a result tests can't judge (a picture, a sound)
    Approve {
        id: String,
        /// What they said, in their words
        #[arg(long)]
        note: String,
        /// File that was approved; its size and fingerprint are stored, not a copy (repeatable)
        #[arg(long, value_name = "PATH")]
        file: Vec<String>,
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
        /// Re-run this log's tests at its recorded commit and compare with the stored result (repeatable)
        #[arg(long, value_name = "ID")]
        rerun: Vec<String>,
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

/// A reader that stops early (`trace status | head -1`) closes stdout; behave like a normal
/// CLI tool and exit quietly instead of panicking. Work done before printing is already saved.
fn quiet_on_closed_pipe() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let msg = info
            .payload()
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| info.payload().downcast_ref::<&str>().copied())
            .unwrap_or("");
        if msg.contains("failed printing to stdout") {
            trace::lock::release_on_exit();
            std::process::exit(0);
        }
        default(info);
    }));
}

fn main() -> ExitCode {
    quiet_on_closed_pipe();
    let cli = Cli::parse();
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let code = match cli.cmd {
        Cmd::Init { hooks, baseline } => {
            let mut code = 0;
            if util::find_root(&cwd).is_none() || !(hooks || baseline) {
                code = cmd_init::run(&cwd, cli.json, hooks || baseline);
            }
            if code == 0 && hooks {
                code = with_root(&cwd, |r| cmd_hooks::install(r, cli.json, baseline));
            }
            if code == 0 && baseline {
                code = with_root_locked(&cwd, |r| cmd_init::baseline(r, cli.json));
            }
            code
        }
        Cmd::Hook { event } => cmd_hooks::run_hook(&event),
        Cmd::MergeMain { base, ours, theirs } => trace::main_md::merge_driver(&base, &ours, &theirs),
        Cmd::Validate { strict } => with_root(&cwd, |r| cmd_validate::run(r, cli.json, strict)),
        Cmd::Log { title, thread, owner, only, refresh } => with_root_locked(&cwd, |r| {
            if let Some(id) = &refresh {
                return cmd_log::run_refresh(r, &cwd, id, &only, cli.json);
            }
            let title = title.as_deref().unwrap_or_default();
            let args = cmd_log::LogArgs { title, thread: thread.as_deref(), owner: owner.as_deref(), only: &only };
            cmd_log::run_log(r, &cwd, &args, cli.json)
        }),
        Cmd::Commit { id, only, patch, trailer } => with_root_locked(&cwd, |r| {
            let args = cmd_log::CommitArgs { id: id.as_deref(), only: &only, patch: patch.as_deref(), trailers: &trailer };
            cmd_log::run_commit(r, &cwd, &args, cli.json)
        }),
        Cmd::Approve { id, note, file, trailer } => with_root_locked(&cwd, |r| {
            let args = cmd_approve::ApproveArgs { id: &id, note: &note, files: &file, trailers: &trailer };
            cmd_approve::run(r, &cwd, &args, cli.json)
        }),
        Cmd::History { thread, file } => with_root(&cwd, |r| {
            cmd_read::run_history(r, thread.as_deref(), file.as_deref(), cli.json)
        }),
        Cmd::Show { id } => with_root(&cwd, |r| cmd_read::run_show(r, &id, cli.json)),
        Cmd::Handoff { task } => with_root(&cwd, |r| cmd_handoff::run(r, &task, cli.json)),
        Cmd::Verify { id, trailer } => {
            with_root(&cwd, |r| cmd_verify::run_verify(r, id.as_deref(), &trailer, cli.json))
        }
        Cmd::Audit { full, strict, record, fix_main, rerun, trailer } => {
            let run = |r: &std::path::Path| {
                let args = cmd_audit::AuditArgs { full, strict, record, fix_main, rerun: &rerun, trailers: &trailer };
                cmd_audit::run(r, &args, cli.json)
            };
            if record || fix_main {
                with_root_locked(&cwd, run)
            } else {
                with_root(&cwd, run)
            }
        }
        Cmd::Status => with_root(&cwd, |r| cmd_status::run(r, cli.json)),
        Cmd::Snapshot { version, commit, trailer } => with_root_locked(&cwd, |r| {
            let args = cmd_snapshot::SnapshotArgs { version: version.as_deref(), commit, trailers: &trailer };
            cmd_snapshot::run(r, &args, cli.json)
        }),
        Cmd::Deps { id } => with_root(&cwd, |r| cmd_deps::run_deps(r, &id, cli.json)),
        Cmd::Regression { files } => with_root(&cwd, |r| cmd_deps::run_regression(r, &files, cli.json)),
        Cmd::Rollback { id, yes, trailer } => with_root_locked(&cwd, |r| {
            cmd_rollback::run(r, &cmd_rollback::RollbackArgs { id: &id, yes, trailers: &trailer }, cli.json)
        }),
    };
    ExitCode::from(code as u8)
}

/// Like `with_root`, holding the checkout's write lock for the whole command.
fn with_root_locked(cwd: &std::path::Path, f: impl FnOnce(&std::path::Path) -> i32) -> i32 {
    with_root(cwd, |r| match trace::lock::acquire(r) {
        Ok(_lock) => f(r),
        Err(e) => {
            eprintln!("trace: {e}");
            2
        }
    })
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
