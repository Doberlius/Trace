//! `trace status`: where the project stands, in a few lines, and the single next step.

use crate::cmd_log::{load_config, usage_err, PLACEHOLDER};
use crate::findings::Severity;
use crate::model::Project;
use crate::util::{self, json_str};
use crate::{changes, cmd_audit, cmd_snapshot, cmd_validate, events, main_md};
use std::path::Path;

pub fn run(root: &Path, json: bool) -> i32 {
    let cfg = match load_config(root) {
        Ok(c) => c,
        Err(e) => return usage_err("status", e),
    };
    let p = Project::load(root);
    let version = cfg.get("version").unwrap_or("?").to_string();
    let sealed = p.sealed_newest_first();
    let snapshot = main_md::latest_snapshot(root).unwrap_or_else(|| "none".into());
    let open: Vec<(String, String)> = sealed
        .iter()
        .map(|l| (l.id.clone(), p.status(&l.id)))
        .filter(|(_, s)| s != "VERIFIED" && s != "ROLLED_BACK")
        .collect();
    let drafts = p.drafts();
    let pending = changes::current(root, &cfg.all("ignore")).map(|c| c.len()).unwrap_or(0);
    let errors = cmd_validate::check(root).iter().filter(|f| f.sev == Severity::Error).count();

    let last_audit = p.events.iter().rev().find(|e| e.kind == "audit");
    let audit_line = match last_audit {
        None => "never".to_string(),
        Some(e) => {
            let verdict = e.data.split(' ').next().unwrap_or("?");
            let head = events::data_value(&e.data, "head").unwrap_or("-");
            // Count only commits that change code, not Trace's own bookkeeping commits.
            let since = util::git(
                root,
                &["rev-list", "--count", &format!("{head}..HEAD"), "--", ".", ":(exclude)trace", ":(exclude)MAIN.md"],
            )
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|_| "?".into());
            format!("{verdict} {} ({since} code commit(s) since)", &e.time[..10])
        }
    };
    let audited_since_last_change = last_audit.is_some_and(|a| {
        a.data.starts_with("PASS") && p.events.last().is_some_and(|last| last.hash == a.hash)
    });

    let sealed_snaps: Vec<String> = p.events.iter().filter(|e| e.kind == "snapshot").map(|e| e.target.clone()).collect();
    let snap_draft = cmd_snapshot::files(root).into_iter().find(|(id, _)| !sealed_snaps.contains(id)).map(|(id, _)| id);
    let next = match &snap_draft {
        _ if errors == 0 && main_md::check(root).is_some() => {
            "MAIN.md block is out of date (e.g. after a merge): `trace audit --fix-main`".to_string()
        }
        Some(id) if errors == 0 && drafts.is_empty() && pending == 0 => {
            format!("fill trace/snapshots/{id}.md, then `trace snapshot --commit`")
        }
        _ => next_step(&p, &drafts, pending, errors, &open, audited_since_last_change, cmd_audit::baseline(&p).is_some()),
    };

    if json {
        let open_json: Vec<String> = open
            .iter()
            .map(|(id, s)| format!("{{\"id\":{},\"status\":{}}}", json_str(id), json_str(s)))
            .collect();
        let drafts_json: Vec<String> = drafts.iter().map(|d| json_str(&d.id)).collect();
        println!(
            "{{\"version\":{},\"logs\":{},\"snapshot\":{},\"open\":[{}],\"drafts\":[{}],\"pending_files\":{pending},\"validate_errors\":{errors},\"last_audit\":{},\"next\":{}}}",
            json_str(&version),
            sealed.len(),
            json_str(&snapshot),
            open_json.join(","),
            drafts_json.join(","),
            json_str(&audit_line),
            json_str(&next)
        );
        return 0;
    }
    println!("v{version} | {} log(s) | snapshot: {snapshot}", sealed.len());
    let open_txt: Vec<String> = open.iter().take(6).map(|(id, s)| format!("{id} {s}")).collect();
    let more = open.len().saturating_sub(6);
    println!(
        "open: {}{}",
        if open.is_empty() { "none".into() } else { open_txt.join(", ") },
        if more > 0 { format!(", +{more} more") } else { String::new() }
    );
    let draft_txt = drafts.first().map_or("none".to_string(), |d| d.id.clone());
    println!("draft: {draft_txt} | uncommitted: {pending} file(s)");
    if errors > 0 {
        println!("validate: {errors} error(s)");
    }
    println!("last audit: {audit_line}");
    println!("next: {next}");
    0
}

/// The single most useful next action, in priority order.
fn next_step(
    p: &Project,
    drafts: &[&crate::model::Log],
    pending: usize,
    errors: usize,
    open: &[(String, String)],
    audited: bool,
    ever_audited: bool,
) -> String {
    if errors > 0 {
        return "`trace validate` and fix the reported errors".into();
    }
    if let Some(d) = drafts.first() {
        let body = d.text.splitn(3, "---\n").nth(2).unwrap_or("");
        if body.contains(&format!("{PLACEHOLDER}:")) {
            return format!("fill Why/What/Risk in {}, then `trace commit`", d.rel);
        }
        return "`trace commit`".into();
    }
    if pending > 0 {
        return "describe your changes: `trace log \"title\"` (add --thread logN to continue a thread)".into();
    }
    let find = |status: &str| open.iter().find(|(_, s)| s == status).map(|(id, _)| id.clone());
    if let Some(id) = find("FAILED") {
        let t = p.find(&id).map_or(0, |l| l.thread);
        return format!("tests failed for {id}: read its evidence (`trace show {id}`), fix, then `trace log \"fix ...\" --thread log{t}`");
    }
    if let Some(id) = find("NEEDS_REVISION") {
        let t = p.find(&id).map_or(0, |l| l.thread);
        return format!("revise {id} per its verdict note (`trace show {id}`), then `trace log \"...\" --thread log{t}`");
    }
    if let Some(id) = find("REJECTED") {
        return format!("{id} was rejected: `trace rollback {id}` or supersede it with a new log");
    }
    if let Some(id) = find("IMPLEMENTED") {
        return format!("`trace verify {id}`");
    }
    if let Some(id) = find("TESTED") {
        return format!("independent review of {id}, then `trace verdict {id} PASS|NEEDS_REVISION|REJECTED --note \"...\"`");
    }
    if !audited {
        return if ever_audited { "`trace audit --record`".into() } else { "`trace audit --full --record`".into() };
    }
    "all clear; before the next change run `trace regression <files>`".into()
}
