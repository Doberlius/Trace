//! `trace/config`: `key = value` lines, `#` comments, repeated keys form lists.

pub struct Config {
    entries: Vec<(String, String)>,
}

impl Config {
    pub fn parse(text: &str) -> Result<Config, String> {
        let mut entries = Vec::new();
        for (i, raw) in text.lines().enumerate() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (k, v) = line
                .split_once('=')
                .ok_or_else(|| format!("line {}: expected `key = value`", i + 1))?;
            let k = k.trim();
            if k.is_empty() {
                return Err(format!("line {}: empty key", i + 1));
            }
            entries.push((k.to_string(), v.trim().to_string()));
        }
        Ok(Config { entries })
    }

    /// Last value for `key`.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.entries.iter().rev().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }

    /// All values for `key`, in order.
    pub fn all(&self, key: &str) -> Vec<&str> {
        self.entries.iter().filter(|(k, _)| k == key).map(|(_, v)| v.as_str()).collect()
    }

    /// Numeric setting with a default.
    pub fn number(&self, key: &str, default: usize) -> Result<usize, String> {
        match self.get(key) {
            None => Ok(default),
            Some(v) => v.parse().map_err(|_| format!("{key}: `{v}` is not a number")),
        }
    }
}

/// Default config written by `trace init`.
pub fn default_text(test_cmd: Option<&str>) -> String {
    let test = match test_cmd {
        Some(cmd) => format!("test = {cmd}"),
        None => "# test = <your test command>".to_string(),
    };
    format!(
        "# Trace config: key = value. Repeat a key to make a list.\n\
version = 0.1.0\n\
{test}\n\
# Paths that never need a log.\n\
ignore = target/\n\
ignore = node_modules/\n\
ignore = *.lock\n\
ignore = trace/\n\
ignore = MAIN.md\n\
# Big files Git ignores: commits record their size and fingerprint in trace/assets.tsv.\n\
# asset = *.blend\n\
limit.main = 60\n\
limit.log = 40\n\
limit.snapshot = 80\n\
evidence.max_lines = 500\n# seconds per test command before its process tree is killed\ntest.timeout = 900\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_lists_and_comments() {
        let c = Config::parse("# c\na = 1\nb = x\nb = y\n\n").unwrap();
        assert_eq!(c.get("a"), Some("1"));
        assert_eq!(c.all("b"), vec!["x", "y"]);
        assert_eq!(c.number("a", 9).unwrap(), 1);
        assert_eq!(c.number("zz", 9).unwrap(), 9);
    }

    #[test]
    fn rejects_bad_lines() {
        assert!(Config::parse("nonsense").is_err());
        assert!(Config::parse(" = v").is_err());
        assert!(Config::parse("n = x").unwrap().number("n", 1).is_err());
    }

    #[test]
    fn default_parses() {
        let c = Config::parse(&default_text(Some("cargo test"))).unwrap();
        assert_eq!(c.get("test"), Some("cargo test"));
        assert_eq!(c.number("limit.log", 0).unwrap(), 40);
    }
}
