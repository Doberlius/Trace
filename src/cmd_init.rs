//! `trace init`: set up git (if needed) and the trace layout. Never overwrites existing files.

use crate::{config, events, main_md, util};
use std::fs;
use std::path::Path;

pub const GITATTRIBUTES: &[&str] = &["trace/** text eol=lf", "trace/events.tsv merge=union"];
pub const GITIGNORE: &[&str] = &["trace/.pending"];

pub fn run(root: &Path, json: bool) -> i32 {
    match init(root) {
        Ok(created) => {
            if json {
                let items: Vec<String> = created.iter().map(|s| util::json_str(s)).collect();
                println!(
                    "{{\"ok\":true,\"root\":{},\"created\":[{}]}}",
                    util::json_str(&root.to_string_lossy()),
                    items.join(",")
                );
            } else {
                println!("initialized trace in {}", root.display());
                for c in &created {
                    println!("  {c}");
                }
                println!("next: make a change, then `trace log \"title\"`");
            }
            0
        }
        Err(e) => {
            eprintln!("trace init: {e}");
            2
        }
    }
}

fn init(root: &Path) -> Result<Vec<String>, String> {
    let trace = root.join("trace");
    if trace.join("config").exists() {
        return Err("already initialized (trace/config exists)".into());
    }
    let mut created = Vec::new();

    let in_repo = util::git(root, &["rev-parse", "--is-inside-work-tree"])
        .is_ok_and(|o| o.trim() == "true");
    if !in_repo {
        util::git(root, &["init"])?;
        created.push("git repository".to_string());
    }

    for dir in ["logs", "snapshots", "evidence"] {
        let d = trace.join(dir);
        fs::create_dir_all(&d).map_err(|e| format!("create {}: {e}", d.display()))?;
        write_new(&d.join(".gitkeep"), "")?;
    }

    write_new(&trace.join("config"), &config::default_text(detect_test(root)))?;
    created.push("trace/config".into());
    write_new(&trace.join("events.tsv"), &events::genesis("version=0.1.0"))?;
    created.push("trace/events.tsv".into());

    if append_missing(&root.join(".gitattributes"), GITATTRIBUTES)? {
        created.push(".gitattributes (lines added)".into());
    }
    if append_missing(&root.join(".gitignore"), GITIGNORE)? {
        created.push(".gitignore (lines added)".into());
    }

    let main = root.join("MAIN.md");
    if main.exists() {
        created.push("MAIN.md exists: left unchanged".into());
    } else {
        write_new(&main, &main_md::initial(root))?;
        created.push("MAIN.md".into());
    }
    Ok(created)
}

/// Guess a test command from the project's manifest.
fn detect_test(root: &Path) -> Option<&'static str> {
    [
        ("Cargo.toml", "cargo test"),
        ("package.json", "npm test"),
        ("go.mod", "go test ./..."),
        ("pyproject.toml", "python -m pytest"),
    ]
    .into_iter()
    .find(|(f, _)| root.join(f).is_file())
    .map(|(_, cmd)| cmd)
}

fn write_new(path: &Path, content: &str) -> Result<(), String> {
    if path.exists() {
        return Ok(());
    }
    fs::write(path, content).map_err(|e| format!("write {}: {e}", path.display()))
}

/// Append lines not already present. Returns whether anything was added.
fn append_missing(path: &Path, lines: &[&str]) -> Result<bool, String> {
    let existing = fs::read_to_string(path).unwrap_or_default();
    let have: Vec<&str> = existing.lines().map(str::trim).collect();
    let missing: Vec<&&str> = lines.iter().filter(|l| !have.contains(l)).collect();
    if missing.is_empty() {
        return Ok(false);
    }
    let mut out = existing.clone();
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    for l in missing {
        out.push_str(l);
        out.push('\n');
    }
    fs::write(path, out).map_err(|e| format!("write {}: {e}", path.display()))?;
    Ok(true)
}
