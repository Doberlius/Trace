//! Optional AI layer (`trace init --hooks`) and the hook runtime (`trace hook <event>`).
//! Nothing here is needed for Trace to work; it only helps Claude Code sessions follow it.

use crate::changes;
use crate::cmd_log::{load_config, PLACEHOLDER};
use crate::model::Project;
use crate::util::{self, json_str};
use std::fs;
use std::io::Read;
use std::path::Path;
use std::process::Command;

pub const PENDING: &str = "trace/.pending";
const AGENTS_BEGIN: &str = "<!-- trace:agents:begin -->";
const AGENTS_END: &str = "<!-- trace:agents:end -->";

const HOOKS_JSON: &str = r#""hooks": {
    "PostToolUse": [
      {
        "matcher": "Write|Edit|MultiEdit|NotebookEdit",
        "hooks": [{ "type": "command", "command": "trace hook post-tool" }]
      }
    ],
    "Stop": [
      {
        "hooks": [{ "type": "command", "command": "trace hook stop" }]
      }
    ]
  }"#;

const AGENTS_BLOCK: &str = "## Trace: how changes are recorded here
Every change is recorded with Trace (`trace --help`). Start with `MAIN.md` and `trace status`; follow its `next:` line.
1. Before editing: `trace regression <files>`; read relevant logs with `trace show <id>`.
2. After editing: `trace log \"title\"` (`--thread logN` to continue earlier work), replace the TODO lines, `trace commit`.
3. `trace verify`. If FAILED: read the evidence file, fix, and log the fix.
4. Ask an independent reviewer (the `trace-auditor` subagent, or a human) for `trace verdict`. Never give your own work PASS.
5. Run `trace audit` before you finish.
Never edit sealed logs, evidence, snapshots or `trace/events.tsv`. Never run `trace rollback --yes` without the user's approval.";

const AUDITOR: &str = "---
name: trace-auditor
description: Independent auditor for Trace change logs. Give it ONLY a log id (e.g. log1.4), never your own summary. It checks the real diff, test evidence and records, then records PASS, NEEDS_REVISION or REJECTED with `trace verdict`. Use after `trace verify` reports TESTED.
tools: Read, Grep, Glob, Bash
---
You audit one Trace log. You did not write the change. Trust nothing the log claims until the repository confirms it.

Rules:
- Read-only. Do not edit, create or delete files. The only command that may write is the final `trace verdict`.
- Bash only for `trace` and `git` read commands (show, log, diff, status, audit, regression, deps, history).
- Never run `trace commit`, `trace verify`, `trace rollback`, `trace snapshot`, or any git command that changes state.

Steps:
1. `trace show <id>`: read Why/What/Risk, `files`, `tests`, and the events (latest TESTED run and its evidence file).
2. Find the sealing commit: `git log --format=%H --diff-filter=A -- <log path>`. Read the real diff: `git show <commit> -- <each file>`.
3. Compare the diff with What and Risk. Look for changes the log does not explain, claims the diff does not support, and bugs.
4. Read the evidence file. Did the tests pass, and do they exercise the changed code? A green run of unrelated tests is weak evidence.
5. `trace regression <files>` and `trace deps <id>`: does the change endanger earlier fixes or dependent logs?
6. `trace audit`: any ERROR about this log is disqualifying.

Verdict:
- PASS: diff matches the log, nothing unexplained, relevant tests pass, no audit errors.
- NEEDS_REVISION: fixable gaps (inaccurate description, missing or weak tests, minor bugs).
- REJECTED: wrong approach, harmful change, or claims that cannot be verified.

Record it as one line citing evidence (commit, file:line, evidence file):
`trace verdict <id> <PASS|NEEDS_REVISION|REJECTED> --by trace-auditor --note \"<findings and evidence>\"`

Reply with the verdict and 3-6 evidence bullets.
";

// ---------- install ----------

pub fn install(root: &Path, json: bool) -> i32 {
    let mut done: Vec<String> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    if let Err(e) = install_settings(root, &mut done, &mut warnings)
        .and_then(|_| write_if_missing(root, ".claude/agents/trace-auditor.md", AUDITOR, &mut done))
        .and_then(|_| install_agents_md(root, &mut done))
    {
        eprintln!("trace init --hooks: {e}");
        return 2;
    }
    let on_path = Command::new("trace").arg("--version").output().is_ok_and(|o| o.status.success());
    if !on_path {
        warnings.push("`trace` is not on PATH, so the hooks cannot run; install it (e.g. `cargo install --path <trace repo>`)".into());
    }
    if json {
        let d: Vec<String> = done.iter().map(|s| json_str(s)).collect();
        let w: Vec<String> = warnings.iter().map(|s| json_str(s)).collect();
        println!("{{\"ok\":true,\"done\":[{}],\"warnings\":[{}]}}", d.join(","), w.join(","));
    } else {
        for d in &done {
            println!("  {d}");
        }
        for w in &warnings {
            println!("warn: {w}");
        }
        println!("next: record this setup: `trace log \"Add Trace agent hooks\"`, fill it, `trace commit`");
    }
    0
}

