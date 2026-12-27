use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub fn home_dir() -> PathBuf {
    #[cfg(windows)]
    {
        if let Ok(p) = env::var("USERPROFILE") {
            if !p.trim().is_empty() {
                return PathBuf::from(p);
            }
        }
        if let (Ok(d), Ok(p)) = (env::var("HOMEDRIVE"), env::var("HOMEPATH")) {
            let combined = format!("{d}{p}");
            if !combined.trim().is_empty() {
                return PathBuf::from(combined);
            }
        }
    }
    if let Ok(h) = env::var("HOME") {
        if !h.trim().is_empty() {
            return PathBuf::from(h);
        }
    }
    env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

pub fn gemini_home() -> PathBuf {
    if let Ok(v) = env::var("GEMINI_HOME") {
        let trimmed = v.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    home_dir().join(".gemini")
}

pub fn global_memory_dir() -> PathBuf {
    if let Ok(v) = env::var("ANTIGRAVITY_MEMORY_HOME") {
        let trimmed = v.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    gemini_home().join("memory")
}

pub fn plugin_install_dir() -> PathBuf {
    gemini_home().join("config").join("plugins").join("agy-mem")
}

pub fn normalize_slashes_lower(p: &str) -> String {
    p.replace('\\', "/").to_lowercase()
}

pub fn estimate_tokens(chars: usize) -> usize {
    chars.div_ceil(4)
}

pub fn read_clean(path: &Path) -> Option<String> {
    let raw = fs::read_to_string(path).ok()?;
    let stripped = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
    Some(stripped.replace("\r\n", "\n"))
}

pub fn find_project_memory_dir(start: &Path, require_index: bool) -> Option<PathBuf> {
    let mut cur = fs::canonicalize(start).unwrap_or_else(|_| start.to_path_buf());
    let home_lower = home_dir().to_string_lossy().to_lowercase();
    for _ in 0..6 {
        let cand = cur.join(".agents").join("memory");
        let ok = if require_index {
            cand.join("INDEX.md").is_file()
        } else {
            cand.is_dir()
        };
        if ok {
            return Some(cand);
        }
        if cur.join(".git").exists() {
            return None;
        }
        let parent = cur.parent()?.to_path_buf();
        if parent == cur || parent.to_string_lossy().to_lowercase() == home_lower {
            break;
        }
        cur = parent;
    }
    None
}

#[derive(Debug, Clone)]
pub struct MemoryFile {
    pub scope: String,
    pub rel_name: String,
    pub full_path: PathBuf,
}

fn push_subdir_md(dir: &Path, sub: &str, scope_label: &str, out: &mut Vec<MemoryFile>) {
    let sub_dir = dir.join(sub);
    let Ok(entries) = fs::read_dir(&sub_dir) else {
        return;
    };
    let mut names: Vec<_> = entries.flatten().collect();
    names.sort_by_key(|e| e.file_name());
    for ent in names {
        let full = ent.path();
        let name = ent.file_name().to_string_lossy().to_string();
        if full.is_file() && name.ends_with(".md") {
            out.push(MemoryFile {
                scope: format!("{scope_label}:{sub}"),
                rel_name: format!("{sub}/{name}"),
                full_path: full,
            });
        }
    }
}

pub fn list_md_files(dir: &Path, scope_label: &str) -> Vec<MemoryFile> {
    list_md_files_with_archive(dir, scope_label, false)
}

pub fn list_md_files_with_archive(
    dir: &Path,
    scope_label: &str,
    include_archive: bool,
) -> Vec<MemoryFile> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return out;
    };
    let mut names: Vec<_> = entries.flatten().collect();
    names.sort_by_key(|e| e.file_name());
    for ent in names {
        let full = ent.path();
        let name = ent.file_name().to_string_lossy().to_string();
        if full.is_file() && name.ends_with(".md") {
            out.push(MemoryFile {
                scope: scope_label.to_string(),
                rel_name: name,
                full_path: full,
            });
        } else if full.is_dir() && name == "local" {
            push_subdir_md(dir, "local", scope_label, &mut out);
        } else if include_archive && full.is_dir() && name == "archive" {
            push_subdir_md(dir, "archive", scope_label, &mut out);
        }
    }
    out
}

/// Resolves a memory file by explicit path or short filename across project & global stores.
pub fn resolve_memory_file(file_arg: &str, workspace: &Path) -> Option<MemoryFile> {
    let trimmed = file_arg.trim();
    if trimmed.is_empty() {
        return None;
    }

    let direct = PathBuf::from(trimmed);
    if direct.is_file() {
        let rel = direct
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| trimmed.to_string());
        let norm = normalize_slashes_lower(&direct.to_string_lossy());
        let scope = if norm.contains("/.gemini/memory/") {
            "global"
        } else {
            "project"
        };
        return Some(MemoryFile {
            scope: scope.to_string(),
            rel_name: rel,
            full_path: direct,
        });
    }

    let mut candidates = vec![trimmed.to_string()];
    if !trimmed.to_lowercase().ends_with(".md") {
        candidates.push(format!("{trimmed}.md"));
    }

    let try_dir = |dir: &Path, scope: &str| -> Option<MemoryFile> {
        for cand in &candidates {
            let direct_fp = dir.join(cand);
            if direct_fp.is_file() {
                return Some(MemoryFile {
                    scope: scope.to_string(),
                    rel_name: cand.replace('\\', "/"),
                    full_path: direct_fp,
                });
            }
            for sub in ["local", "archive"] {
                let sub_fp = dir.join(sub).join(cand);
                if sub_fp.is_file() {
                    return Some(MemoryFile {
                        scope: format!("{scope}:{sub}"),
                        rel_name: format!("{sub}/{cand}"),
                        full_path: sub_fp,
                    });
                }
            }
        }
        None
    };

    if let Some(proj_dir) = find_project_memory_dir(workspace, false) {
        if let Some(mf) = try_dir(&proj_dir, "project") {
            return Some(mf);
        }
    }
    try_dir(&global_memory_dir(), "global")
}

