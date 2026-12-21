//! `trace snapshot`: a "where we are now" page for new sessions, never a replacement for logs.
//! Like logs: `trace snapshot` drafts, a human/agent fills the prose, `--commit` seals it.
//! Generated parts (frontmatter, State) are rebuilt at commit time; prose carries forward
//! from the previous snapshot so it only needs updating, not rewriting.

use crate::cmd_log::{load_config, usage_err, PLACEHOLDER};
use crate::findings::{report, Severity};
use crate::model::Project;
use crate::undo::Undo;
use crate::util::{self, json_str};
use crate::{changes, cmd_validate, events, gitcommit, main_md};
use std::fs;
use std::path::{Path, PathBuf};

pub const PROSE_START: &str = "## Architecture";

pub fn parse_id(s: &str) -> Option<u32> {
    let n = s.strip_prefix('s')?;
    (!n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())).then(|| n.parse().ok()).flatten()
}

fn valid_version(v: &str) -> bool {
    let core = v.split(['-', '+']).next().unwrap_or("");
    let parts: Vec<&str> = core.split('.').collect();
    parts.len() == 3 && parts.iter().all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
}

/// Snapshot files on disk: (id, path), sorted.
pub fn files(root: &Path) -> Vec<(String, PathBuf)> {
    let mut v: Vec<(String, PathBuf)> = fs::read_dir(root.join("trace/snapshots"))
        .into_iter()
        .flatten()
        .filter_map(|e| {
            let path = e.ok()?.path();
            let stem = path.file_stem()?.to_string_lossy().into_owned();
            (path.extension().is_some_and(|x| x == "md") && parse_id(&stem).is_some()).then_some((stem, path))
        })
        .collect();
    v.sort();
    v
}

fn sealed_ids(p: &Project) -> Vec<String> {
    p.events.iter().filter(|e| e.kind == "snapshot").map(|e| e.target.clone()).collect()
}

fn template() -> String {
    format!(
        "{PROSE_START}\n{PLACEHOLDER}: main modules and how they connect; cite logs (e.g. log1.3).\n\
## Features\n{PLACEHOLDER}: what works today, with log ids.\n\
## Known bugs and limitations\n{PLACEHOLDER}: or \"none known\".\n\
## Outstanding tasks\n{PLACEHOLDER}: next work, or \"none\".\n\
## Dependencies\n{PLACEHOLDER}: external libraries, services, tools.\n"
    )
}

/// Prose part of a snapshot: from `## Architecture` to the end.
fn prose(text: &str) -> Option<String> {
    let text = util::normalize(text);
    text.find(PROSE_START).map(|i| text[i..].to_string())
}

/// Full document: generated frontmatter and State section + prose.
fn render(root: &Path, id: &str, version: &str, prose: &str) -> String {
    let p = Project::load(root);
    let head = p.events.last().map(|e| e.hash.clone()).unwrap_or_else(|| "-".into());
    let mut doc = format!(
        "---\nid: {id}\nversion: {version}\ntime: {}\ncommit: {}\nevents_head: {head}\nlogs: {}\n---\n\
## State (generated)\n",
        util::now_utc(),
        changes::head(root),
        p.sealed_newest_first().len()
    );
    for line in main_md::state_lines(&p) {
        doc.push_str(&line);
        doc.push('\n');
    }
    doc.push_str(prose);
    if !doc.ends_with('\n') {
        doc.push('\n');
    }
    doc
}

pub struct SnapshotArgs<'a> {
    pub version: Option<&'a str>,
    pub commit: bool,
    pub trailers: &'a [String],
}

pub fn run(root: &Path, a: &SnapshotArgs, json: bool) -> i32 {
    if let Some(v) = a.version {
        if !valid_version(v) {
            return usage_err("snapshot", format!("version `{v}` is not MAJOR.MINOR.PATCH"));
        }
    }
    if a.commit {
        seal(root, a, json)
    } else {
        draft(root, a.version, json)
    }
}

fn draft(root: &Path, version: Option<&str>, json: bool) -> i32 {
    let p = Project::load(root);
    let sealed = sealed_ids(&p);
    let all = files(root);
    if let Some((id, _)) = all.iter().find(|(id, _)| !sealed.contains(id)) {
        return usage_err("snapshot", format!("draft {id} exists; fill it and run `trace snapshot --commit`"));
    }
    let n = all.iter().filter_map(|(id, _)| parse_id(id)).chain(sealed.iter().filter_map(|id| parse_id(id))).max().unwrap_or(0) + 1;
    let id = format!("s{n:03}");
    let version = version.map(String::from).unwrap_or_else(|| main_md::version(root));
    if !valid_version(&version) {
        return usage_err("snapshot", format!("project version `{version}` is not MAJOR.MINOR.PATCH; pass --version"));
    }
    let previous = sealed.last().and_then(|prev| fs::read_to_string(root.join(format!("trace/snapshots/{prev}.md"))).ok());
    let carried = previous.is_some();
    let prose = previous.and_then(|t| prose(&t)).unwrap_or_else(template);
    let rel = format!("trace/snapshots/{id}.md");
    if let Err(e) = fs::create_dir_all(root.join("trace/snapshots")).and_then(|_| fs::write(root.join(&rel), render(root, &id, &version, &prose))) {
        return usage_err("snapshot", e.to_string());
    }
    if json {
        println!("{{\"ok\":true,\"id\":{},\"path\":{},\"version\":{}}}", json_str(&id), json_str(&rel), json_str(&version));
    } else {
        println!("drafted snapshot {id} (v{version}) at {rel}");
        if carried {
            println!("next: update the prose carried over from the previous snapshot, then `trace snapshot --commit`");
        } else {
            println!("next: replace the {PLACEHOLDER} lines, then `trace snapshot --commit`");
        }
    }
    0
}