fn write_if_missing(root: &Path, rel: &str, content: &str, done: &mut Vec<String>) -> Result<(), String> {
    let path = root.join(rel);
    if path.exists() {
        done.push(format!("{rel} exists: left unchanged"));
        return Ok(());
    }
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    fs::write(&path, content).map_err(|e| format!("{rel}: {e}"))?;
    done.push(format!("{rel} created"));
    Ok(())
}

/// Add the hooks to .claude/settings.json without ever overwriting existing settings.
fn install_settings(root: &Path, done: &mut Vec<String>, warnings: &mut Vec<String>) -> Result<(), String> {
    let rel = ".claude/settings.json";
    let path = root.join(rel);
    let Ok(text) = fs::read_to_string(&path) else {
        return write_if_missing(root, rel, &format!("{{\n  {HOOKS_JSON}\n}}\n"), done);
    };
    if text.contains("trace hook ") {
        done.push(format!("{rel}: trace hooks already present"));
        return Ok(());
    }
    if text.contains("\"hooks\"") {
        warnings.push(format!("{rel} already has hooks; merge these by hand:\n  {HOOKS_JSON}"));
        return Ok(());
    }
    let Some(brace) = text.find('{') else {
        warnings.push(format!("{rel} is not a JSON object; left unchanged"));
        return Ok(());
    };
    let rest = text[brace + 1..].trim_start();
    let sep = if rest.starts_with('}') { "" } else { "," };
    let new = format!("{}{{\n  {HOOKS_JSON}{sep}\n  {}", &text[..brace], rest);
    fs::write(&path, new).map_err(|e| format!("{rel}: {e}"))?;
    done.push(format!("{rel}: hooks added"));
    Ok(())
}

/// Instruction block in AGENTS.md; CLAUDE.md imports it instead of repeating it.
fn install_agents_md(root: &Path, done: &mut Vec<String>) -> Result<(), String> {
    let agents = root.join("AGENTS.md");
    let text = fs::read_to_string(&agents).unwrap_or_default();
    if text.contains(AGENTS_BEGIN) {
        done.push("AGENTS.md: trace block already present".into());
    } else {
        let mut out = text.clone();
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&format!("{AGENTS_BEGIN}\n{AGENTS_BLOCK}\n{AGENTS_END}\n"));
        fs::write(&agents, out).map_err(|e| format!("AGENTS.md: {e}"))?;
        done.push(format!("AGENTS.md: trace block {}", if text.is_empty() { "created" } else { "appended" }));
    }
    let claude = root.join("CLAUDE.md");
    let ctext = fs::read_to_string(&claude).unwrap_or_default();
    if ctext.contains("@AGENTS.md") {
        done.push("CLAUDE.md: already imports AGENTS.md".into());
    } else {
        let mut out = ctext.clone();
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str("@AGENTS.md\n");
        fs::write(&claude, out).map_err(|e| format!("CLAUDE.md: {e}"))?;
        done.push(format!("CLAUDE.md: `@AGENTS.md` import {}", if ctext.is_empty() { "created" } else { "added" }));
    }
    Ok(())
}

// ---------- hook runtime ----------

/// Value of a string field in hook JSON input (first occurrence), with escapes decoded.
pub fn json_field(input: &str, key: &str) -> Option<String> {
    let at = input.find(&format!("\"{key}\""))? + key.len() + 2;
    let rest = input[at..].trim_start().strip_prefix(':')?.trim_start().strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = rest.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some(out),
            '\\' => match chars.next()? {
                'n' => out.push('\n'),
                't' => out.push('\t'),
                'u' => {
                    let hex: String = chars.by_ref().take(4).collect();
                    out.push(char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?);
                }
                other => out.push(other),
            },
            c => out.push(c),
        }
    }
    None
}

fn json_true(input: &str, key: &str) -> bool {
    input
        .find(&format!("\"{key}\""))
        .map(|at| input[at + key.len() + 2..].trim_start().trim_start_matches(':').trim_start().starts_with("true"))
        .unwrap_or(false)
}

