use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const SPILL_TTL_SECS: u64 = 24 * 60 * 60;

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

pub fn cache_dir() -> PathBuf {
    gemini_home().join("cache").join("agy-mem")
}

pub fn spills_dir() -> PathBuf {
    cache_dir().join("spills")
}

pub fn rollback_dir() -> PathBuf {
    cache_dir().join("rollback")
}

pub fn stats_log_path() -> PathBuf {
    cache_dir().join("stats.jsonl")
}

pub fn stats_base_path() -> PathBuf {
    cache_dir().join("stats-base.json")
}

pub fn normalize_slashes_lower(p: &str) -> String {
    p.replace('\\', "/").to_lowercase()
}

pub fn strip_win_verbatim(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        p.to_path_buf()
    }
}

pub fn display_path(p: &Path) -> String {
    strip_win_verbatim(p).to_string_lossy().to_string()
}

pub fn deserialize_opt_string_or_vec<'de, D>(
    deserializer: D,
) -> Result<Option<Vec<String>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    use serde::Deserialize;
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum OneOrMany {
        One(String),
        Many(Vec<String>),
    }
    let opt = Option::<OneOrMany>::deserialize(deserializer)?;
    Ok(opt.map(|v| match v {
        OneOrMany::One(s) => vec![s],
        OneOrMany::Many(arr) => arr,
    }))
}

pub fn normalize_path_key(p: &Path) -> String {
    let clean = strip_win_verbatim(p).to_string_lossy().replace('\\', "/");
    let trimmed = clean.trim_end_matches('/');
    if cfg!(windows) {
        trimmed.to_lowercase()
    } else {
        trimmed.to_string()
    }
}

pub fn canonicalize_nearest(p: &Path) -> PathBuf {
    use std::path::Component;
    let mut resolved = PathBuf::new();
    let mut all_existed = true;
    for comp in p.components() {
        match comp {
            Component::Prefix(pre) => resolved.push(pre.as_os_str()),
            Component::RootDir => resolved.push(comp.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                resolved.pop();
            }
            Component::Normal(nm) => {
                resolved.push(nm);
                if all_existed {
                    if resolved.exists() {
                        if let Ok(c) = fs::canonicalize(&resolved) {
                            resolved = strip_win_verbatim(&c);
                        }
                    } else {
                        all_existed = false;
                    }
                }
            }
        }
    }
    strip_win_verbatim(&resolved)
}

pub fn path_is_inside(child: &Path, parent: &Path) -> bool {
    let c = normalize_path_key(child);
    let p = normalize_path_key(parent);
    if c == p {
        return true;
    }
    c.starts_with(&format!("{p}/"))
}

pub fn estimate_tokens(chars: usize) -> usize {
    chars.div_ceil(4)
}

pub fn unix_now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn read_clean(path: &Path) -> Option<String> {
    let raw = fs::read_to_string(path).ok()?;
    let stripped = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
    Some(stripped.replace("\r\n", "\n"))
}

/// Race-free atomic write using nanosecond-suffixed temp filenames (safe under concurrent subagents).
pub fn atomic_write_str(path: &Path, content: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed creating {}: {e}", parent.display()))?;
    }
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let fname = path
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "memory".into());
    let tmp = path.with_file_name(format!(".{fname}.{nanos}.tmp"));
    if fs::write(&tmp, content).is_ok() {
        if fs::rename(&tmp, path).is_ok() {
            return Ok(());
        }
        let _ = fs::remove_file(&tmp);
    }
    fs::write(path, content).map_err(|e| format!("Failed writing {}: {e}", path.display()))
}

pub fn write_spill(tool_name: &str, full_text: &str) -> Option<PathBuf> {
    let dir = spills_dir();
    fs::create_dir_all(&dir).ok()?;
    let now = unix_now_secs();
    if let Ok(entries) = fs::read_dir(&dir) {
        for ent in entries.flatten() {
            let p = ent.path();
            if !p.is_file() {
                continue;
            }
            if let Ok(meta) = ent.metadata() {
                if let Ok(modified) = meta.modified() {
                    if let Ok(age) = SystemTime::now().duration_since(modified) {
                        if age.as_secs() > SPILL_TTL_SECS {
                            let _ = fs::remove_file(&p);
                        }
                    }
                }
            }
        }
    }
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    let safe_tool: String = tool_name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let path = dir.join(format!("{safe_tool}-{now}-{nanos}.txt"));
    fs::write(&path, full_text).ok()?;
    Some(path)
}

