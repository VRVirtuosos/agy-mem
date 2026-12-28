use crate::paths::{canonicalize_nearest, normalize_slashes_lower};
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
            for m in res[rule_idx].find_iter(line) {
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
                break;
            }
        }
    }
    hits
}

pub fn is_memory_path(raw_path: &str, cwd: &str) -> bool {
    if raw_path.trim().is_empty() {
        return false;
    }
    let p = Path::new(raw_path.trim());
    let resolved: PathBuf = if p.is_absolute() || cwd.trim().is_empty() {
        p.to_path_buf()
    } else {
        Path::new(cwd).join(p)
    };
    let canon = canonicalize_nearest(&resolved);
    let norm = normalize_slashes_lower(&canon.to_string_lossy());
    let raw_norm = normalize_slashes_lower(&resolved.to_string_lossy());
    if let Ok(custom) = env::var("ANTIGRAVITY_MEMORY_HOME") {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            let custom_canon = canonicalize_nearest(Path::new(trimmed));
            let custom_norm = normalize_slashes_lower(&custom_canon.to_string_lossy());
            let custom_norm = custom_norm.trim_end_matches('/');
            if norm == custom_norm || norm.starts_with(&format!("{custom_norm}/")) {
                return true;
            }
        }
    }
    let matches_mem = |s: &str| {
        s.contains("/.agents/memory/")
            || s.ends_with("/.agents/memory")
            || s.contains("/.gemini/memory/")
            || s.ends_with("/.gemini/memory")
            || s.starts_with(".agents/memory/")
            || s == ".agents/memory"
    };
    matches_mem(&norm) || matches_mem(&raw_norm)
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct ScanFinding {
    pub file: String,
    pub line: usize,
    pub label: String,
}

fn is_test_like_path(rel: &str) -> bool {
    let low = rel.to_lowercase();
    low.starts_with("tests/")
        || low.contains("/tests/")
        || low.contains("/__tests__/")
        || low.ends_with("_test.rs")
        || low.ends_with("_test.go")
        || low.contains(".test.")
        || low.contains(".spec.")
}

fn read_text_for_scan(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > 2 * 1024 * 1024 {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    let check_len = bytes.len().min(8192);
    if bytes[..check_len].contains(&0) {
        return None;
    }
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

fn collect_scan_files(root: &Path, cur: &Path, exclude_tests: bool, out: &mut Vec<(PathBuf, String)>) {
    let Ok(entries) = std::fs::read_dir(cur) else {
        return;
    };
    for ent in entries.flatten() {
        let p = ent.path();
        let Ok(ft) = ent.file_type() else {
            continue;
        };
        if ft.is_symlink() {
            continue;
        }
        let name = ent.file_name().to_string_lossy().to_lowercase();
        if ft.is_dir() {
            if matches!(
                name.as_str(),
                ".git"
                    | "node_modules"
                    | "target"
                    | "dist"
                    | "build"
                    | "coverage"
                    | "__pycache__"
                    | ".next"
                    | ".nuxt"
                    | ".venv"
                    | "venv"
            ) {
                continue;
            }
            collect_scan_files(root, &p, exclude_tests, out);
        } else if ft.is_file() {
            if matches!(
                name.as_str(),
                "package-lock.json" | "yarn.lock" | "pnpm-lock.yaml" | "cargo.lock"
            ) {
                continue;
            }
            let rel = p
                .strip_prefix(root)
                .map(|r| r.to_string_lossy().replace('\\', "/"))
                .unwrap_or_else(|_| p.to_string_lossy().replace('\\', "/"));
            if exclude_tests && is_test_like_path(&rel) {
                continue;
            }
            out.push((p, rel));
        }
    }
}

fn scan_staged_diff(repo_dir: &Path, exclude_tests: bool) -> Result<Vec<ScanFinding>, String> {
    use std::process::{Command, Stdio};
    let out = Command::new("git")
        .arg("-C")
        .arg(repo_dir)
        .args(["diff", "--cached", "-U0", "--no-color"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("Failed running git diff --cached: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("git diff --cached failed: {}", err.trim()));
    }
    let diff = String::from_utf8_lossy(&out.stdout);
    let mut findings = Vec::new();
    let mut cur_file = String::new();
    let mut cur_line: usize = 0;

    for raw in diff.lines() {
        if let Some(rest) = raw.strip_prefix("+++ ") {
            let trimmed = rest.trim();
            if let Some(inner) = trimmed.strip_prefix("\"b/").and_then(|s| s.strip_suffix('"')) {
                cur_file = inner.replace("\\\"", "\"").replace("\\\\", "\\");
            } else if let Some(unquoted) = trimmed.strip_prefix("b/") {
                cur_file = unquoted.to_string();
            } else if trimmed == "/dev/null" {
                cur_file.clear();
            }
            continue;
        }
        if raw.starts_with("@@ ") {
            if let Some(plus_part) = raw.split('+').nth(1) {
                let num_str: String = plus_part
                    .chars()
                    .take_while(|c| c.is_ascii_digit())
                    .collect();
                cur_line = num_str.parse().unwrap_or(1);
            }
            continue;
        }
        if let Some(added) = raw.strip_prefix('+') {
            if raw.starts_with("+++") {
                continue;
            }
            if !exclude_tests || !is_test_like_path(&cur_file) {
                for hit in detect_secrets(added) {
                    findings.push(ScanFinding {
                        file: cur_file.clone(),
                        line: cur_line,
                        label: hit.label.to_string(),
                    });
                }
            }
            cur_line += 1;
        }
    }
    Ok(findings)
}

/// Standalone fast secret scanner over a file, workspace directory, or staged git diff (`--staged`).
/// Returns `(is_clean, formatted_report)`.
pub fn cmd_scan_secrets(
    target: &Path,
    staged_only: bool,
    exclude_tests: bool,
    as_json: bool,
) -> Result<(bool, String), String> {
    let mut findings = if staged_only {
        scan_staged_diff(target, exclude_tests)?
    } else if target.is_file() {
        let disp = target.display().to_string();
        match read_text_for_scan(target) {
            Some(text) => detect_secrets(&text)
                .into_iter()
                .map(|h| ScanFinding {
                    file: disp.clone(),
                    line: h.line,
                    label: h.label.to_string(),
                })
                .collect(),
            None => Vec::new(),
        }
    } else {
        let mut files = Vec::new();
        collect_scan_files(target, target, exclude_tests, &mut files);
        let mut hits = Vec::new();
        for (p, rel) in files {
            if let Some(text) = read_text_for_scan(&p) {
                for h in detect_secrets(&text) {
                    hits.push(ScanFinding {
                        file: rel.clone(),
                        line: h.line,
                        label: h.label.to_string(),
                    });
                }
            }
        }
        hits
    };
    findings.sort_by(|a, b| a.file.cmp(&b.file).then_with(|| a.line.cmp(&b.line)));

    let clean = findings.is_empty();
    let out = if as_json {
        serde_json::to_string_pretty(&serde_json::json!({
            "clean": clean,
            "count": findings.len(),
            "findings": findings
        }))
        .unwrap_or_default()
    } else if clean {
        format!(
            "Secret Scan: CLEAN (0 findings, mode={})",
            if staged_only { "staged" } else { "workspace" }
        )
    } else {
        let mut s = format!(
            "Secret Scan: {} POTENTIAL SECRET(S) DETECTED:\n",
            findings.len()
        );
        for f in &findings {
            s.push_str(&format!("  ! {}:{} — {}\n", f.file, f.line, f.label));
        }
        s
    };
    Ok((clean, out))
}