fn seal(root: &Path, a: &SnapshotArgs, json: bool) -> i32 {
    let p = Project::load(root);
    let sealed = sealed_ids(&p);
    let Some((id, path)) = files(root).into_iter().find(|(id, _)| !sealed.contains(id)) else {
        return usage_err("snapshot", "no draft snapshot; run `trace snapshot` first".into());
    };
    let text = fs::read_to_string(&path).unwrap_or_default();
    let Some(prose) = prose(&text) else {
        return usage_err("snapshot", format!("{id}: `{PROSE_START}` section missing"));
    };
    if prose.lines().any(|l| l.trim_start().starts_with(&format!("{PLACEHOLDER}:"))) {
        return usage_err("snapshot", format!("{id} still has {PLACEHOLDER} lines"));
    }
    let cfg = match load_config(root) {
        Ok(c) => c,
        Err(e) => return usage_err("snapshot", e),
    };
    let fm_version = crate::logfile::frontmatter(&util::normalize(&text))
        .ok()
        .and_then(|f| f.into_iter().find(|(k, _)| k == "version").map(|(_, v)| v));
    let version = a.version.map(String::from).or(fm_version).unwrap_or_else(|| main_md::version(root));
    if !valid_version(&version) {
        return usage_err("snapshot", format!("{id}: version `{version}` is not MAJOR.MINOR.PATCH; fix the draft or pass --version"));
    }

    let config_path = root.join("trace/config");
    let events_path = root.join("trace/events.tsv");
    let mut undo = Undo::default();
    for f in [&path, &config_path, &events_path, &root.join("MAIN.md")] {
        undo.save(f);
    }
    let written = set_config_version(&config_path, &version)
        .and_then(|_| {
            // Rebuild generated parts so the snapshot describes the moment it is sealed.
            let doc = render(root, &id, &version, &prose);
            fs::write(&path, &doc).map(|_| doc)
        })
        .map_err(|e| e.to_string());
    let doc = match written {
        Ok(d) => d,
        Err(e) => {
            undo.restore();
            return usage_err("snapshot", e);
        }
    };
    let errors: Vec<_> = cmd_validate::check(root).into_iter().filter(|f| f.sev == Severity::Error).collect();
    if !errors.is_empty() {
        undo.restore();
        eprintln!("trace snapshot: refusing, validation errors:");
        return report("snapshot", &errors, json, false).max(1);
    }
    let data = format!("sha={} version={version} commit={}", util::sha16(doc.as_bytes()), changes::head(root));
    let result = events::append(&events_path, "snapshot", &id, &data)
        .and_then(|_| main_md::update(root))
        .map_err(|e| e.to_string())
        .and_then(|_| {
            gitcommit::run(
                root,
                &gitcommit::Commit {
                    subject: format!("snapshot {id}: v{version}"),
                    body: None,
                    log_id: None,
                    paths: Some(vec![
                        format!("trace/snapshots/{id}.md"),
                        "trace/events.tsv".into(),
                        "trace/config".into(),
                        "MAIN.md".into(),
                    ]),
                    trailers: gitcommit::trailers(&cfg, a.trailers),
                },
            )
        });
    if let Err(e) = result {
        undo.restore();
        return usage_err("snapshot", format!("could not seal snapshot, nothing kept: {e}"));
    }
    if json {
        println!("{{\"ok\":true,\"id\":{},\"version\":{}}}", json_str(&id), json_str(&version));
    } else {
        println!("sealed snapshot {id} (v{version}); MAIN.md now points to it");
    }
    0
}

/// Rewrite the `version = ...` line in trace/config (or append one).
fn set_config_version(path: &Path, version: &str) -> std::io::Result<()> {
    let text = util::normalize(&fs::read_to_string(path)?);
    let mut found = false;
    let mut out: Vec<String> = text
        .lines()
        .map(|l| {
            if !found && l.split_once('=').is_some_and(|(k, _)| k.trim() == "version") {
                found = true;
                format!("version = {version}")
            } else {
                l.to_string()
            }
        })
        .collect();
    if !found {
        out.push(format!("version = {version}"));
    }
    let new = out.join("\n") + "\n";
    if new != text {
        fs::write(path, new)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_and_versions() {
        assert_eq!(parse_id("s003"), Some(3));
        assert_eq!(parse_id("s"), None);
        assert_eq!(parse_id("x1"), None);
        assert!(valid_version("1.4.0") && valid_version("2.0.0-rc.1"));
        assert!(!valid_version("1.4") && !valid_version("v1.4.0") && !valid_version("1..0"));
    }
}