pub fn enforce_inline_cap(
    tool_name: &str,
    full_text: &str,
    max_bytes: usize,
    enable_spill: bool,
) -> (String, usize) {
    if full_text.len() <= max_bytes {
        return (full_text.to_string(), 0);
    }
    let spill_note = if enable_spill {
        match write_spill(tool_name, full_text) {
            Some(p) => format!(
                "\n... [truncated to <= {max_bytes}B; full output ({} B) saved: {} — inspect specific lines via read_file]",
                full_text.len(),
                p.display()
            ),
            None => format!("\n... [truncated to <= {max_bytes}B from {} B]", full_text.len()),
        }
    } else {
        format!("\n... [truncated to <= {max_bytes}B from {} B]", full_text.len())
    };

    let budget = max_bytes.saturating_sub(spill_note.len() + 8);
    let mut cut = budget.min(full_text.len());
    while cut > 0 && !full_text.is_char_boundary(cut) {
        cut -= 1;
    }
    let slice = &full_text[..cut];
    let safe_slice = match slice.rfind('\n') {
        Some(nl) if nl > budget / 2 => &slice[..nl],
        _ => slice,
    };
    let out = format!("{safe_slice}{spill_note}");
    let saved = full_text.len().saturating_sub(out.len());
    (out, saved)
}

pub fn find_project_memory_dir(start: &Path, require_index: bool) -> Option<PathBuf> {
    let mut cur = strip_win_verbatim(
        &fs::canonicalize(start).unwrap_or_else(|_| start.to_path_buf()),
    );
    let home_key = normalize_path_key(&home_dir());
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
        if parent == cur || normalize_path_key(&parent) == home_key {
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

pub fn resolve_memory_file(file_arg: &str, workspace: &Path) -> Option<MemoryFile> {
    let trimmed = file_arg.trim();
    if trimmed.is_empty() {
        return None;
    }

    let g_dir = global_memory_dir();
    let g_canon = canonicalize_nearest(&g_dir);
    let p_dir_opt = find_project_memory_dir(workspace, false);
    let p_canon_opt = p_dir_opt.as_deref().map(canonicalize_nearest);

    let raw_direct = PathBuf::from(trimmed);
    let direct_candidate = if raw_direct.is_file() {
        Some(raw_direct)
    } else if !raw_direct.is_absolute() {
        let ws_joined = workspace.join(&raw_direct);
        if ws_joined.is_file() {
            Some(ws_joined)
        } else {
            None
        }
    } else {
        None
    };
    if let Some(direct) = direct_candidate {
        let is_md = direct
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("md"))
            .unwrap_or(false);
        if is_md {
            let direct_canon = canonicalize_nearest(&direct);
            let in_global = path_is_inside(&direct_canon, &g_canon);
            let in_project = p_canon_opt
                .as_ref()
                .map(|pc| path_is_inside(&direct_canon, pc))
                .unwrap_or(false);
            if in_global || in_project {
                let (base_scope, base_canon) = if in_global {
                    ("global", &g_canon)
                } else {
                    ("project", p_canon_opt.as_ref().unwrap())
                };
                let rel = direct_canon
                    .strip_prefix(base_canon)
                    .ok()
                    .map(|r| r.to_string_lossy().replace('\\', "/"))
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| {
                        direct_canon
                            .file_name()
                            .map(|s| s.to_string_lossy().to_string())
                            .unwrap_or_else(|| trimmed.to_string())
                    });
                let scope = if rel.starts_with("local/") {
                    format!("{base_scope}:local")
                } else if rel.starts_with("archive/") {
                    format!("{base_scope}:archive")
                } else {
                    base_scope.to_string()
                };
                return Some(MemoryFile {
                    scope,
                    rel_name: rel,
                    full_path: direct_canon,
                });
            }
        }
        return None;
    }

    let mut candidates = vec![trimmed.to_string()];
    if !trimmed.to_lowercase().ends_with(".md") {
        candidates.push(format!("{trimmed}.md"));
    }

    let try_dir = |dir: &Path, dir_canon: &Path, scope: &str| -> Option<MemoryFile> {
        for cand in &candidates {
            let direct_fp = dir.join(cand);
            if direct_fp.is_file() {
                let fp_canon = canonicalize_nearest(&direct_fp);
                if path_is_inside(&fp_canon, dir_canon) {
                    return Some(MemoryFile {
                        scope: scope.to_string(),
                        rel_name: cand.replace('\\', "/"),
                        full_path: fp_canon,
                    });
                }
            }
            for sub in ["local", "archive"] {
                let sub_fp = dir.join(sub).join(cand);
                if sub_fp.is_file() {
                    let fp_canon = canonicalize_nearest(&sub_fp);
                    if path_is_inside(&fp_canon, dir_canon) {
                        return Some(MemoryFile {
                            scope: format!("{scope}:{sub}"),
                            rel_name: format!("{sub}/{cand}"),
                            full_path: fp_canon,
                        });
                    }
                }
            }
        }
        None
    };

    if let (Some(proj_dir), Some(proj_canon)) = (p_dir_opt.as_deref(), p_canon_opt.as_deref()) {
        if let Some(mf) = try_dir(proj_dir, proj_canon, "project") {
            return Some(mf);
        }
    }
    try_dir(&g_dir, &g_canon, "global")
}

