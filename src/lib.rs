//! Trace: auditable change history for AI agents and humans. See SPEC.md.

pub mod changes;
pub mod cmd_init;
pub mod cmd_log;
pub mod cmd_read;
pub mod cmd_validate;
pub mod cmd_verify;
pub mod config;
pub mod events;
pub mod findings;
pub mod gitcommit;
pub mod logfile;
pub mod model;
pub mod util;
