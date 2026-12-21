//! `trace verify` (run tests, keep evidence) and `trace verdict` (record an auditor decision).
//! Both append one event and commit only Trace's own files.

use crate::cmd_log::{load_config, usage_err};
use crate::model::Project;
use crate::util::{self, json_str};
use crate::undo::Undo;
use crate::{changes, events, gitcommit, logfile, main_md};
use std::fs;
use std::path::Path;
use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

pub const VERDICTS: &[&str] = &["PASS", "NEEDS_REVISION", "REJECTED"];

/// Resolve `id` (or the most recently sealed log) and require that it is sealed.
fn sealed_log(p: &Project, id: Option<&str>) -> Result<String, String> {
    let id = match id {
        Some(id) => id.to_string(),
        None => p
            .events
            .iter()
            .rev()
            .find(|e| e.kind == "seal")
            .map(|e| e.target.clone())
            .ok_or("no sealed logs yet")?,
    };
    if p.find(&id).is_none() {
        return Err(format!("no log `{id}`"));
    }
    if p.seal(&id).is_none() {
        return Err(format!("{id} is a draft; run `trace commit` first"));
    }
    Ok(id)
}

/// Result of one test command: exit code (None = could not run or timed out), output, note.
struct Run {
    code: Option<i32>,
    output: String,
    note: Option<String>,
}

fn command(cmd: &str, dir: &Path) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut c = Command::new("cmd");
        c.arg("/C").raw_arg(cmd).current_dir(dir);
        c
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::process::CommandExt;
        let mut c = Command::new("sh");
        c.arg("-c").arg(cmd).current_dir(dir).process_group(0);
        c
    }
}

/// Kill the shell and everything it started (a test runner's children keep pipes open).
fn kill_tree(child: &mut std::process::Child) {
    let pid = child.id().to_string();
    #[cfg(windows)]
    let _ = Command::new("taskkill")
        .args(["/T", "/F", "/PID", &pid])
        .output();
    #[cfg(not(windows))]
    let _ = Command::new("kill")
        .args(["-KILL", &format!("-{pid}")])
        .output();
    let _ = child.kill();
    let _ = child.wait();
}

fn shell(cmd: &str, dir: &Path, timeout: Duration) -> Run {
    let spawned = command(cmd, dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let mut child = match spawned {
        Ok(c) => c,
        Err(e) => {
            return Run {
                code: None,
                output: String::new(),
                note: Some(format!("could not start: {e}")),
            }
        }
    };
    let (tx, rx) = mpsc::channel();
    for (i, pipe) in [
        child
            .stdout
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
        child
            .stderr
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    ]
    .into_iter()
    .enumerate()
    {
        let tx = tx.clone();
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(mut p) = pipe {
                let _ = p.read_to_end(&mut buf);
            }
            let _ = tx.send((i, buf));
        });
    }
    let start = Instant::now();
    let (code, note) = loop {
        match child.try_wait() {
            Ok(Some(st)) => break (st.code(), None),
            Ok(None) if start.elapsed() >= timeout => {
                kill_tree(&mut child);
                break (
                    None,
                    Some(format!(
                        "timed out after {}s (test.timeout); process tree killed",
                        timeout.as_secs()
                    )),
                );
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(e) => break (None, Some(format!("wait failed: {e}"))),
        }
    };
    let mut parts = [Vec::new(), Vec::new()];
    for _ in 0..2 {
        // Grace period: an escaped grandchild must not hang verify on its pipe.
        match rx.recv_timeout(Duration::from_secs(5)) {
            Ok((i, buf)) => parts[i] = buf,
            Err(_) => break,
        }
    }
    let mut output = util::normalize(&String::from_utf8_lossy(&parts[0]));
    let err = util::normalize(&String::from_utf8_lossy(&parts[1]));
    if !err.is_empty() {
        if !output.is_empty() && !output.ends_with('\n') {
            output.push('\n');
        }
        output.push_str(&err);
    }
    Run { code, output, note }
}

/// Keep the first and last halves of `max` lines.
fn cap(text: &str, max: usize) -> String {
    let lines: Vec<&str> = text.lines().collect();
    if max == 0 || lines.len() <= max {
        return text.to_string();
    }
    let head = max / 2;
    let tail = max - head;
    let cut = lines.len() - head - tail;
    let mut out = lines[..head].join("\n");
    out.push_str(&format!("\n... [truncated {cut} lines; full output sha recorded in events] ...\n"));
    out.push_str(&lines[lines.len() - tail..].join("\n"));
    out.push('\n');
    out
}

