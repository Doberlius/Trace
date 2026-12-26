//! `trace verify`: run the configured tests on request and store the output as evidence.
//! Appends one event and commits only Trace's own files.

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


/// Resolve `id` (or the most recently sealed log) and require that it is sealed.
pub(crate) fn sealed_log(p: &Project, id: Option<&str>) -> Result<String, String> {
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
pub(crate) struct Run {
    pub(crate) code: Option<i32>,
    pub(crate) output: String,
    pub(crate) note: Option<String>,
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

pub(crate) fn shell(cmd: &str, dir: &Path, timeout: Duration) -> Run {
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
    // Unknown is not clean: without this, evidence could claim `dirty=no` falsely.
    let dirty = match changes::list(root, &cfg.all("ignore")) {
        Ok(c) => !c.is_empty(),
        Err(e) => return usage_err("verify", format!("could not read changes, tests not run: {e}")),
    };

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
    // Tests ran unlocked (parallel verifies are fine); naming and recording are serialized.
    let _lock = match crate::lock::acquire(root) {
        Ok(l) => l,
        Err(e) => return usage_err("verify", e),
    };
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
    }
    i32::from(failed > 0)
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
