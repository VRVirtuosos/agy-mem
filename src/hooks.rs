use crate::check::LIMIT_TOPIC;
use crate::config::Config;
use crate::paths::{
    days_since_iso, display_path, extract_iso_date, extract_verified_date, find_project_memory_dir,
    global_memory_dir, parse_frontmatter, read_clean,
};
use crate::secrets::{detect_secrets, is_memory_path};
use crate::stats::{record_event, StatEvent};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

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

/// Zero-regex check for `Status: IDLE` (or YAML frontmatter `status: idle`) in ACTIVE.md.
pub fn is_active_idle(text: &str) -> bool {
    let fm = parse_frontmatter(text);
    if let Some(st) = fm.status {
        let tok = st
            .trim()
            .to_ascii_lowercase()
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-')
            .next()
            .unwrap_or("")
            .to_string();
        if !tok.is_empty() {
            return tok == "idle";
        }
    }
    for line in text.lines().skip(fm.body_start_idx).take(12) {
        let trimmed = line.trim();
        let low = trimmed.to_lowercase();
        if let Some(rest) = low.strip_prefix("status:") {
            let status_tok = rest
                .trim()
                .split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-')
                .next()
                .unwrap_or("");
            if status_tok == "idle" {
                return true;
            }
        }
    }
    false
}

/// Zero-regex scan for `Updated: YYYY-MM-DD` (or frontmatter `updated:`) in ACTIVE.md.
fn extract_active_updated(text: &str) -> Option<&str> {
    let fm = parse_frontmatter(text);
    if let Some(dt) = fm.updated {
        return Some(dt);
    }
    for line in text.lines().skip(fm.body_start_idx).take(12) {
        let trimmed = line.trim();
        let low = trimmed.to_lowercase();
        if let Some(rest) = low.strip_prefix("updated:") {
            let offset = trimmed.len() - rest.len();
            if let Some(dt) = extract_iso_date(&trimmed[offset..]) {
                return Some(dt);
            }
        }
    }
    None
}

fn is_regular_non_symlink_file(p: &Path) -> bool {
    fs::symlink_metadata(p)
        .map(|m| m.file_type().is_file())
        .unwrap_or(false)
}

fn quick_health_scan(
    mem_dir: &Path,
    index_content: &str,
    prefix: &str,
    stale_topic_days: i64,
) -> Vec<String> {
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
        if let Some(dt) = extract_verified_date(&content) {
            if let Some(age) = days_since_iso(dt) {
                if age > stale_topic_days {
                    warnings.push(format!("{prefix} {name} stale ({age}d old)"));
                }
            }
        }
    }
    warnings
}

fn extract_md_target(cell: &str) -> String {
    let t = cell.trim().trim_matches('`');
    if let (Some(lb), Some(rb)) = (t.find("]("), t.rfind(')')) {
        if rb > lb + 2 {
            let target = t[lb + 2..rb].trim();
            if !target.is_empty() {
                return target.to_string();
            }
        }
    }
    t.to_string()
}

fn is_separator_cell(cell: &str) -> bool {
    let t = cell.trim();
    !t.is_empty() && t.chars().all(|c| matches!(c, '-' | ':' | ' '))
}

/// Compresses any Markdown INDEX.md (4-col table, 3-col table, 2-col table, bullet list, or raw prose)
/// into ultra-dense 1-line entries while preserving static YYYY-MM-DD dates for prompt-cache stability.
pub fn compress_index_md(content: &str) -> Vec<String> {
    let mut table_rows = Vec::new();
    let mut seen_header = false;

    for line in content.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with('|') {
            continue;
        }
        let inner = trimmed.trim_matches('|');
        let cells: Vec<&str> = inner.split('|').map(str::trim).collect();
        if cells.len() < 2 {
            continue;
        }
        if cells.iter().all(|c| is_separator_cell(c)) {
            seen_header = true;
            continue;
        }
        let first_low = cells[0].to_lowercase();
        if !seen_header
            && (first_low.contains("topic")
                || first_low.contains("file")
                || first_low == "name"
                || first_low == "doc")
        {
            continue;
        }
        let file_name = extract_md_target(cells[0]);
        if file_name.is_empty() {
            continue;
        }
        let formatted = match cells.len() {
            2 => {
                if cells[1].is_empty() {
                    file_name
                } else {
                    format!("{file_name} | {}", cells[1])
                }
            }
            3 => {
                if let Some(dt) = extract_iso_date(cells[2]) {
                    format!("{file_name} | {} ({dt})", cells[1])
                } else {
                    format!("{file_name} | {} | {}", cells[1], cells[2])
                }
            }
            _ => {
                let kw = cells[1];
                let desc = cells[2];
                let dt = extract_iso_date(cells[3]);
                let mut parts = vec![file_name];
                if !kw.is_empty() {
                    parts.push(kw.to_string());
                }
                if !desc.is_empty() {
                    parts.push(desc.to_string());
                }
                let joined = parts.join(" | ");
                if let Some(d) = dt {
                    format!("{joined} ({d})")
                } else {
                    joined
                }
            }
        };
        table_rows.push(formatted);
    }

    if !table_rows.is_empty() {
        return table_rows;
    }

    // Fallback 1: bullet list (`- [file.md](file.md) — summary`)
    let mut bullets = Vec::new();
    for line in content.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")) {
            let clean = rest.trim();
            if !clean.is_empty() {
                bullets.push(clean.to_string());
            }
        }
    }
    if !bullets.is_empty() {
        return bullets;
    }

    // Fallback 2: raw non-heading lines
    content
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(String::from)
        .collect()
}

