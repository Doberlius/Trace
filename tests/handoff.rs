//! `trace handoff`: a short, read-only briefing for another agent or person.

mod common;
use common::{committed_project, git, sealed_change, trace};

#[test]
fn handoff_names_the_log_its_commit_files_and_later_changes() {
    let p = committed_project(&["echo ok"], "");
    let r = p.path();
    let first = sealed_change(r, "a.rs", &[]);
    trace(r, &["verify", &first]);
    let later = sealed_change(r, "a.rs", &[]);
    let events_before = std::fs::read_to_string(r.join("trace/events.tsv")).unwrap();
    let head_before = git(r, &["rev-parse", "HEAD"]);

    // Unquoted words work: the task is the rest of the line.
    let (code, out, err) = trace(r, &["handoff", "Independent", "review", "of", &first]);
    assert_eq!(code, 0, "{err}");
    assert!(out.starts_with(&format!("# Handoff: Independent review of {first}")), "{out}");
    assert!(out.lines().nth(1).is_some_and(|l| l.starts_with("Written 20") && l.contains("trace status")), "{out}");
    assert!(out.contains(&format!("## {first} TESTED")), "{out}");
    assert!(out.contains("files: a.rs"), "{out}");
    assert!(out.contains("evidence: trace/evidence/"), "{out}");
    assert!(out.contains(&format!("changed later by: {later}")), "{out}");
    assert!(out.contains(&format!("trace show {first}")), "{out}");
    assert!(out.contains(&format!("trace audit --rerun {first}")), "{out}");
    assert!(out.lines().count() <= 40, "briefing must stay short:\n{out}");

    // Read-only: nothing recorded, nothing committed.
    assert_eq!(std::fs::read_to_string(r.join("trace/events.tsv")).unwrap(), events_before);
    assert_eq!(git(r, &["rev-parse", "HEAD"]), head_before);
}

#[test]
fn handoff_without_task_continues_the_open_draft() {
    let p = committed_project(&["echo ok"], "");
    let r = p.path();
    sealed_change(r, "a.rs", &[]);
    std::fs::write(r.join("b.rs"), "b").unwrap();
    let (_, out, _) = trace(r, &["log", "half done"]);
    let draft = out.split_whitespace().nth(1).unwrap().to_string();

    let (code, out, err) = trace(r, &["handoff"]);
    assert_eq!(code, 0, "{err}");
    assert!(out.starts_with(&format!("# Handoff: Continue draft {draft}: half done")), "{out}");
    assert!(out.contains(&format!("## {draft} DRAFT")), "{out}");
    assert!(out.contains("b.rs"), "{out}");
    assert!(out.contains("trace commit"), "{out}");
}

#[test]
fn handoff_with_unknown_log_id_says_so_and_still_briefs() {
    let p = committed_project(&["echo ok"], "");
    let r = p.path();
    let (code, out, _) = trace(r, &["handoff", "look at log9.9"]);
    assert_eq!(code, 0);
    assert!(out.contains("log9.9: no such log"), "{out}");
}

#[test]
fn handoff_json_is_one_object() {
    let p = committed_project(&["echo ok"], "");
    let r = p.path();
    let id = sealed_change(r, "a.rs", &[]);
    let (code, out, _) = trace(r, &["--json", "handoff", "review", &id]);
    assert_eq!(code, 0);
    let t = out.trim();
    assert!(t.starts_with('{') && t.ends_with('}'), "{out}");
    assert!(t.contains("\"task\":\"review ") && t.contains("\"written\":\"20") && t.contains("\"logs\":[{"), "{out}");
}