#[derive(Debug, Clone, Default)]
pub struct Frontmatter<'a> {
    /// 0-based line index where the Markdown body starts (0 if no valid YAML frontmatter).
    pub body_start_idx: usize,
    pub tags: Vec<String>,
    pub status: Option<&'a str>,
    pub updated: Option<&'a str>,
    pub links: Vec<String>,
}

fn clean_yaml_scalar(raw: &str) -> &str {
    let mut t = raw.trim();
    if t.starts_with('"') && t.ends_with('"') && t.len() >= 2 {
        return t[1..t.len() - 1].trim();
    }
    if t.starts_with('\'') && t.ends_with('\'') && t.len() >= 2 {
        return t[1..t.len() - 1].trim();
    }
    if let Some(pos) = t.find(" #") {
        t = t[..pos].trim();
    }
    t.trim_matches(|c| matches!(c, '"' | '\'' | '`' | ' ' | '\t'))
}

fn push_unique_tag(tags: &mut Vec<String>, raw: &str) {
    if tags.len() >= 20 {
        return;
    }
    let clean = clean_yaml_scalar(raw);
    if clean.len() < 2 || clean.len() > 48 || clean.chars().any(|c| c.is_control()) {
        return;
    }
    let low = clean.to_lowercase();
    if !tags.iter().any(|t| t == &low) {
        tags.push(low);
    }
}

fn push_unique_md_link(links: &mut Vec<String>, raw: &str) {
    let clean = clean_yaml_scalar(raw);
    let target = if let (Some(lp), Some(rp)) = (clean.find("]("), clean.rfind(')')) {
        if rp > lp + 2 {
            clean[lp + 2..rp].trim()
        } else {
            clean
        }
    } else {
        clean
    };
    let clean_t = target
        .split_whitespace()
        .next()
        .unwrap_or("")
        .trim_matches(|c| matches!(c, '<' | '>' | '`' | '"' | '\''));
    let base = clean_t
        .split('#')
        .next()
        .unwrap_or(clean_t)
        .split('?')
        .next()
        .unwrap_or(clean_t);
    if !base.is_empty()
        && base.to_lowercase().ends_with(".md")
        && !links.iter().any(|e| e.eq_ignore_ascii_case(base))
    {
        links.push(base.to_string());
    }
}