fn format_active_markdown(active_text: &str, proj_name: &str, stale_active_days: i64) -> Option<String> {
    let trimmed = active_text.trim();
    if trimmed.is_empty() || is_active_idle(trimmed) {
        return None;
    }
    let fm = parse_frontmatter(trimmed);
    let stale_tag = extract_active_updated(trimmed)
        .and_then(days_since_iso)
        .filter(|&age| age > stale_active_days)
        .map(|age| format!(" [STALE HAND-OFF: {age}d old — confirm with user before resuming]"))
        .unwrap_or_default();
    let clipped: String = trimmed
        .lines()
        .skip(fm.body_start_idx)
        .take(40)
        .collect::<Vec<_>>()
        .join("\n");
    Some(format!("### Active Hand-Off ({proj_name}){stale_tag}\n{clipped}"))
}

fn format_active_compact(active_text: &str, proj_name: &str, stale_active_days: i64) -> Option<String> {
    let trimmed = active_text.trim();
    if trimmed.is_empty() || is_active_idle(trimmed) {
        return None;
    }
    let fm = parse_frontmatter(trimmed);
    let updated = extract_active_updated(trimmed);
    let stale_tag = updated
        .and_then(days_since_iso)
        .filter(|&age| age > stale_active_days)
        .map(|age| format!(" [STALE HAND-OFF: {age}d old — confirm before resuming]"))
        .unwrap_or_default();

    let mut goal: Option<String> = None;
    let mut next_items: Vec<String> = Vec::new();
    let mut blockers: Option<String> = None;
    let mut fallback_lines: Vec<String> = Vec::new();
    let mut cur_section = "";

    for line in trimmed.lines().skip(fm.body_start_idx) {
        let t = line.trim();
        if t.is_empty() || t.starts_with("# ") {
            continue;
        }
        let low = t.to_lowercase();
        if low.starts_with("status:") || low.starts_with("updated:") {
            continue;
        }
        if low.starts_with("## ") {
            if low.contains("goal") {
                cur_section = "goal";
            } else if low.contains("next") {
                cur_section = "next";
            } else if low.contains("blocker") {
                cur_section = "blockers";
            } else {
                cur_section = "";
            }
            continue;
        }
        let clean = t
            .trim_start_matches(['-', '*', ' '])
            .trim()
            .to_string();
        if clean.is_empty() {
            continue;
        }
        if let Some(rest) = low.strip_prefix("goal:") {
            let off = clean.len().saturating_sub(rest.len());
            let val = clean[off..].trim();
            if !val.is_empty() {
                goal = Some(val.to_string());
                continue;
            }
        }
        if let Some(rest) = low.strip_prefix("blockers:") {
            let off = clean.len().saturating_sub(rest.len());
            let val = clean[off..].trim();
            if !val.is_empty() {
                blockers = Some(val.to_string());
                continue;
            }
        }
        match cur_section {
            "goal" if goal.is_none() => goal = Some(clean),
            "next" if next_items.len() < 3 => next_items.push(clean),
            "blockers" if blockers.is_none() => blockers = Some(clean),
            _ if fallback_lines.len() < 3 => fallback_lines.push(clean),
            _ => {}
        }
    }

    let mut parts = Vec::new();
    if let Some(g) = goal {
        parts.push(format!("Goal: {g}"));
    }
    if !next_items.is_empty() {
        parts.push(format!("Next: {}", next_items.join("; ")));
    }
    if let Some(b) = blockers {
        if !b.eq_ignore_ascii_case("none") {
            parts.push(format!("Blockers: {b}"));
        }
    }
    if parts.is_empty() {
        parts.push(fallback_lines.join(" | "));
    }

    let date_part = updated.map(|d| format!(", {d}")).unwrap_or_default();
    Some(format!(
        "ACTIVE({proj_name}{date_part}){stale_tag}: {}",
        parts.join(" | ")
    ))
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

/// Renders the exact SessionStart systemMessage string.
/// Shared by `handle_session_start()` and `savings.rs` so token-savings reports are byte-accurate.
pub fn build_session_start_message(
    workspace_roots: &[PathBuf],
    format_override: Option<&str>,
) -> Option<String> {
    let cfg = Config::load();
    let format = format_override.unwrap_or(cfg.inject_format.as_str());
    let compact = format != "markdown";

    let mut sections = Vec::new();
    let mut warnings = Vec::new();

    let global_dir = global_memory_dir();
    if let Some(global_idx) = read_clean(&global_dir.join("INDEX.md")) {
        let g_trimmed = global_idx.trim();
        if !g_trimmed.is_empty() {
            if compact {
                let rows = compress_index_md(g_trimmed);
                sections.push(format!(
                    "G({}):\n{}",
                    global_dir.display(),
                    rows.join("\n")
                ));
            } else {
                sections.push(format!(
                    "### Global Memory Index ({})\n{g_trimmed}",
                    global_dir.display()
                ));
            }
            warnings.extend(quick_health_scan(
                &global_dir,
                g_trimmed,
                "[global]",
                cfg.stale_topic_days,
            ));
        }
    }

    let mut seen_mem_dirs: HashSet<String> = HashSet::new();
    let mut seen_ctx_roots: HashSet<String> = HashSet::new();
    for root in workspace_roots {
        let has_root_ctx = is_regular_non_symlink_file(&root.join("CONTEXT.md"));
        let Some(mem_dir) = find_project_memory_dir(root, true) else {
            if has_root_ctx {
                let rkey = root.to_string_lossy().to_lowercase();
                if seen_ctx_roots.insert(rkey) {
                    let pname = root
                        .file_name()
                        .map(|s| s.to_string_lossy().to_string())
                        .unwrap_or_else(|| "workspace".into());
                    sections.push(format!("Ctx({pname}): CONTEXT.md"));
                }
            }
            continue;
        };
        let key = mem_dir.to_string_lossy().to_lowercase();
        if !seen_mem_dirs.insert(key) {
            continue;
        }
        let proj_root = mem_dir.parent().and_then(|p| p.parent());
        let proj_has_ctx = has_root_ctx
            || proj_root.is_some_and(|pr| is_regular_non_symlink_file(&pr.join("CONTEXT.md")));
        let proj_name = proj_root
            .and_then(|p| p.file_name())
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "workspace".into());

        if let Some(proj_idx) = read_clean(&mem_dir.join("INDEX.md")) {
            let p_trimmed = proj_idx.trim();
            if !p_trimmed.is_empty() {
                let ctx_suffix = if proj_has_ctx {
                    " | ctx:CONTEXT.md"
                } else {
                    ""
                };
                if compact {
                    let rows = compress_index_md(p_trimmed);
                    sections.push(format!(
                        "P:{proj_name}({}){ctx_suffix}:\n{}",
                        display_path(&mem_dir),
                        rows.join("\n")
                    ));
                } else {
                    sections.push(format!(
                        "### Project Memory Index: {proj_name} ({}){ctx_suffix}\n{p_trimmed}",
                        display_path(&mem_dir)
                    ));
                }
                warnings.extend(quick_health_scan(
                    &mem_dir,
                    p_trimmed,
                    &format!("[{proj_name}]"),
                    cfg.stale_topic_days,
                ));
            }
        }

        if cfg.inject_active {
            if let Some(active_raw) = read_clean(&mem_dir.join("ACTIVE.md")) {
                let active_block = if compact {
                    format_active_compact(&active_raw, &proj_name, cfg.stale_active_days)
                } else {
                    format_active_markdown(&active_raw, &proj_name, cfg.stale_active_days)
                };
                if let Some(block) = active_block {
                    sections.push(block);
                }
            }
        }

        if let Some(local_idx) = read_clean(&mem_dir.join("local").join("INDEX.md")) {
            let l_trimmed = local_idx.trim();
            if !l_trimmed.is_empty() {
                if compact {
                    let rows = compress_index_md(l_trimmed);
                    sections.push(format!("L:{proj_name}:\n{}", rows.join("\n")));
                } else {
                    sections.push(format!("### Private Local Memory ({proj_name})\n{l_trimmed}"));
                }
            }
        }
    }

    if sections.is_empty() {
        return None;
    }

    if !warnings.is_empty() {
        let top_warn: Vec<String> = warnings.into_iter().take(4).collect();
        if compact {
            sections.push(format!("WARN: {}", top_warn.join(" | ")));
        } else {
            sections.push(format!("[Memory Health] {}", top_warn.join(" | ")));
        }
    }

    let body = if compact {
        let header = "[agy-mem] Open needed topic via read_file or `agy-mem outline|read --section|search|context`.\n";
        format!("{header}{}", sections.join("\n\n"))
    } else {
        let header = "[agy-mem — Auto-Loaded via SessionStart. Open only the specific topic file(s) needed via read_file or search via agy-mem.]\n\n";
        format!("{header}{}", sections.join("\n\n"))
    };

    Some(truncate_chars(&body, cfg.max_inject_chars))
}

pub fn handle_session_start() {
    let raw = read_stdin_safe(350);
    let payload: Value = serde_json::from_str(raw.trim()).unwrap_or_else(|_| json!({}));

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

    let Some(body) = build_session_start_message(&candidate_roots, None) else {
        print!("{{}}");
        return;
    };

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
                            for key in ["replacement", "new", "replace"] {
                                if let Some(r) = h.get(key).and_then(|v| v.as_str()) {
                                    texts.push(r.to_string());
                                }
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
            record_event(&StatEvent::secret_blocked("secret-guard"));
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