/// Extracts cross-topic targets from an optional `Links: file-a.md, file-b.md` header in the first 15 lines.
pub fn extract_links_header(content: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in content.lines().take(15) {
        let trimmed = line
            .trim()
            .trim_start_matches(['>', '-', '*', '_'])
            .trim();
        let low = trimmed.to_lowercase();
        if !low.starts_with("links:") {
            continue;
        }
        let rest = &trimmed["links:".len()..];
        for raw_item in rest.split([',', ';']) {
            let item = raw_item
                .trim()
                .trim_matches(|c| matches!(c, '`' | '_' | '*' | ' ' | '\t'));
            if item.is_empty() {
                continue;
            }
            let target = if let (Some(lp), Some(rp)) = (item.find("]("), item.rfind(')')) {
                if rp > lp + 2 {
                    &item[lp + 2..rp]
                } else {
                    item
                }
            } else {
                item
            };
            let clean = target.trim().trim_matches(|c| matches!(c, '`' | '"' | '\''));
            if !clean.is_empty()
                && clean.to_lowercase().ends_with(".md")
                && !out
                    .iter()
                    .any(|existing: &String| existing.eq_ignore_ascii_case(clean))
            {
                out.push(clean.to_string());
            }
        }
    }
    out
}

/// Zero-regex UTF-8-safe scan for the first valid `20YY-MM-DD` ISO date in `text`.
pub fn extract_iso_date(text: &str) -> Option<&str> {
    let bytes = text.as_bytes();
    if bytes.len() < 10 {
        return None;
    }
    for i in 0..=bytes.len() - 10 {
        if bytes[i] == b'2'
            && bytes[i + 1] == b'0'
            && bytes[i + 2].is_ascii_digit()
            && bytes[i + 3].is_ascii_digit()
            && bytes[i + 4] == b'-'
            && bytes[i + 5].is_ascii_digit()
            && bytes[i + 6].is_ascii_digit()
            && bytes[i + 7] == b'-'
            && bytes[i + 8].is_ascii_digit()
            && bytes[i + 9].is_ascii_digit()
        {
            if !text.is_char_boundary(i) || !text.is_char_boundary(i + 10) {
                continue;
            }
            let slice = &text[i..i + 10];
            let m: u32 = slice[5..7].parse().ok()?;
            let d: u32 = slice[8..10].parse().ok()?;
            if (1..=12).contains(&m) && (1..=31).contains(&d) {
                return Some(slice);
            }
        }
    }
    None
}

/// Returns current UTC date formatted as YYYY-MM-DD using civil-from-days (zero chrono dep).
pub fn today_iso() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = (secs / 86_400) as i64;
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}")
}

pub fn days_since_iso(text: &str) -> Option<i64> {
    let slice = extract_iso_date(text)?;
    let y: i64 = slice[0..4].parse().ok()?;
    let m: u32 = slice[5..7].parse().ok()?;
    let d: u32 = slice[8..10].parse().ok()?;
    let target_days = days_from_civil(y, m, d);
    let now_days = (SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|dur| dur.as_secs())
        .unwrap_or(0)
        / 86_400) as i64;
    Some(now_days - target_days)
}

/// Parses duration strings like `90d`, `30`, `4w`, `3m`, `1y` into days.
pub fn parse_duration_days(spec: &str) -> Option<i64> {
    let s = spec.trim().to_lowercase();
    if s.is_empty() {
        return None;
    }
    if let Some(num) = s.strip_suffix('d') {
        return num.trim().parse::<i64>().ok().filter(|&n| n >= 0);
    }
    if let Some(num) = s.strip_suffix('w') {
        return num.trim().parse::<i64>().ok().filter(|&n| n >= 0).map(|n| n * 7);
    }
    if let Some(num) = s.strip_suffix('m') {
        return num.trim().parse::<i64>().ok().filter(|&n| n >= 0).map(|n| n * 30);
    }
    if let Some(num) = s.strip_suffix('y') {
        return num.trim().parse::<i64>().ok().filter(|&n| n >= 0).map(|n| n * 365);
    }
    s.parse::<i64>().ok().filter(|&n| n >= 0)
}

// Howard Hinnant's civil calendar algorithms (public domain).
fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let m = m as u64;
    let d = d as u64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + (doe as i64) - 719_468
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y, m as u32, d as u32)
}
