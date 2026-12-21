//! One writer at a time per checkout. `trace/.lock` is created atomically (create_new);
//! while held, a heartbeat refreshes its mtime every few seconds, so a lock whose holder
//! crashed is recognised as stale quickly, while a long operation (e.g. a slow pre-commit
//! hook) never loses its lock. Readers (status, show, audit without writes) never lock.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime};

const HEARTBEAT: Duration = Duration::from_secs(5);
const STALE: Duration = Duration::from_secs(30);
const WAIT: Duration = Duration::from_secs(600);

/// Path of the lock this process holds, so the closed-pipe exit path can release it.
static HELD: Mutex<Option<PathBuf>> = Mutex::new(None);

pub struct Lock {
    path: PathBuf,
    stop: Arc<AtomicBool>,
}

fn age(path: &Path) -> Option<Duration> {
    let modified = fs::metadata(path).and_then(|m| m.modified()).ok()?;
    SystemTime::now().duration_since(modified).ok().or(Some(Duration::ZERO))
}

pub fn acquire(root: &Path) -> Result<Lock, String> {
    let path = root.join("trace/.lock");
    let start = std::time::Instant::now();
    let mut pause = 10u64;
    loop {
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut f) => {
                let _ = writeln!(f, "pid {}", std::process::id());
                let stop = Arc::new(AtomicBool::new(false));
                let (p, s) = (path.clone(), stop.clone());
                thread::spawn(move || {
                    while !s.load(Ordering::Relaxed) {
                        thread::sleep(HEARTBEAT);
                        if s.load(Ordering::Relaxed) {
                            break;
                        }
                        if let Ok(f) = OpenOptions::new().write(true).open(&p) {
                            let _ = f.set_modified(SystemTime::now());
                        }
                    }
                });
                *HELD.lock().unwrap_or_else(|e| e.into_inner()) = Some(path.clone());
                return Ok(Lock { path, stop });
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                if age(&path).is_some_and(|a| a > STALE) {
                    // Holder died without releasing; whoever removes it first retries the create.
                    let _ = fs::remove_file(&path);
                    continue;
                }
                if start.elapsed() > WAIT {
                    return Err("another trace command holds trace/.lock (waited 10 min)".into());
                }
                // Jittered backoff so many waiters do not retry in lockstep.
                let jitter = u64::from(std::process::id() % 7) + (start.elapsed().as_millis() as u64 % 5);
                thread::sleep(Duration::from_millis(pause + jitter));
                pause = (pause * 2).min(200);
            }
            Err(e) => return Err(format!("cannot create trace/.lock: {e}")),
        }
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = fs::remove_file(&self.path);
        *HELD.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

/// Release a held lock on an abrupt exit (no destructors run).
pub fn release_on_exit() {
    if let Some(p) = HELD.lock().unwrap_or_else(|e| e.into_inner()).take() {
        let _ = fs::remove_file(p);
    }
}