/// Zero-regex, zero-crate optional YAML frontmatter parser.
/// Activates ONLY when line 1 is strictly `---`, a closing `---`/`...` appears within lines 2..=35,
/// and at least one valid `key: value` line exists inside (immune to horizontal rules).
pub fn parse_frontmatter(content: &str) -> Frontmatter<'_> {
    let lines: Vec<&str> = content.lines().take(36).collect();
    if lines.len() < 3 || lines[0].trim() != "---" {
        return Frontmatter::default();
    }
    let mut close_idx: Option<usize> = None;
    for (idx, line) in lines.iter().enumerate().skip(1) {
        let t = line.trim();
        if t == "---" || t == "..." {
            close_idx = Some(idx);
            break;
        }
    }
    let Some(end_idx) = close_idx else {
        return Frontmatter::default();
    };

    let mut fm = Frontmatter {
        body_start_idx: end_idx + 1,
        ..Default::default()
    };
    let mut valid_keys = 0usize;
    let mut active_list_key: &str = "";

    for &raw_line in &lines[1..end_idx] {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some(item) = trimmed.strip_prefix("- ") {
            if active_list_key == "tags" {
                push_unique_tag(&mut fm.tags, item);
            } else if matches!(active_list_key, "links" | "consumes" | "produces") {
                push_unique_md_link(&mut fm.links, item);
            }
            continue;
        }
        let Some(colon) = trimmed.find(':') else {
            active_list_key = "";
            continue;
        };
        let key_raw = trimmed[..colon].trim();
        if key_raw.is_empty()
            || !key_raw
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        {
            active_list_key = "";
            continue;
        }
        valid_keys += 1;
        let val_raw = trimmed[colon + 1..].trim();
        let key_low = key_raw.to_ascii_lowercase();
        active_list_key = "";

        match key_low.as_str() {
            "tags" | "keywords" => {
                if val_raw.is_empty() {
                    active_list_key = "tags";
                } else {
                    let inner = val_raw
                        .strip_prefix('[')
                        .and_then(|s| s.strip_suffix(']'))
                        .unwrap_or(val_raw);
                    for part in inner.split([',', ';']) {
                        push_unique_tag(&mut fm.tags, part);
                    }
                }
            }
            "status" => {
                let s = clean_yaml_scalar(val_raw);
                if !s.is_empty() {
                    fm.status = Some(s);
                }
            }
            "updated" | "last_updated" | "last-updated" | "verified" => {
                if fm.updated.is_none() {
                    if let Some(dt) = extract_iso_date(val_raw) {
                        fm.updated = Some(dt);
                    }
                }
            }
            "links" | "consumes" | "produces" => {
                if val_raw.is_empty() {
                    active_list_key = if key_low == "consumes" {
                        "consumes"
                    } else if key_low == "produces" {
                        "produces"
                    } else {
                        "links"
                    };
                } else {
                    let inner = val_raw
                        .strip_prefix('[')
                        .and_then(|s| s.strip_suffix(']'))
                        .unwrap_or(val_raw);
                    for part in inner.split([',', ';']) {
                        push_unique_md_link(&mut fm.links, part);
                    }
                }
            }
            _ => {}
        }
    }

    if valid_keys == 0 {
        return Frontmatter::default();
    }
    fm
}

/// Unified frontmatter-aware date extractor shared across SessionStart, check, and reindex.
pub fn extract_verified_date(content: &str) -> Option<&str> {
    let fm = parse_frontmatter(content);
    if let Some(dt) = fm.updated {
        return Some(dt);
    }
    for line in content.lines().skip(fm.body_start_idx).take(25) {
        let low = line.to_lowercase();
        if let Some(pos) = low.find("last updated:") {
            if let Some(dt) = extract_iso_date(&line[pos + "last updated:".len()..]) {
                return Some(dt);
            }
        }
        if let Some(pos) = low.find("verified:") {
            if let Some(dt) = extract_iso_date(&line[pos + "verified:".len()..]) {
                return Some(dt);
            }
        }
        if let Some(pos) = low.find("updated:") {
            if let Some(dt) = extract_iso_date(&line[pos + "updated:".len()..]) {
                return Some(dt);
            }
        }
    }
    None
}

pub fn extract_links_header(content: &str) -> Vec<String> {
    let fm = parse_frontmatter(content);
    let mut out = fm.links;
    for line in content.lines().skip(fm.body_start_idx).take(15) {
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
            push_unique_md_link(&mut out, item);
        }
    }
    out
}