// ---------- trace verify ----------

pub fn run_verify(root: &Path, id: Option<&str>, extra_trailers: &[String], json: bool) -> i32 {
    let p = Project::load(root);
    let id = match sealed_log(&p, id) {
        Ok(id) => id,
        Err(e) => return usage_err("verify", e),
    };
    let cfg = match load_config(root) {
        Ok(c) => c,
        Err(e) => return usage_err("verify", e),
    };
    let tests = logfile::list(p.find(&id).and_then(|l| l.get("tests")).unwrap_or(""));
    if tests.is_empty() {
        return usage_err("verify", format!("{id} records no tests; set `test = <command>` in trace/config for future logs"));
    }
    let max_lines = cfg.number("evidence.max_lines", 500).unwrap_or(500);
    let timeout = Duration::from_secs(cfg.number("test.timeout", 900).unwrap_or(900) as u64);
    let head = changes::head(root);
    let dirty = !changes::current(root, &cfg.all("ignore")).unwrap_or_default().is_empty();

    let mut full = format!(
        "# trace evidence for {id}\n# time: {} | head: {head} | dirty: {}\n",
        util::now_utc(),
        if dirty { "yes" } else { "no" }
    );
    let (mut failed, mut total_ms) = (0, 0u128);
    for cmd in &tests {
        let start = Instant::now();
        let run = shell(cmd, root, timeout);
        let ms = start.elapsed().as_millis();
        total_ms += ms;
        full.push_str(&format!("\n$ {cmd}\n"));
        let code = run.code.unwrap_or(-1);
        if code != 0 {
            failed += 1;
        }
        full.push_str(&format!("exit: {code} | duration_ms: {ms}\n"));
        if let Some(note) = &run.note {
            full.push_str(&format!("trace: {note}\n"));
        }
        full.push_str(&run.output);
        if !full.ends_with('\n') {
            full.push('\n');
        }
    }
    if !full.ends_with('\n') {
        full.push('\n');
    }
    let kept = cap(&full, max_lines);
    let n = (1..).find(|n| !root.join(format!("trace/evidence/{id}-{n}.txt")).exists()).unwrap_or(1);
    let rel = format!("trace/evidence/{id}-{n}.txt");
    let status = if failed == 0 { "TESTED" } else { "FAILED" };
    let data = format!(
        "{status} evidence={rel} sha={} full={} cmds={} failed={failed} ms={total_ms} head={head} dirty={}",
        util::sha16(kept.as_bytes()),
        util::sha16(full.as_bytes()),
        tests.len(),
        if dirty { "yes" } else { "no" }
    );

    let events_path = root.join("trace/events.tsv");
    let mut undo = Undo::default();
    undo.save(&events_path);
    undo.save(&root.join("MAIN.md"));
    undo.save(&root.join(&rel));
    let written = fs::create_dir_all(root.join("trace/evidence"))
        .and_then(|_| fs::write(root.join(&rel), &kept))
        .and_then(|_| events::append(&events_path, "status", &id, &data))
        .and_then(|_| main_md::update(root));
    let commit = written.map_err(|e| e.to_string()).and_then(|_| {
        gitcommit::run(
            root,
            &gitcommit::Commit {
                subject: format!("{id}: verify {status}"),
                body: None,
                log_id: Some(&id),
                paths: Some(vec![rel.clone(), "trace/events.tsv".into(), "MAIN.md".into()]),
                trailers: gitcommit::trailers(&cfg, extra_trailers),
            },
        )
    });
    if let Err(e) = commit {
        undo.restore();
        return usage_err("verify", format!("could not record evidence, nothing kept: {e}"));
    }

    if json {
        println!(
            "{{\"id\":{},\"status\":{},\"evidence\":{},\"commands\":{},\"failed\":{failed},\"ms\":{total_ms},\"dirty\":{dirty}}}",
            json_str(&id),
            json_str(status),
            json_str(&rel),
            tests.len()
        );
    } else {
        println!("{id} {status}: {} command(s), {failed} failed, {total_ms} ms; evidence {rel}", tests.len());
        if dirty {
            println!("warn: uncommitted changes were present; evidence may not match the sealed code");
        }
        if failed == 0 {
            println!("next: independent review, then `trace verdict {id} PASS|NEEDS_REVISION|REJECTED --note \"...\"`");
        } else {
            println!("next: read {rel}, fix, then `trace log \"fix ...\" --thread log{}`", p.find(&id).map_or(0, |l| l.thread));
        }
    }
    i32::from(failed > 0)
}