/// Make an absolute path relative to root (case-insensitive on the drive/prefix for Windows).
fn relative(root: &Path, file: &str) -> Option<String> {
    let file = file.replace('\\', "/");
    let root = root.to_string_lossy().replace('\\', "/");
    let root = root.trim_end_matches('/');
    if file.len() > root.len() && file[..root.len()].eq_ignore_ascii_case(root) {
        return file[root.len()..].strip_prefix('/').map(String::from);
    }
    (!file.contains(':') && !file.starts_with('/')).then_some(file)
}

/// `trace hook <event>`: reads Claude Code's JSON from stdin. Never breaks the session:
/// post-tool always exits 0; stop exits 2 (Claude sees the message) only once per stop.
pub fn run_hook(event: &str) -> i32 {
    let mut input = String::new();
    let _ = std::io::stdin().read_to_string(&mut input);
    let cwd = json_field(&input, "cwd")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_default();
    let Some(root) = util::find_root(&cwd) else { return 0 };
    match event {
        "post-tool" => {
            let edited = json_field(&input, "file_path").or_else(|| json_field(&input, "notebook_path"));
            if let Some(rel) = edited.and_then(|f| relative(&root, &f)) {
                if !rel.starts_with("trace/") {
                    record_pending(&root, &rel);
                }
            }
            0
        }
        "stop" => {
            if json_true(&input, "stop_hook_active") {
                return 0;
            }
            match stop_message(&root) {
                Some(msg) => {
                    eprintln!("{msg}");
                    2
                }
                None => 0,
            }
        }
        _ => 0,
    }
}

fn record_pending(root: &Path, rel: &str) {
    let path = root.join(PENDING);
    let text = fs::read_to_string(&path).unwrap_or_default();
    if text.lines().any(|l| l == rel) {
        return;
    }
    let _ = fs::write(&path, format!("{text}{rel}\n"));
}

/// Paths the agent edited this session (from the PostToolUse hook).
pub fn pending(root: &Path) -> Vec<String> {
    fs::read_to_string(root.join(PENDING)).map(|t| t.lines().map(String::from).collect()).unwrap_or_default()
}

pub fn clear_pending(root: &Path) {
    let _ = fs::remove_file(root.join(PENDING));
}

fn stop_message(root: &Path) -> Option<String> {
    let p = Project::load(root);
    if let Some(d) = p.drafts().first() {
        if d.text.contains(&format!("{PLACEHOLDER}:")) {
            return Some(format!("Trace: draft {} is unfinished. Fill Why/What/Risk in {}, then `trace commit` and `trace verify`, or tell the user why not.", d.id, d.rel));
        }
        return Some(format!("Trace: draft {} is not committed. Run `trace commit` and `trace verify`, or tell the user why not.", d.id));
    }
    let cfg = load_config(root).ok()?;
    let changed = changes::current(root, &cfg.all("ignore")).ok()?;
    if changed.is_empty() {
        return None;
    }
    Some(format!(
        "Trace: {} changed file(s) have no log. Before finishing: `trace log \"title\"`, fill Why/What/Risk, `trace commit`, `trace verify`; or tell the user why not.",
        changed.len()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_fields() {
        let s = r#"{"cwd":"D:\\Coding\\X","tool_input":{"file_path":"D:\\Coding\\X\\src\\a.rs","content":"q\"x"},"stop_hook_active": true}"#;
        assert_eq!(json_field(s, "cwd").unwrap(), r"D:\Coding\X");
        assert_eq!(json_field(s, "file_path").unwrap(), r"D:\Coding\X\src\a.rs");
        assert_eq!(json_field(r#"{"tool_input":{"notebook_path":"n.ipynb"}}"#, "notebook_path").unwrap(), "n.ipynb");
        assert_eq!(json_field(s, "content").unwrap(), "q\"x");
        assert!(json_true(s, "stop_hook_active"));
        assert!(!json_true(r#"{"stop_hook_active":false}"#, "stop_hook_active"));
        assert_eq!(json_field(r#"{"a":"\u00e9"}"#, "a").unwrap(), "é");
    }

    #[test]
    fn relative_paths() {
        let root = Path::new(r"D:\Coding\X");
        assert_eq!(relative(root, r"d:\coding\x\src\a.rs").as_deref(), Some("src/a.rs"));
        assert_eq!(relative(root, "/elsewhere/a.rs"), None);
        assert_eq!(relative(root, r"D:\Coding\Xother\a.rs"), None);
        assert_eq!(relative(root, "src/b.rs").as_deref(), Some("src/b.rs"));
    }
}