/// Zero-regex O(n) Markdown relative link extractor (skips YAML frontmatter, fenced code blocks,
/// single/multi inline backticks, image embeds `![...](...)`, external URIs, and pure `#anchors`).
/// Strips optional link titles, `<angle>` wrappers, `#fragment`, and `?query`, and deduplicates.
pub fn extract_md_links(content: &str) -> Vec<String> {
    let fm = parse_frontmatter(content);
    let mut out: Vec<String> = Vec::new();
    let mut active_fence: Option<(char, usize)> = None;

    for line in content.lines().skip(fm.body_start_idx) {
        let trimmed = line.trim_start();
        if let Some((fc, flen)) = active_fence {
            let cnt = trimmed.chars().take_while(|&c| c == fc).count();
            if cnt >= flen && trimmed[cnt * fc.len_utf8()..].trim().is_empty() {
                active_fence = None;
            }
            continue;
        }
        if let Some(first) = trimmed.chars().next() {
            if first == '`' || first == '~' {
                let cnt = trimmed.chars().take_while(|&c| c == first).count();
                if cnt >= 3 {
                    active_fence = Some((first, cnt));
                    continue;
                }
            }
        }

        let bytes = line.as_bytes();
        let mut i = 0usize;
        let mut in_code_ticks = 0usize;

        while i < bytes.len() {
            if bytes[i] == b'`' {
                let mut cnt = 0usize;
                while i + cnt < bytes.len() && bytes[i + cnt] == b'`' {
                    cnt += 1;
                }
                if in_code_ticks == 0 {
                    in_code_ticks = cnt;
                } else if cnt == in_code_ticks {
                    in_code_ticks = 0;
                }
                i += cnt;
                continue;
            }
            if in_code_ticks > 0 {
                i += 1;
                continue;
            }
            if bytes[i] == b'\\' && i + 1 < bytes.len() {
                i += 2;
                continue;
            }
            if bytes[i] == b'[' {
                let is_image = i > 0 && bytes[i - 1] == b'!';
                let mut j = i + 1;
                let mut label_ticks = 0usize;
                let mut found_rb = None;
                while j < bytes.len() {
                    if bytes[j] == b'`' {
                        let mut c = 0;
                        while j + c < bytes.len() && bytes[j + c] == b'`' {
                            c += 1;
                        }
                        if label_ticks == 0 {
                            label_ticks = c;
                        } else if c == label_ticks {
                            label_ticks = 0;
                        }
                        j += c;
                        continue;
                    }
                    if label_ticks == 0 {
                        if bytes[j] == b'\\' && j + 1 < bytes.len() {
                            j += 2;
                            continue;
                        }
                        if bytes[j] == b']' {
                            found_rb = Some(j);
                            break;
                        }
                    }
                    j += 1;
                }
                if let Some(rb) = found_rb {
                    if rb + 1 < bytes.len() && bytes[rb + 1] == b'(' {
                        let mut k = rb + 2;
                        let mut pdepth = 1usize;
                        while k < bytes.len() && pdepth > 0 {
                            if bytes[k] == b'\\' && k + 1 < bytes.len() {
                                k += 2;
                                continue;
                            }
                            if bytes[k] == b'(' {
                                pdepth += 1;
                            } else if bytes[k] == b')' {
                                pdepth -= 1;
                                if pdepth == 0 {
                                    break;
                                }
                            }
                            k += 1;
                        }
                        if pdepth == 0 && !is_image {
                            let raw_dest = line[rb + 2..k].trim();
                            let dest = if let Some(rest) = raw_dest.strip_prefix('<') {
                                rest.split('>').next().unwrap_or("").trim()
                            } else {
                                raw_dest.split_whitespace().next().unwrap_or("")
                            };
                            let dest_low = dest.to_ascii_lowercase();
                            let is_external = dest.is_empty()
                                || dest.starts_with('#')
                                || dest_low.contains("://")
                                || dest_low.starts_with("mailto:");
                            if !is_external {
                                let base = dest
                                    .split('#')
                                    .next()
                                    .unwrap_or(dest)
                                    .split('?')
                                    .next()
                                    .unwrap_or(dest)
                                    .trim();
                                if !base.is_empty()
                                    && !out.iter().any(|e| e.eq_ignore_ascii_case(base))
                                {
                                    out.push(base.to_string());
                                }
                            }
                        }
                        i = (k + 1).min(bytes.len());
                        continue;
                    }
                }
            }
            i += 1;
        }
    }
    out
}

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

pub fn today_iso() -> String {
    let days = (unix_now_secs() / 86_400) as i64;
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}")
}

pub fn days_since_iso(text: &str) -> Option<i64> {
    let slice = extract_iso_date(text)?;
    let y: i64 = slice[0..4].parse().ok()?;
    let m: u32 = slice[5..7].parse().ok()?;
    let d: u32 = slice[8..10].parse().ok()?;
    let target_days = days_from_civil(y, m, d);
    let now_days = (unix_now_secs() / 86_400) as i64;
    Some(now_days - target_days)
}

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
