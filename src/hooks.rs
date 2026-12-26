use crate::check::{LIMIT_TOPIC, STALE_DAYS};
use crate::paths::{days_since_iso, find_project_memory_dir, global_memory_dir, read_clean};
use crate::secrets::{detect_secrets, is_memory_path};
use regex::Regex;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, OnceLock};
use std::thread;
use std::time::Duration;

const MAX_INJECT_CHARS: usize = 3500;
const STALE_ACTIVE_DAYS: i64 = 7;

fn read_stdin_safe(timeout_ms: u64) -> String {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut buf = String::new();
        let _ = std::io::stdin().read_to_string(&mut buf);
        let _ = tx.send(buf);
    });
    rx.recv_timeout(Duration::from_millis(timeout_ms))
        .unwrap_or_default()
}

fn date_meta_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)(?:Last updated|Verified):\s*(20\d{2}-\d{2}-\d{2})")
            .expect("valid date regex")
    })
}

fn active_idle_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?im)^\s*Status:\s*IDLE\b").expect("valid idle regex"))
}

fn active_updated_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?im)^\s*Updated:\s*(20\d{2}-\d{2}-\d{2})").expect("valid updated regex")
    })
}

fn quick_health_scan(mem_dir: &Path, index_content: &str, prefix: &str) -> Vec<String> {
    let mut warnings = Vec::new();
    let Ok(entries) = fs::read_dir(mem_dir) else {
        return warnings;
    };
    let index_low = index_content.to_lowercase();
    for ent in entries.flatten() {
        let path = ent.path();
        if !path.is_file() {
            continue;
        }
        let name = ent.file_name().to_string_lossy().to_string();
        if !name.ends_with(".md") || name == "INDEX.md" || name == "ACTIVE.md" {
            continue;
        }
        if !index_low.contains(&name.to_lowercase()) {
            warnings.push(format!("{prefix} orphan not in INDEX.md: {name}"));
        }
        let content = read_clean(&path).unwrap_or_default();
        let line_count = content.trim().lines().count();
        if line_count > LIMIT_TOPIC {
            warnings.push(format!(
                "{prefix} {name} is {line_count} lines (cap {LIMIT_TOPIC})"
            ));
        }
        if let Some(cap) = date_meta_re().captures(&content) {
            if let Some(age) = days_since_iso(&cap[1]) {
                if age > STALE_DAYS {
                    warnings.push(format!("{prefix} {name} stale ({age}d old)"));
                }
            }
        }
    }
    warnings
}

fn format_active_handoff(active_text: &str, proj_name: &str) -> Option<String> {
    let trimmed = active_text.trim();
    if trimmed.is_empty() || active_idle_re().is_match(trimmed) {
        return None;
    }
    let stale_tag = active_updated_re()
        .captures(trimmed)
        .and_then(|c| days_since_iso(&c[1]))
        .filter(|&age| age > STALE_ACTIVE_DAYS)
        .map(|age| format!(" [STALE HAND-OFF: {age}d old — confirm with user before resuming]"))
        .unwrap_or_default();
    let clipped: String = trimmed.lines().take(40).collect::<Vec<_>>().join("\n");
    Some(format!("### Active Hand-Off ({proj_name}){stale_tag}\n{clipped}"))
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    let cut: String = text.chars().take(max_chars.saturating_sub(72)).collect();
    let safe = match cut.rfind('\n') {
        Some(pos) if pos > 200 => &cut[..pos],
        _ => &cut,
    };
    format!(
        "{safe}\n... [truncated to stay under {max_chars} char budget; read full file via read_file]"
    )
}

pub fn handle_session_start() {
    let raw = read_stdin_safe(350);
    let payload: Value = serde_json::from_str(raw.trim()).unwrap_or_else(|_| json!({}));

    let mut sections = Vec::new();
    let mut warnings = Vec::new();

    let global_dir = global_memory_dir();
    if let Some(global_idx) = read_clean(&global_dir.join("INDEX.md")) {
        let g_trimmed = global_idx.trim();
        if !g_trimmed.is_empty() {
            sections.push(format!(
                "### Global Memory Index ({})\n{g_trimmed}",
                global_dir.display()
            ));
            warnings.extend(quick_health_scan(&global_dir, g_trimmed, "[global]"));
        }
    }

    let mut candidate_roots: Vec<PathBuf> = Vec::new();
    if let Some(arr) = payload.get("workspacePaths").and_then(|v| v.as_array()) {
        for v in arr {
            if let Some(s) = v.as_str() {
                if !s.trim().is_empty() {
                    candidate_roots.push(PathBuf::from(s));
                }
            }
        }
    }
    if let Some(cwd) = payload.get("cwd").and_then(|v| v.as_str()) {
        if !cwd.trim().is_empty() {
            candidate_roots.push(PathBuf::from(cwd));
        }
    }

    let mut seen_mem_dirs: HashSet<String> = HashSet::new();
    for root in candidate_roots {
        let Some(mem_dir) = find_project_memory_dir(&root, true) else {
            continue;
        };
        let key = mem_dir.to_string_lossy().to_lowercase();
        if !seen_mem_dirs.insert(key) {
            continue;
        }
        let proj_name = mem_dir
            .parent()
            .and_then(|p| p.parent())
            .and_then(|p| p.file_name())
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "workspace".into());

        if let Some(proj_idx) = read_clean(&mem_dir.join("INDEX.md")) {
            let p_trimmed = proj_idx.trim();
            if !p_trimmed.is_empty() {
                sections.push(format!(
                    "### Project Memory Index: {proj_name} ({})\n{p_trimmed}",
                    mem_dir.display()
                ));
                warnings.extend(quick_health_scan(
                    &mem_dir,
                    p_trimmed,
                    &format!("[{proj_name}]"),
                ));
            }
        }

        if let Some(active_raw) = read_clean(&mem_dir.join("ACTIVE.md")) {
            if let Some(block) = format_active_handoff(&active_raw, &proj_name) {
                sections.push(block);
            }
        }

        if let Some(local_idx) = read_clean(&mem_dir.join("local").join("INDEX.md")) {
            let l_trimmed = local_idx.trim();
            if !l_trimmed.is_empty() {
                sections.push(format!("### Private Local Memory ({proj_name})\n{l_trimmed}"));
            }
        }
    }

    if sections.is_empty() {
        print!("{{}}");
        return;
    }

    if !warnings.is_empty() {
        let top_warn: Vec<String> = warnings.into_iter().take(4).collect();
        sections.push(format!("[Memory Health] {}", top_warn.join(" | ")));
    }

    let header = "[agy-mem — Auto-Loaded via SessionStart. Open only the specific topic file(s) needed via read_file or search via agy-mem.]\n\n";
    let body = truncate_chars(&format!("{header}{}", sections.join("\n\n")), MAX_INJECT_CHARS);

    let out = json!({
        "injectSteps": [
            {
                "systemMessage": {
                    "systemMessage": body
                }
            }
        ]
    });
    print!("{out}");
}

