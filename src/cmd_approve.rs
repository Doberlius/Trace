//! `trace approve <id> --note "..." [--file picture.png]`: store what a person said about a
//! result that no test can check. A recorded statement, not a gate: nothing asks for it and
//! it does not change the log's status. Files are fingerprinted, not copied.

use crate::cmd_log::{load_config, usage_err};
use crate::cmd_verify::sealed_log;
use crate::model::Project;
use crate::undo::Undo;
use crate::util::{self, json_str};
use crate::{changes, events, gitcommit, logfile};
use std::path::Path;

pub struct ApproveArgs<'a> {
    pub id: &'a str,
    pub note: &'a str,
    pub files: &'a [String],
    pub trailers: &'a [String],
}

pub fn run(root: &Path, cwd: &Path, a: &ApproveArgs, json: bool) -> i32 {
    let id = match sealed_log(&Project::load(root), Some(a.id)) {
        Ok(id) => id,
        Err(e) => return usage_err("approve", e),
    };
    let cfg = match load_config(root) {
        Ok(c) => c,
        Err(e) => return usage_err("approve", e),
    };
    let note = a.note.split_whitespace().collect::<Vec<_>>().join(" ");
    if note.is_empty() {
        return usage_err("approve", "--note must say what was approved".into());
    }
    let mut files = Vec::new();
    for f in a.files {
        let path = cwd.join(f);
        let entry = std::fs::metadata(&path).and_then(|m| Ok(format!("{} {}", m.len(), util::raw_sha16(&path)?)));
        let name = util::root_relative(root, cwd, f)
            .unwrap_or_else(|_| path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
        match entry {
            Ok(e) => files.push(format!("{name} {e}")),
            Err(e) => return usage_err("approve", format!("{f}: {e}")),
        }
    }
    let data = format!("head={} files={} note={note}", changes::head(root), logfile::render_list(&files));
    let events_path = root.join("trace/events.tsv");
    let mut undo = Undo::default();
    undo.save(&events_path);
    let result = events::append(&events_path, "approval", &id, &data).map_err(|e| e.to_string()).and_then(|_| {
        gitcommit::run(
            root,
            &gitcommit::Commit {
                subject: format!("{id}: approval"),
                body: None,
                log_id: Some(&id),
                paths: Some(vec!["trace/events.tsv".into()]),
                trailers: gitcommit::trailers(&cfg, a.trailers),
            },
        )
    });
    if let Err(e) = result {
        undo.restore();
        return usage_err("approve", format!("could not record approval, nothing kept: {e}"));
    }
    if json {
        println!("{{\"ok\":true,\"id\":{},\"note\":{},\"files\":{}}}", json_str(&id), json_str(&note), files.len());
    } else {
        println!("recorded approval of {id} ({} file(s) fingerprinted): {note}", files.len());
    }
    0
}
