use crate::paths::normalize_slashes_lower;
use regex::{Regex, RegexSet};
use std::env;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

#[derive(Debug, Clone)]
pub struct SecretHit {
    pub label: &'static str,
    pub line: usize,
}

const SECRET_DEFS: &[(&str, &str)] = &[
    ("GitHub PAT", r"\b(?:ghp|gho|ghu|ghs|ghr)_[A-Za-z0-9]{30,}\b"),
    ("GitHub Fine-Grained PAT", r"\bgithub_pat_[A-Za-z0-9_]{30,}\b"),
    (
        "OpenAI/Anthropic Secret Key",
        r"\bsk-(?:proj-|ant-api\d+-)?[A-Za-z0-9_-]{24,}\b",
    ),
    ("Google API Key", r"\bAIza[0-9A-Za-z_-]{35}\b"),
    ("AWS Access Key ID", r"\b(?:AKIA|ASIA)[0-9A-Z]{16}\b"),
    ("Slack Token", r"\bxox[baprs]-[0-9A-Za-z-]{20,}\b"),
    ("PEM Private Key", r"-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----"),
    (
        "JWT Token",
        r"\beyJ[A-Za-z0-9_-]{10,}\.eyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\b",
    ),
    ("Bearer Token", r"\bBearer\s+[A-Za-z0-9._~+/=-]{24,}\b"),
    (
        "Database URL With Password",
        r"(?i)\b(?:postgres(?:ql)?|mysql|mongodb(?:\+srv)?|redis|rediss)://[^:\s/]*:[^@\s*]{6,}@",
    ),
    (
        "Hardcoded Secret Assignment",
        r#"(?i)\b(?:password|passwd|api_key|apikey|secret_key|private_key|access_token|auth_token|client_secret)\s*[:=]\s*["']?[A-Za-z0-9._~+/=-]{12,}["']?"#,
    ),
];

fn secret_set() -> &'static RegexSet {
    static SET: OnceLock<RegexSet> = OnceLock::new();
    SET.get_or_init(|| {
        RegexSet::new(SECRET_DEFS.iter().map(|(_, pat)| *pat)).expect("valid static secret RegexSet")
    })
}

fn secret_regexes() -> &'static [Regex] {
    static RES: OnceLock<Vec<Regex>> = OnceLock::new();
    RES.get_or_init(|| {
        SECRET_DEFS
            .iter()
            .map(|(_, pat)| Regex::new(pat).expect("valid static secret regex"))
            .collect()
    })
}

fn is_uuid_literal(val: &str) -> bool {
    let b = val.as_bytes();
    if b.len() != 36 {
        return false;
    }
    for (i, &c) in b.iter().enumerate() {
        if matches!(i, 8 | 13 | 18 | 23) {
            if c != b'-' {
                return false;
            }
        } else if !c.is_ascii_hexdigit() {
            return false;
        }
    }
    true
}

fn is_placeholder_value(val: &str) -> bool {
    let low = val.trim_matches(|c| c == '"' || c == '\'').to_lowercase();
    low.starts_with('<')
        || low.starts_with('[')
        || low.starts_with('$')
        || low.starts_with("env.")
        || low.starts_with("process.env")
        || low.starts_with("redacted")
        || low.starts_with("changeme")
        || low.starts_with("example")
        || low.starts_with("placeholder")
}

/// Single-pass RegexSet scan with individual-rule extraction only on candidate lines.
pub fn detect_secrets(text: &str) -> Vec<SecretHit> {
    let set = secret_set();
    let mut hits = Vec::new();
    for (idx, line) in text.replace("\r\n", "\n").lines().enumerate() {
        if line.len() < 14 {
            continue;
        }
        let matches = set.matches(line);
        if !matches.matched_any() {
            continue;
        }
        let res = secret_regexes();
        for rule_idx in matches.iter() {
            if let Some(m) = res[rule_idx].find(line) {
                let matched = m.as_str();
                let token = matched
                    .split([':', '=', ' ', '\t'])
                    .next_back()
                    .unwrap_or("")
                    .trim_matches(|c| c == '"' || c == '\'');
                if is_uuid_literal(token) || is_placeholder_value(token) {
                    continue;
                }
                hits.push(SecretHit {
                    label: SECRET_DEFS[rule_idx].0,
                    line: idx + 1,
                });
            }
        }
    }
    hits
}

pub fn is_memory_path(raw_path: &str, cwd: &str) -> bool {
    if raw_path.trim().is_empty() {
        return false;
    }
    let p = Path::new(raw_path);
    let resolved: PathBuf = if p.is_absolute() || cwd.trim().is_empty() {
        p.to_path_buf()
    } else {
        Path::new(cwd).join(p)
    };
    let norm = normalize_slashes_lower(&resolved.to_string_lossy());
    if let Ok(custom) = env::var("ANTIGRAVITY_MEMORY_HOME") {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            let custom_norm = normalize_slashes_lower(trimmed);
            let custom_norm = custom_norm.trim_end_matches('/');
            if norm == custom_norm || norm.starts_with(&format!("{custom_norm}/")) {
                return true;
            }
        }
    }
    norm.contains("/.agents/memory/")
        || norm.ends_with("/.agents/memory")
        || norm.contains("/.gemini/memory/")
        || norm.ends_with("/.gemini/memory")
        || norm.starts_with(".agents/memory/")
}
