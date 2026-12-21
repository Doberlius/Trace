//! Findings shared by `validate` and `audit`, and their text/JSON report.

use crate::util::json_str;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warn,
}

#[derive(Debug, Clone)]
pub struct Finding {
    pub sev: Severity,
    pub code: &'static str,
    pub path: String,
    pub msg: String,
}

impl Finding {
    pub fn error(code: &'static str, path: impl Into<String>, msg: impl Into<String>) -> Self {
        Finding { sev: Severity::Error, code, path: path.into(), msg: msg.into() }
    }
    pub fn warn(code: &'static str, path: impl Into<String>, msg: impl Into<String>) -> Self {
        Finding { sev: Severity::Warn, code, path: path.into(), msg: msg.into() }
    }
}

/// Print findings and return the exit code: 1 on errors (or warnings with `strict`), else 0.
pub fn report(cmd: &str, findings: &[Finding], json: bool, strict: bool) -> i32 {
    let errors = findings.iter().filter(|f| f.sev == Severity::Error).count();
    let warns = findings.len() - errors;
    let failed = errors > 0 || (strict && warns > 0);
    if json {
        let items: Vec<String> = findings
            .iter()
            .map(|f| {
                format!(
                    "{{\"severity\":{},\"code\":{},\"path\":{},\"msg\":{}}}",
                    json_str(if f.sev == Severity::Error { "error" } else { "warn" }),
                    json_str(f.code),
                    json_str(&f.path),
                    json_str(&f.msg)
                )
            })
            .collect();
        println!(
            "{{\"command\":{},\"ok\":{},\"errors\":{errors},\"warnings\":{warns},\"findings\":[{}]}}",
            json_str(cmd),
            !failed,
            items.join(",")
        );
    } else {
        for f in findings {
            let sev = if f.sev == Severity::Error { "ERROR" } else { "WARN " };
            println!("{sev} {} {}: {}", f.code, f.path, f.msg);
        }
        if findings.is_empty() {
            println!("{cmd}: ok");
        } else {
            println!("{cmd}: {errors} error(s), {warns} warning(s)");
        }
    }
    i32::from(failed)
}
