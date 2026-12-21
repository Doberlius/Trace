//! Milestone 7: `trace init --hooks` and the `trace hook` runtime.

use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

mod common;
use common::{committed_project, fill, trace};

/// Run `trace hook <event>` with JSON on stdin. Returns (code, stderr).
fn hook(dir: &Path, event: &str, json: &str) -> (i32, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_trace"))
        .args(["hook", event])
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(json.as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    (out.status.code().unwrap_or(-1), String::from_utf8_lossy(&out.stderr).into_owned())
}

fn esc(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "\\\\")
}

fn edit_event(root: &Path, file: &Path) -> String {
    format!(
        r#"{{"session_id":"x","cwd":"{}","hook_event_name":"PostToolUse","tool_name":"Write","tool_input":{{"file_path":"{}","content":"a"}}}}"#,
        esc(root),
        esc(file)
    )
}

fn braces_balanced(s: &str) -> bool {
    s.matches('{').count() == s.matches('}').count()
}

#[test]
fn init_hooks_installs_everything_once() {
    let dir = tempfile::tempdir().unwrap();
    let r = dir.path();
    let (code, out, err) = trace(r, &["init", "--hooks"]);
    assert_eq!(code, 0, "{err}");
    assert!(r.join("trace/config").exists(), "init ran first");
    let settings = fs::read_to_string(r.join(".claude/settings.json")).unwrap();
    assert!(settings.contains("\"command\": \"trace hook post-tool\"") && settings.contains("trace hook stop"));
    assert!(braces_balanced(&settings));
    let auditor = fs::read_to_string(r.join(".claude/agents/trace-auditor.md")).unwrap();
    assert!(auditor.starts_with("---\nname: trace-auditor\n") && auditor.contains("trace verdict"));
    let agents = fs::read_to_string(r.join("AGENTS.md")).unwrap();
    assert!(agents.contains("<!-- trace:agents:begin -->") && agents.contains("Never give your own work PASS"));
    assert_eq!(fs::read_to_string(r.join("CLAUDE.md")).unwrap(), "@AGENTS.md\n");
    assert!(out.contains("next: record this setup"), "{out}");

    // Second run changes nothing.
    let before: Vec<String> = ["AGENTS.md", "CLAUDE.md", ".claude/settings.json"]
        .iter()
        .map(|f| fs::read_to_string(r.join(f)).unwrap())
        .collect();
    let (code, out, _) = trace(r, &["init", "--hooks"]);
    assert_eq!(code, 0);
    assert!(out.contains("already present"), "{out}");
    let after: Vec<String> = ["AGENTS.md", "CLAUDE.md", ".claude/settings.json"]
        .iter()
        .map(|f| fs::read_to_string(r.join(f)).unwrap())
        .collect();
    assert_eq!(before, after);
    assert_eq!(trace(r, &["validate"]).0, 0);
}

