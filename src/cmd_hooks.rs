//! Optional AI layer (`trace init --hooks`) and the hook runtime (`trace hook <event>`).
//! Nothing here is needed for Trace to work; it only helps Claude Code sessions follow it.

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
    ]
  }"#;

const AGENTS_BLOCK: &str = "## Trace: how changes are recorded here
Trace stores a record of each change; it never blocks your task. Context: `MAIN.md`, `trace status`.
- Before editing, optional: `trace regression <files>` and `trace show <id>` for past work on those files.
- After a task: `trace log \"title\"` (`--thread logN` to continue earlier work), replace the TODO lines, `trace commit <id>`. One log per task, not per edit.
- Others working in this folder? `trace log \"title\" --owner NAME --only <your files>`, and commit only your own draft. Shared file: `trace commit <id> --patch <file>` takes just your lines.
- Optional: `trace verify` stores test output as evidence.
Never edit sealed logs, evidence, snapshots or `trace/events.tsv`. Never run `trace rollback --yes` without the user's approval.";

// ---------- install ----------

/// `more`: another init step follows (it prints the JSON result and the next step).
pub fn install(root: &Path, json: bool, more: bool) -> i32 {
    let mut done: Vec<String> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    if let Err(e) = install_settings(root, &mut done, &mut warnings)
        .and_then(|_| install_agents_md(root, &mut done))
    {
        eprintln!("trace init --hooks: {e}");
        return 2;
    }
    let on_path = Command::new("trace").arg("--version").output().is_ok_and(|o| o.status.success());
    if !on_path {
        warnings.push("`trace` is not on PATH, so the hooks cannot run; install it (e.g. `cargo install --path <trace repo>`)".into());
    }
    if json && more {
        return 0;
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
        if !more {
            println!("next: record this setup: `trace log \"Add Trace agent hooks\"`, fill it, `trace commit`");
        }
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

/// Make an absolute path relative to root (case-insensitive on the drive/prefix for Windows).
pub(crate) fn relative(root: &Path, file: &str) -> Option<String> {
    let file = file.replace('\\', "/");
    let root = root.to_string_lossy().replace('\\', "/");
    let root = root.trim_end_matches('/');
    if file.len() > root.len() && file.get(..root.len()).is_some_and(|head| head.eq_ignore_ascii_case(root)) {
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
                if rel == crate::changes::CONFIG || !rel.starts_with("trace/") {
                    record_pending(&root, &rel);
                }
            }
            0
        }
        // Older installs still call `stop`; it never blocks.
        _ => 0,
    }
}

fn record_pending(root: &Path, rel: &str) {
    let _lock = crate::lock::acquire(root);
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

/// Forget the committed paths; `None` = everything was committed.
pub fn clear_pending(root: &Path, committed: Option<&[String]>) {
    let rest: Vec<String> = match committed {
        Some(done) => pending(root).into_iter().filter(|p| !done.contains(p)).collect(),
        None => Vec::new(),
    };
    let path = root.join(PENDING);
    let _ = if rest.is_empty() { fs::remove_file(path) } else { fs::write(path, rest.join("\n") + "\n") };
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