// ---------- trace verdict ----------

pub struct VerdictArgs<'a> {
    pub id: &'a str,
    pub verdict: &'a str,
    pub note: &'a str,
    pub by: Option<&'a str>,
    pub trailers: &'a [String],
}

pub fn run_verdict(root: &Path, a: &VerdictArgs, json: bool) -> i32 {
    let verdict = a.verdict.to_ascii_uppercase();
    if !VERDICTS.contains(&verdict.as_str()) {
        return usage_err("verdict", format!("verdict must be one of {}", VERDICTS.join(", ")));
    }
    if a.note.trim().is_empty() {
        return usage_err("verdict", "--note must explain the findings and evidence".into());
    }
    let p = Project::load(root);
    let id = match sealed_log(&p, Some(a.id)) {
        Ok(id) => id,
        Err(e) => return usage_err("verdict", e),
    };
    if verdict == "PASS" {
        if let Err(e) = check_evidence(root, &p, &id) {
            return usage_err("verdict", format!("PASS refused: {e}"));
        }
    }
    let cfg = match load_config(root) {
        Ok(c) => c,
        Err(e) => return usage_err("verdict", e),
    };
    let by = a
        .by
        .map(String::from)
        .or_else(|| std::env::var("TRACE_ACTOR").ok())
        .or_else(|| util::git(root, &["config", "user.name"]).ok().map(|s| s.trim().to_string()))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "unknown".into())
        .replace(' ', "_");
    let data = format!("{verdict} by={by} note={}", a.note.trim());

    let events_path = root.join("trace/events.tsv");
    let mut undo = Undo::default();
    undo.save(&events_path);
    undo.save(&root.join("MAIN.md"));
    let written = events::append(&events_path, "verdict", &id, &data).and_then(|_| main_md::update(root));
    let result = written.map_err(|e| e.to_string()).and_then(|_| {
        gitcommit::run(
            root,
            &gitcommit::Commit {
                subject: format!("{id}: verdict {verdict}"),
                body: None,
                log_id: Some(&id),
                paths: Some(vec!["trace/events.tsv".into(), "MAIN.md".into()]),
                trailers: gitcommit::trailers(&cfg, a.trailers),
            },
        )
    });
    if let Err(e) = result {
        undo.restore();
        return usage_err("verdict", format!("could not record verdict, nothing kept: {e}"));
    }
    let status = Project::load(root).status(&id);
    if json {
        println!(
            "{{\"id\":{},\"verdict\":{},\"status\":{},\"by\":{}}}",
            json_str(&id),
            json_str(&verdict),
            json_str(&status),
            json_str(&by)
        );
    } else {
        println!("{id} verdict {verdict} by {by}; status now {status}");
        let next = match verdict.as_str() {
            "PASS" => "next: `trace audit`".to_string(),
            "NEEDS_REVISION" => format!("next: fix in a follow-up `trace log \"...\" --thread log{}`", id[3..].split('.').next().unwrap_or("")),
            _ => format!("next: `trace rollback {id}` or supersede it with a new log"),
        };
        println!("{next}");
    }
    0
}

/// PASS needs the latest test run to be TESTED and its evidence file untouched.
fn check_evidence(root: &Path, p: &Project, id: &str) -> Result<(), String> {
    let last = p
        .events_for(id)
        .filter(|e| e.kind == "status")
        .last()
        .ok_or_else(|| format!("no test evidence for {id}; run `trace verify {id}`"))?;
    if !last.data.starts_with("TESTED") {
        return Err(format!("latest test run is not TESTED ({})", last.data.split(' ').next().unwrap_or("")));
    }
    let rel = events::data_value(&last.data, "evidence").ok_or("evidence path missing in event")?;
    let want = events::data_value(&last.data, "sha").ok_or("evidence sha missing in event")?;
    let got = util::file_sha16(&root.join(rel)).map_err(|e| format!("{rel}: {e}"))?;
    if got != want {
        return Err(format!("{rel} changed after it was recorded"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::cap;

    #[test]
    fn caps_long_output() {
        let text: String = (1..=20).map(|i| format!("l{i}\n")).collect();
        let c = cap(&text, 4);
        assert!(c.starts_with("l1\nl2\n... [truncated 16 lines"));
        assert!(c.ends_with("l19\nl20\n"));
        assert_eq!(cap("a\nb\n", 4), "a\nb\n");
    }
}
