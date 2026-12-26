//! Small shared helpers: hashing, time, git, paths, JSON escaping.

use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

/// First 16 hex chars (64 bits) of SHA-256.
pub fn sha16(data: &[u8]) -> String {
    Sha256::digest(data).iter().take(8).map(|b| format!("{b:02x}")).collect()
}

/// Normalize line endings so hashes are stable across Windows/Unix checkouts.
pub fn normalize(text: &str) -> String {
    text.replace("\r\n", "\n")
}

/// Hash of a text file's normalized content.
pub fn file_sha16(path: &Path) -> std::io::Result<String> {
    let text = std::fs::read_to_string(path)?;
    Ok(sha16(normalize(&text).as_bytes()))
}

/// Current UTC time as `YYYY-MM-DDTHH:MM:SSZ`.
pub fn now_utc() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let (y, m, d) = civil_from_days(secs.div_euclid(86_400));
    let rem = secs.rem_euclid(86_400);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

/// Where this checkout sits in its repository. One `git rev-parse` per process (each git
/// launch costs tens of ms on Windows), cached for the process's root.
#[derive(Clone, Default)]
pub struct RepoInfo {
    /// Path of root inside the repository, with trailing `/` (empty at the top).
    pub prefix: String,
    /// This worktree's git dir (per-worktree caches live here).
    pub git_dir: std::path::PathBuf,
    /// The shared git dir (config, refs).
    pub common_dir: std::path::PathBuf,
    pub toplevel: std::path::PathBuf,
}

static REPO_INFO: std::sync::OnceLock<(std::path::PathBuf, RepoInfo)> = std::sync::OnceLock::new();

pub fn repo_info(root: &Path) -> RepoInfo {
    if let Some((r, info)) = REPO_INFO.get() {
        if r == root {
            return info.clone();
        }
    }
    let out = git(root, &["rev-parse", "--show-prefix", "--git-dir", "--git-common-dir", "--show-toplevel"]).unwrap_or_default();
    let mut lines = out.lines();
    let mut next = || lines.next().unwrap_or("").trim().to_string();
    let prefix = next();
    let abs = |p: String| if p.is_empty() { root.to_path_buf() } else { root.join(p) };
    let (git_dir, common_dir) = (abs(next()), abs(next()));
    let info = RepoInfo { prefix, git_dir, common_dir, toplevel: abs(next()) };
    let _ = REPO_INFO.set((root.to_path_buf(), info.clone()));
    info
}

/// A file inside this checkout's git dir (e.g. `.git/trace-ids`): local, never committed.
pub fn git_path(root: &Path, name: &str) -> Option<std::path::PathBuf> {
    let dir = repo_info(root).git_dir;
    (!dir.as_os_str().is_empty()).then(|| dir.join(name))
}

/// Write via a temp file + rename, so a concurrent reader never sees half a file.
pub fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

/// `40 s`, `12 min`, `5 h` or `3 d`.
pub fn short_age(secs: u64) -> String {
    match secs {
        0..=119 => format!("{secs} s"),
        120..=7199 => format!("{} min", secs / 60),
        7200..=172_799 => format!("{} h", secs / 3600),
        _ => format!("{} d", secs / 86_400),
    }
}

/// Parse `YYYY-MM-DDTHH:MM:SSZ` (as written by `now_utc`) to Unix seconds.
pub fn utc_to_unix(t: &str) -> Option<i64> {
    let n = |r: std::ops::Range<usize>| t.get(r)?.parse::<i64>().ok();
    let (y, m, d) = (n(0..4)?, n(5..7)?, n(8..10)?);
    let (hh, mm, ss) = (n(11..13)?, n(14..16)?, n(17..19)?);
    // Inverse of civil_from_days (Hinnant).
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86_400 + hh * 3600 + mm * 60 + ss)
}

/// Days since 1970-01-01 to (year, month, day). Howard Hinnant's algorithm.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

/// Run git in `dir`; Ok(stdout) on success, Err(stderr) otherwise.
pub fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .map_err(|e| format!("cannot run git: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

/// Like `git`, feeding `input` on stdin. File lists go this way, never as arguments:
/// Windows refuses command lines over 32,767 characters.
pub fn git_stdin(dir: &Path, args: &[&str], input: String) -> Result<String, String> {
    git_index(dir, args, input, None)
}

/// Like `git_stdin`, on another index file than the checkout's own when `index` is given.
pub fn git_index(dir: &Path, args: &[&str], input: String, index: Option<&Path>) -> Result<String, String> {
    use std::io::Write;
    let mut child = Command::new("git")
        .envs(index.map(|i| ("GIT_INDEX_FILE", i)))
        .args(args)
        .current_dir(dir)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("cannot run git: {e}"))?;
    // Written from a thread: git answers while it reads, and a full pipe would deadlock.
    let stdin = child.stdin.take();
    let writer = std::thread::spawn(move || stdin.map(|mut s| s.write_all(input.as_bytes())));
    let out = child.wait_with_output().map_err(|e| format!("cannot run git: {e}"))?;
    let _ = writer.join(); // a write error means git exited early; its status says why
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

/// Walk up from `start` to the directory containing `trace/config`.
pub fn find_root(start: &Path) -> Option<PathBuf> {
    start
        .ancestors()
        .find(|p| p.join("trace").join("config").is_file())
        .map(Path::to_path_buf)
}

/// Path relative to root, with forward slashes, for stable output.
pub fn rel(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

/// A path typed in `cwd`, relative to root (empty = root itself). Purely lexical, so it also
/// works for deleted files.
pub fn root_relative(root: &Path, cwd: &Path, typed: &str) -> Result<String, String> {
    let mut full = PathBuf::new();
    for part in cwd.join(typed).components() {
        match part {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                full.pop();
            }
            p => full.push(p),
        }
    }
    if full == root {
        return Ok(String::new());
    }
    crate::cmd_hooks::relative(root, &full.to_string_lossy()).ok_or_else(|| format!("`{typed}` is outside {}", root.display()))
}

/// First 16 hex chars of SHA-256 of a file's raw bytes, read in chunks (files can be huge).
pub fn raw_sha16(path: &Path) -> std::io::Result<String> {
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize().iter().take(8).map(|b| format!("{b:02x}")).collect())
}

/// Escape a string for inclusion in JSON output.
pub fn json_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod time_tests {
    #[test]
    fn utc_round_trip() {
        assert_eq!(super::utc_to_unix("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(super::utc_to_unix("2026-12-21T10:17:58Z"), Some(1_797_848_278));
        assert_eq!(super::utc_to_unix("2000-02-29T23:59:59Z"), Some(951_868_799));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_dates() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(11_016), (2000, 2, 29));
        assert_eq!(civil_from_days(20_808), (2026, 12, 21));
    }

    #[test]
    fn hash_ignores_crlf() {
        assert_eq!(sha16(normalize("a\r\nb\n").as_bytes()), sha16(b"a\nb\n"));
        assert_eq!(sha16(b"x").len(), 16);
    }

    #[test]
    fn json_escaping() {
        assert_eq!(json_str("a\"b\\c\n"), r#""a\"b\\c\n""#);
    }
}
