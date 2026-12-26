//! `trace init`: set up git (if needed) and the trace layout. Never overwrites existing files.

use crate::{changes, config, events, main_md, util};
use std::fs;
use std::path::Path;

pub const GITATTRIBUTES: &[&str] =
    &["trace/** text eol=lf", "trace/events.tsv merge=union", "MAIN.md merge=trace-main"];

/// Set the per-clone settings only when missing (cheap; used by `log` and `commit`, so a fresh
/// clone heals itself before its first merge without anyone running `trace init`).
pub fn ensure_local_git_quiet(root: &Path) {
    let config = util::repo_info(root).common_dir.join("config");
    let configured = std::fs::read_to_string(config).is_ok_and(|t| t.contains("[merge \"trace-main\"]") && t.contains("merge-main"));
    if !configured {
        let _ = ensure_local_git(root);
    }
}

/// Per-clone git settings (not versioned): the MAIN.md merge driver.
pub fn ensure_local_git(root: &Path) -> Result<(), String> {
    util::git(root, &["config", "merge.trace-main.name", "Trace: keep generated MAIN.md block, merge the rest"])?;
    let exe = std::env::current_exe()
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|_| "trace".into());
    // git runs drivers through sh: prefer this binary, fall back to `trace` on PATH if it moved.
    let driver = format!("if [ -x \"{exe}\" ]; then \"{exe}\" merge-main %O %A %B; else trace merge-main %O %A %B; fi");
    util::git(root, &["config", "merge.trace-main.driver", &driver])?;
    Ok(())
}
/// Files `init` itself writes outside `trace/`.
const SETUP: &[&str] = &[".gitattributes", ".gitignore", "MAIN.md"];
pub const GITIGNORE: &[&str] = &["trace/.pending", "trace/.lock"];

/// Event kind and `Trace-Log:` value of a baseline commit.
pub const BASELINE: &str = "baseline";

/// `trace init --baseline`: commit everything there is as the starting point. The files get no
/// log (nobody can say why each one exists); one event records how many there were.
pub fn baseline(root: &Path, json: bool) -> i32 {
    match commit_baseline(root) {
        Ok(None) if json => println!("{{\"ok\":true,\"files\":0,\"commit\":null}}"),
        Ok(None) => println!("nothing to record: no uncommitted changes"),
        Ok(Some((n, commit))) if json => {
            println!("{{\"ok\":true,\"files\":{n},\"commit\":{}}}", util::json_str(&commit))
        }
        Ok(Some((n, commit))) => {
            println!("baseline: {n} existing file(s) in commit {commit}, no log");
            println!("next: make a change, then `trace log \"title\"`");
        }
        Err(e) => {
            eprintln!("trace init --baseline: {e}");
            return 2;
        }
    }
    0
}

fn commit_baseline(root: &Path) -> Result<Option<(usize, String)>, String> {
    ensure_local_git_quiet(root);
    let cfg = crate::cmd_log::load_config(root)?;
    if let Some(d) = crate::model::Project::load(root).drafts().first() {
        return Err(format!("draft {} is open; it has to be committed (or deleted by its author) first", d.describe()));
    }
    if util::git(root, &["status", "--porcelain", "--", "."])?.trim().is_empty() {
        return Ok(None);
    }
    let files = changes::list(root, &cfg.all("ignore"))?.len();
    let events_path = root.join("trace/events.tsv");
    let mut undo = crate::undo::Undo::default();
    undo.save(&events_path);
    undo.save(&root.join("MAIN.md"));
    let result = events::append(&events_path, BASELINE, "-", &format!("files={files} base={}", changes::head(root)))
        .and_then(|_| main_md::update(root))
        .map_err(|e| e.to_string())
        .and_then(|_| {
            crate::gitcommit::run(
                root,
                &crate::gitcommit::Commit {
                    subject: format!("trace baseline: {files} existing file(s)"),
                    body: None,
                    log_id: Some(BASELINE),
                    paths: None,
                    trailers: crate::gitcommit::trailers(&cfg, &[]),
                },
            )
        });
    if result.is_err() {
        undo.restore();
    }
    result.map(|commit| Some((files, commit)))
}

/// `more`: another init step follows (it prints the JSON result and the next step).
pub fn run(root: &Path, json: bool, more: bool) -> i32 {
    match init(root) {
        Ok(created) => {
            if json && more {
                return 0;
            }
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
                if !more {
                    if changes::list(root, &[]).is_ok_and(|c| c.iter().any(|(_, p)| !SETUP.contains(&p.as_str()))) {
                        println!("existing files? `trace init --baseline` commits them all once, without a log");
                    }
                    println!("next: make a change, then `trace log \"title\"`");
                }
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
    let mut created = Vec::new();
    if trace.join("config").exists() {
        // Re-running init repairs per-clone settings (e.g. after `git clone`).
        if append_missing(&root.join(".gitattributes"), GITATTRIBUTES)? {
            created.push(".gitattributes (lines added)".into());
        }
        ensure_local_git(root)?;
        created.push("already initialized: local git settings checked".into());
        return Ok(created);
    }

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

    ensure_local_git(root)?;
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