#[test]
fn existing_files_are_extended_not_overwritten() {
    let dir = tempfile::tempdir().unwrap();
    let r = dir.path();
    fs::create_dir_all(r.join(".claude")).unwrap();
    fs::write(r.join(".claude/settings.json"), "{\n  \"model\": \"x\"\n}\n").unwrap();
    fs::write(r.join("CLAUDE.md"), "# Rules\nBe nice.").unwrap();
    fs::write(r.join("AGENTS.md"), "# Agents\n").unwrap();
    assert_eq!(trace(r, &["init", "--hooks"]).0, 0);
    let settings = fs::read_to_string(r.join(".claude/settings.json")).unwrap();
    assert!(settings.contains("\"model\": \"x\"") && settings.contains("trace hook stop"), "{settings}");
    assert!(settings.contains("},\n  \"model\""), "comma before existing keys: {settings}");
    assert!(braces_balanced(&settings));
    assert_eq!(fs::read_to_string(r.join("CLAUDE.md")).unwrap(), "# Rules\nBe nice.\n@AGENTS.md\n");
    assert!(fs::read_to_string(r.join("AGENTS.md")).unwrap().starts_with("# Agents\n\n<!-- trace:agents:begin -->"));

    // Empty object and settings that already have hooks.
    let d2 = tempfile::tempdir().unwrap();
    fs::create_dir_all(d2.path().join(".claude")).unwrap();
    fs::write(d2.path().join(".claude/settings.json"), "{}").unwrap();
    trace(d2.path(), &["init", "--hooks"]);
    let s2 = fs::read_to_string(d2.path().join(".claude/settings.json")).unwrap();
    assert!(s2.contains("trace hook post-tool") && braces_balanced(&s2) && !s2.contains("},\n  }"), "{s2}");

    let d3 = tempfile::tempdir().unwrap();
    let own = "{\"hooks\": {\"Stop\": []}}";
    fs::create_dir_all(d3.path().join(".claude")).unwrap();
    fs::write(d3.path().join(".claude/settings.json"), own).unwrap();
    let (code, out, _) = trace(d3.path(), &["init", "--hooks"]);
    assert_eq!(code, 0);
    assert!(out.contains("already has hooks; merge these by hand"), "{out}");
    assert_eq!(fs::read_to_string(d3.path().join(".claude/settings.json")).unwrap(), own);
}

#[test]
fn post_tool_hook_records_edited_files() {
    let p = committed_project(&[], "");
    let r = p.path();
    let a = r.join("src").join("a.rs");
    assert_eq!(hook(r, "post-tool", &edit_event(r, &a)).0, 0);
    hook(r, "post-tool", &edit_event(r, &a)); // duplicate
    hook(r, "post-tool", &edit_event(r, &r.join("trace/logs/x.md"))); // trace's own files skipped
    hook(r, "post-tool", &edit_event(r, Path::new(r"C:\elsewhere\b.rs"))); // outside the project
    assert_eq!(fs::read_to_string(r.join("trace/.pending")).unwrap(), "src/a.rs\n");

    // `trace log` points out changes the agent did not make; commit clears the list.
    fs::create_dir_all(r.join("src")).unwrap();
    fs::write(&a, "x").unwrap();
    fs::write(r.join("human.txt"), "x").unwrap();
    let (_, out, _) = trace(r, &["log", "work"]);
    assert!(out.contains("note: not edited by the agent this session (check they belong here): human.txt"), "{out}");
    fill(r, "log1.1");
    assert_eq!(trace(r, &["commit"]).0, 0);
    assert!(!r.join("trace/.pending").exists());
}

#[test]
fn stop_hook_reminds_once() {
    let p = committed_project(&[], "");
    let r = p.path();
    let stop = |active: bool| {
        format!(r#"{{"cwd":"{}","hook_event_name":"Stop","stop_hook_active":{active}}}"#, esc(r))
    };
    assert_eq!(hook(r, "stop", &stop(false)), (0, String::new()), "clean tree: nothing to say");

    fs::write(r.join("a.txt"), "x").unwrap();
    let (code, err) = hook(r, "stop", &stop(false));
    assert_eq!(code, 2);
    assert!(err.contains("Trace: 1 changed file(s) have no log"), "{err}");
    assert_eq!(hook(r, "stop", &stop(true)).0, 0, "never loops");

    trace(r, &["log", "x"]);
    let (code, err) = hook(r, "stop", &stop(false));
    assert_eq!(code, 2);
    assert!(err.contains("draft log1.1 is unfinished"), "{err}");
}

#[test]
fn hooks_are_silent_outside_trace_projects() {
    let dir = tempfile::tempdir().unwrap();
    let ev = format!(r#"{{"cwd":"{}","stop_hook_active":false}}"#, esc(dir.path()));
    assert_eq!(hook(dir.path(), "stop", &ev), (0, String::new()));
    assert_eq!(hook(dir.path(), "post-tool", "not json").0, 0);
    assert_eq!(hook(dir.path(), "unknown-event", "").0, 0);
}