fn extract_memory_writes(payload: &Value) -> Vec<(String, String)> {
    let Some(tool_call) = payload.get("toolCall").and_then(|v| v.as_object()) else {
        return Vec::new();
    };
    let cwd = payload.get("cwd").and_then(|v| v.as_str()).unwrap_or("");
    let name = tool_call
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_lowercase();
    let Some(args) = tool_call.get("args").and_then(|v| v.as_object()) else {
        return Vec::new();
    };

    let mut targets = Vec::new();

    // 1. Standard built-in write/edit tools
    let direct_path = args
        .get("Path")
        .or_else(|| args.get("path"))
        .or_else(|| args.get("TargetFile"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if !direct_path.is_empty() && is_memory_path(direct_path, cwd) {
        let mut texts = Vec::new();
        for key in ["Content", "CodeContent", "Replacement", "ReplacementContent"] {
            if let Some(s) = args.get(key).and_then(|v| v.as_str()) {
                texts.push(s.to_string());
            }
        }
        if let Some(edits) = args.get("Edits").and_then(|v| v.as_array()) {
            for e in edits {
                if let Some(s) = e.get("Replacement").and_then(|v| v.as_str()) {
                    texts.push(s.to_string());
                }
            }
        }
        if let Some(chunks) = args.get("ReplacementChunks").and_then(|v| v.as_array()) {
            for c in chunks {
                if let Some(s) = c.get("ReplacementContent").and_then(|v| v.as_str()) {
                    texts.push(s.to_string());
                }
            }
        }
        targets.push((direct_path.to_string(), texts.join("\n")));
    }

    // 2. Batched apply_edits (lazy via call_mcp_tool or eager)
    let is_apply_edits = name.contains("apply_edits")
        || (name == "call_mcp_tool"
            && args
                .get("ToolName")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .eq_ignore_ascii_case("apply_edits"));

    if is_apply_edits {
        let mcp_args = if name == "call_mcp_tool" {
            args.get("Arguments").and_then(|v| v.as_object())
        } else {
            Some(args)
        };
        if let Some(ma) = mcp_args {
            let eff_cwd = ma
                .get("cwd")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .unwrap_or(cwd);
            let parsed_edits: Option<Vec<Value>> = match ma.get("edits") {
                Some(Value::Array(arr)) => Some(arr.clone()),
                Some(Value::String(s)) => serde_json::from_str::<Vec<Value>>(s).ok(),
                _ => None,
            };
            if let Some(edits) = parsed_edits {
                for ed in edits {
                    let ed_path = ed.get("path").and_then(|v| v.as_str()).unwrap_or("");
                    if !is_memory_path(ed_path, eff_cwd) {
                        continue;
                    }
                    let mut texts = Vec::new();
                    if let Some(c) = ed.get("create").and_then(|v| v.as_str()) {
                        texts.push(c.to_string());
                    }
                    if let Some(hunks) = ed.get("hunks").and_then(|v| v.as_array()) {
                        for h in hunks {
                            if let Some(r) = h.get("replacement").and_then(|v| v.as_str()) {
                                texts.push(r.to_string());
                            }
                        }
                    }
                    targets.push((ed_path.to_string(), texts.join("\n")));
                }
            }
        }
    }

    targets
}

pub fn handle_secret_guard() {
    let raw = read_stdin_safe(350);
    if raw.trim().is_empty() {
        print!("{{}}");
        return;
    }
    let Ok(payload) = serde_json::from_str::<Value>(raw.trim()) else {
        print!("{{}}");
        return;
    };

    let targets = extract_memory_writes(&payload);
    if targets.is_empty() {
        print!("{{}}");
        return;
    }

    for (target_path, text) in targets {
        let hits = detect_secrets(&text);
        if !hits.is_empty() {
            let mut uniq: Vec<&str> = Vec::new();
            for h in hits {
                if !uniq.contains(&h.label) {
                    uniq.push(h.label);
                }
            }
            let out = json!({
                "decision": "deny",
                "reason": format!(
                    "Blocked potential secret ({}) from being written to memory file: {target_path}. Never store credentials, API keys, JWTs, or private keys in memory.",
                    uniq.join(", ")
                )
            });
            print!("{out}");
            return;
        }
    }

    print!("{{}}");
}
