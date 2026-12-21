//! Trace: auditable change history for AI agents and humans. See SPEC.md.

pub mod changes;
pub mod cmd_audit;
pub mod cmd_deps;
pub mod cmd_handoff;
pub mod cmd_hooks;
pub mod cmd_init;
pub mod cmd_log;
pub mod cmd_read;
pub mod cmd_rollback;
pub mod cmd_snapshot;
pub mod cmd_status;
pub mod cmd_validate;
pub mod cmd_verify;
pub mod config;
pub mod events;
pub mod findings;
pub mod gitcommit;
pub mod gitlog;
pub mod ids;
pub mod lock;
pub mod logfile;
pub mod main_md;
pub mod model;
pub mod undo;
pub mod util;
