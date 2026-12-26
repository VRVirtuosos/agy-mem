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

pub fn list_md_files(dir: &Path, scope_label: &str) -> Vec<MemoryFile> {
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
            if let Ok(local_entries) = fs::read_dir(&full) {
                let mut lnames: Vec<_> = local_entries.flatten().collect();
                lnames.sort_by_key(|e| e.file_name());
                for lent in lnames {
                    let lfull = lent.path();
                    let lname = lent.file_name().to_string_lossy().to_string();
                    if lfull.is_file() && lname.ends_with(".md") {
                        out.push(MemoryFile {
                            scope: format!("{scope_label}:local"),
                            rel_name: format!("local/{lname}"),
                            full_path: lfull,
                        });
                    }
                }
            }
        }
    }
    out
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
    let bytes = text.as_bytes();
    if bytes.len() < 10 {
        return None;
    }
    for i in 0..=bytes.len() - 10 {
        if bytes[i] == b'2'
            && bytes[i + 1] == b'0'
            && bytes[i + 4] == b'-'
            && bytes[i + 7] == b'-'
        {
            let slice = &text[i..i + 10];
            let y: i64 = slice[0..4].parse().ok()?;
            let m: u32 = slice[5..7].parse().ok()?;
            let d: u32 = slice[8..10].parse().ok()?;
            if (1..=12).contains(&m) && (1..=31).contains(&d) {
                let target_days = days_from_civil(y, m, d);
                let now_days = (SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|dur| dur.as_secs())
                    .unwrap_or(0)
                    / 86_400) as i64;
                return Some(now_days - target_days);
            }
        }
    }
    None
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
