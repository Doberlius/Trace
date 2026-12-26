//! `trace status`: where the project stands, in a few lines, and the single next step.

use crate::cmd_log::{load_config, usage_err, PLACEHOLDER};
use crate::findings::Severity;
use crate::model::Project;
use crate::util::{self, json_str};
use crate::{changes, cmd_snapshot, cmd_validate, events, main_md};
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
    let failed: Vec<&str> = sealed.iter().filter(|l| p.status(&l.id) == "FAILED").map(|l| l.id.as_str()).collect();
    let drafts = p.drafts();
    let pending = changes::list(root, &cfg.all("ignore")).map(|c| c.len());
    let errors = cmd_validate::check(root).iter().filter(|f| f.sev == Severity::Error).count();

    let last_audit = p.events.iter().rev().find(|e| e.kind == "audit");
    let audit_line = match last_audit {
        None => "none".to_string(),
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
    let sealed_snaps: Vec<String> = p.events.iter().filter(|e| e.kind == "snapshot").map(|e| e.target.clone()).collect();
    let snap_draft = cmd_snapshot::files(root).into_iter().find(|(id, _)| !sealed_snaps.contains(id)).map(|(id, _)| id);
    let next = match &snap_draft {
        _ if pending.is_err() => "fix the git error above (try `git status`)".to_string(),
        _ if errors == 0 && main_md::check_with(root, &p).is_some() => {
            "MAIN.md block is out of date (e.g. after a merge): `trace audit --fix-main`".to_string()
        }
        Some(id) if errors == 0 && drafts.is_empty() && pending == Ok(0) => {
            format!("fill trace/snapshots/{id}.md, then `trace snapshot --commit`")
        }
        _ => next_step(&drafts, pending.clone().unwrap_or(0), errors),
    };

    if json {
        let failed_json: Vec<String> = failed.iter().map(|id| json_str(id)).collect();
        let drafts_json: Vec<String> = drafts.iter().map(|d| json_str(&d.id)).collect();
        println!(
            "{{\"version\":{},\"logs\":{},\"snapshot\":{},\"failed\":[{}],\"drafts\":[{}],\"pending_files\":{},\"pending_error\":{},\"validate_errors\":{errors},\"last_audit\":{},\"next\":{}}}",
            json_str(&version),
            sealed.len(),
            json_str(&snapshot),
            failed_json.join(","),
            drafts_json.join(","),
            pending.as_ref().map_or("null".into(), |n| n.to_string()),
            pending.as_ref().err().map_or("null".into(), |e| json_str(e)),
            json_str(&audit_line),
            json_str(&next)
        );
        return 0;
    }
    println!("project v{version} | {} log(s) | snapshot: {snapshot}", sealed.len());
    if !failed.is_empty() {
        println!("last test run failed: {}", failed.iter().take(6).copied().collect::<Vec<_>>().join(", "));
    }
    let draft_txt = drafts.first().map_or("none".to_string(), |d| d.id.clone());
    match &pending {
        Ok(n) => println!("draft: {draft_txt} | uncommitted: {n} file(s)"),
        Err(e) => println!("draft: {draft_txt} | uncommitted: unknown, could not read changes: {e}"),
    }
    if errors > 0 {
        println!("validate: {errors} error(s)");
    }
    // A plain `trace audit` leaves no record, so "never" would be wrong here.
    match last_audit {
        None => println!("no recorded audit"),
        Some(_) => println!("last recorded audit: {audit_line}"),
    }
    println!("next: {next}");
    0
}

/// The next bookkeeping step. Trace never asks for reviews or extra work.
fn next_step(drafts: &[&crate::model::Log], pending: usize, errors: usize) -> String {
    if errors > 0 {
        return "`trace validate` and fix the reported errors".into();
    }
    if let Some(d) = drafts.first() {
        let body = d.text().splitn(3, "---\n").nth(2).unwrap_or("");
        if body.contains(&format!("{PLACEHOLDER}:")) {
            return format!("fill Why/What/Risk in {}, then `trace commit`", d.rel);
        }
        return "`trace commit`".into();
    }
    if pending > 0 {
        return "record your changes: `trace log \"title\"` (add --thread logN to continue a thread)".into();
    }
    "nothing to record".into()
}
