use crate::paths::{
    atomic_write_str, canonicalize_nearest, days_since_iso, display_path, extract_iso_date,
    extract_verified_date, find_project_memory_dir, list_md_files, parse_frontmatter,
    path_is_inside, read_clean, strip_win_verbatim, today_iso,
};
use crate::secrets::detect_secrets;
use crate::stats::{record_event, StatEvent};
use crate::templates;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

fn require_project_mem_dir(workspace: &Path) -> Result<PathBuf, String> {
    if let Some(dir) = find_project_memory_dir(workspace, false) {
        return Ok(dir);
    }
    Err(format!(
        "No project memory directory (.agents/memory/) found for {}. Run `agy-mem init \"{}\"` first.",
        workspace.display(),
        workspace.display()
    ))
}

pub(crate) fn normalize_symptom(s: &str) -> String {
    s.trim()
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

const LESSON_STOPWORDS: &[&str] = &[
    "the", "and", "for", "with", "from", "that", "this", "when", "into", "only", "after",
    "before", "while", "where", "have", "has", "not", "are", "was", "were", "can", "will",
    "should", "always", "never", "use", "using", "used", "via", "causes", "cause", "fix",
    "fixed", "error", "bug", "issue", "fail", "fails", "failed", "instead", "make", "sure",
    "must", "need", "needs", "check", "file", "files", "returns", "return", "returned",
];

fn lesson_meaningful_tokens(text: &str) -> HashSet<String> {
    text.to_lowercase()
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
        .filter(|t| t.len() >= 3 && !LESSON_STOPWORDS.contains(t))
        .map(String::from)
        .collect()
}

fn lesson_numeric_tokens(text: &str) -> HashSet<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| !t.is_empty() && t.bytes().any(|b| b.is_ascii_digit()))
        .map(String::from)
        .collect()
}

fn normalize_discriminator(tok: &str) -> &str {
    match tok {
        "production" => "prod",
        "darwin" => "macos",
        _ => tok,
    }
}

fn has_conflicting_discriminators(a: &str, b: &str) -> bool {
    let nums_a = lesson_numeric_tokens(a);
    let nums_b = lesson_numeric_tokens(b);
    if (!nums_a.is_empty() || !nums_b.is_empty()) && nums_a != nums_b {
        return true;
    }

    let low_a: HashSet<String> = a
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(|t| t.to_ascii_lowercase())
        .collect();
    let low_b: HashSet<String> = b
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(|t| t.to_ascii_lowercase())
        .collect();

    const GROUPS: &[&[&str]] = &[
        &["beta", "prod", "production", "staging"],
        &["windows", "linux", "macos", "darwin", "unix"],
        &["primary", "replica", "standby"],
        &["client", "server"],
        &["lsl", "slua", "luau"],
    ];

    for group in GROUPS {
        let ga: HashSet<&str> = group
            .iter()
            .filter(|&&k| low_a.contains(k))
            .map(|&k| normalize_discriminator(k))
            .collect();
        let gb: HashSet<&str> = group
            .iter()
            .filter(|&&k| low_b.contains(k))
            .map(|&k| normalize_discriminator(k))
            .collect();
        if !ga.is_empty() && !gb.is_empty() && ga != gb {
            return true;
        }
    }
    false
}

pub(crate) fn jaccard_similar(a: &str, b: &str, min_jaccard: f64, min_shared: usize) -> bool {
    if has_conflicting_discriminators(a, b) {
        return false;
    }
    let ta = lesson_meaningful_tokens(a);
    let tb = lesson_meaningful_tokens(b);
    if ta.is_empty() || tb.is_empty() {
        return false;
    }
    let shared = ta.intersection(&tb).count();
    if shared < min_shared {
        return false;
    }
    let union = ta.len() + tb.len() - shared;
    if union == 0 {
        return false;
    }
    (shared as f64 / union as f64) >= min_jaccard
}

pub(crate) fn parse_lesson_bullet(line: &str) -> Option<(String, String)> {
    let t = line.trim();
    let start = t.find("**")?;
    let rest = &t[start + 2..];
    let end = rest.find("**")?;
    let sym = rest[..end].trim().to_string();
    if sym.is_empty() {
        return None;
    }
    let after = rest[end + 2..].trim();
    let after_arrow = after
        .strip_prefix("->")
        .or_else(|| after.strip_prefix('→'))
        .unwrap_or(after)
        .trim();
    let cause = after_arrow
        .split("->")
        .next()
        .unwrap_or(after_arrow)
        .split('→')
        .next()
        .unwrap_or(after_arrow)
        .trim()
        .to_string();
    Some((sym, cause))
}

fn find_similar_lesson(existing: &str, sym: &str, cause: &str) -> Option<(String, bool)> {
    let sym_norm = normalize_symptom(sym);
    let cand_combined = format!("{sym} {cause}");
    for line in existing.lines() {
        let Some((ex_sym, ex_cause)) = parse_lesson_bullet(line) else {
            continue;
        };
        if normalize_symptom(&ex_sym) == sym_norm {
            return Some((ex_sym, true));
        }
        let ex_combined = format!("{ex_sym} {ex_cause}");
        if !has_conflicting_discriminators(&ex_combined, &cand_combined)
            && (jaccard_similar(&ex_sym, sym, 0.80, 3)
                || jaccard_similar(&ex_combined, &cand_combined, 0.75, 3))
        {
            return Some((ex_sym, false));
        }
    }
    None
}

fn refresh_last_updated(content: &str, today: &str) -> String {
    let mut updated = false;
    let lines: Vec<String> = content
        .lines()
        .map(|line| {
            let low = line.to_lowercase();
            let trim_low = low.trim_start();
            if !updated
                && (low.contains("last updated:")
                    || trim_low.starts_with("updated:")
                    || trim_low.starts_with("last_updated:")
                    || trim_low.starts_with("last-updated:"))
            {
                if let Some(old_dt) = extract_iso_date(line) {
                    updated = true;
                    return line.replacen(old_dt, today, 1);
                }
            }
            line.to_string()
        })
        .collect();
    let mut joined = lines.join("\n");
    if content.ends_with('\n') || !joined.is_empty() {
        joined.push('\n');
    }
    joined
}

fn collapse_single_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn cmd_lesson(symptom: &str, cause: &str, fix: &str, workspace: &Path) -> Result<String, String> {
    let sym = collapse_single_line(symptom);
    let cau = collapse_single_line(cause);
    let fx = collapse_single_line(fix);
    if sym.is_empty() || cau.is_empty() || fx.is_empty() {
        return Err("Usage: agy-mem lesson \"<symptom>\" \"<root cause>\" \"<fix>\" [workspace]".into());
    }

    let mem_dir = require_project_mem_dir(workspace)?;
    let today = today_iso();
    let entry = format!("- [{today}] **{sym}** -> {cau} -> {fx}");

    let hits = detect_secrets(&entry);
    if !hits.is_empty() {
        record_event(&StatEvent::secret_blocked("lesson"));
        let labels: Vec<&str> = hits.iter().map(|h| h.label).collect();
        return Err(format!(
            "Blocked potential secret ({}) from being written to lessons-and-gotchas.md.",
            labels.join(", ")
        ));
    }

    let target = mem_dir.join("lessons-and-gotchas.md");
    let proj_name = mem_dir
        .parent()
        .and_then(|p| p.parent())
        .and_then(|p| p.file_name())
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "project".into());

    let existing =
        read_clean(&target).unwrap_or_else(|| templates::project_lessons_md(&proj_name, &today));
    if let Some((matched_sym, exact)) = find_similar_lesson(&existing, &sym, &cau) {
        if exact {
            return Ok(format!("Already recorded (duplicate symptom): **{sym}**"));
        }
        return Ok(format!(
            "Already recorded (similar lesson exists: **{matched_sym}**): **{sym}**"
        ));
    }

    let mut next_body = refresh_last_updated(&existing, &today);
    if !next_body.ends_with('\n') {
        next_body.push('\n');
    }
    next_body.push_str(&entry);
    next_body.push('\n');

    atomic_write_str(&target, &next_body)?;
    Ok(format!("Recorded lesson in {}:\n  {entry}", display_path(&target)))
}

pub fn cmd_handoff(
    workspace: &Path,
    status: &str,
    goal: Option<&str>,
    next_items: &[String],
    blockers: Option<&str>,
) -> Result<String, String> {
    let st_low = status.trim().to_lowercase();
    let canonical_status = match st_low.as_str() {
        "active" | "open" => "ACTIVE",
        "in_progress" | "in-progress" | "wip" => "IN_PROGRESS",
        "idle" | "done" | "complete" | "completed" | "closed" | "none" => "IDLE",
        _ => {
            return Err(
                "Invalid --status value. Expected `active`, `in_progress`, or `idle`.".into(),
            );
        }
    };

    let mem_dir = require_project_mem_dir(workspace)?;
    let proj_name = mem_dir
        .parent()
        .and_then(|p| p.parent())
        .and_then(|p| p.file_name())
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "project".into());
    let today = today_iso();

    let body = if canonical_status == "IDLE" {
        format!(
            "# Active Hand-Off ({proj_name})\nStatus: IDLE\nUpdated: {today}\n\n- No active mid-task checklist.\n"
        )
    } else {
        let mut lines = vec![
            format!("# Active Hand-Off ({proj_name})"),
            format!("Status: {canonical_status}"),
            format!("Updated: {today}"),
            String::new(),
        ];
        if let Some(g) = goal.map(collapse_single_line).filter(|s| !s.is_empty()) {
            lines.push("## Goal".to_string());
            lines.push(format!("- {g}"));
            lines.push(String::new());
        }
        if !next_items.is_empty() {
            lines.push("## Next".to_string());
            for item in next_items.iter().take(6) {
                let t = collapse_single_line(item);
                if !t.is_empty() {
                    lines.push(format!("- {t}"));
                }
            }
            lines.push(String::new());
        }
        if let Some(b) = blockers.map(collapse_single_line).filter(|s| !s.is_empty()) {
            lines.push("## Blockers".to_string());
            lines.push(format!("- {b}"));
            lines.push(String::new());
        }
        if goal.is_none() && next_items.is_empty() && blockers.is_none() {
            lines.push("- In progress (set --goal / --next to record exact hand-off details).".to_string());
            lines.push(String::new());
        }
        lines.join("\n")
    };

    let hits = detect_secrets(&body);
    if !hits.is_empty() {
        record_event(&StatEvent::secret_blocked("handoff"));
        let labels: Vec<&str> = hits.iter().map(|h| h.label).collect();
        return Err(format!(
            "Blocked potential secret ({}) from being written to ACTIVE.md.",
            labels.join(", ")
        ));
    }

    let target = mem_dir.join("ACTIVE.md");
    atomic_write_str(&target, &body)?;
    Ok(format!(
        "Updated {} -> Status: {} ({} lines)",
        display_path(&target),
        canonical_status,
        body.lines().count()
    ))
}

fn dated_bullet_iso(line: &str) -> Option<&str> {
    if line.starts_with(' ') || line.starts_with('\t') {
        return None;
    }
    let rest = line.strip_prefix("- ").or_else(|| line.strip_prefix("* "))?;
    let trimmed = rest.trim_start();
    if let Some(after_bracket) = trimmed.strip_prefix('[') {
        if after_bracket.len() >= 11 && after_bracket.as_bytes()[10] == b']' {
            return extract_iso_date(&after_bracket[..10]);
        }
    }
    None
}

pub fn cmd_archive(
    target_file: Option<&str>,
    all: bool,
    workspace: &Path,
    older_than_days: i64,
    dry_run: bool,
) -> Result<String, String> {
    if !all && target_file.is_none() {
        return Err(
            "Specify a filename or `--all`: agy-mem archive <file|--all> [workspace] [--older-than 90d] [--dry-run]"
                .into(),
        );
    }

    let mem_dir = require_project_mem_dir(workspace)?;
    let candidates: Vec<(String, PathBuf)> = if all {
        list_md_files(&mem_dir, "project")
            .into_iter()
            .filter(|f| {
                !f.rel_name.starts_with("local/")
                    && f.rel_name != "INDEX.md"
                    && f.rel_name != "ACTIVE.md"
            })
            .map(|f| (f.rel_name, f.full_path))
            .collect()
    } else {
        let raw = target_file.unwrap().trim();
        if raw.is_empty() {
            return Err("Archive target filename cannot be empty.".into());
        }
        let mem_canon = canonicalize_nearest(&mem_dir);
        let name_cand = if raw.to_lowercase().ends_with(".md") {
            raw.to_string()
        } else {
            format!("{raw}.md")
        };
        let raw_p = PathBuf::from(&name_cand);
        let candidate_path = if raw_p.is_absolute() {
            raw_p
        } else if name_cand.contains('/') || name_cand.contains('\\') {
            workspace.join(&raw_p)
        } else {
            mem_dir.join(&name_cand)
        };
        let path_canon = canonicalize_nearest(&candidate_path);
        if !path_is_inside(&path_canon, &mem_canon) {
            return Err(format!(
                "Archive target `{raw}` resolves outside project memory store ({})",
                display_path(&mem_dir)
            ));
        }
        let rel = path_canon
            .strip_prefix(&mem_canon)
            .ok()
            .map(|r| r.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        if rel.is_empty()
            || rel.contains('/')
            || rel.eq_ignore_ascii_case("INDEX.md")
            || rel.eq_ignore_ascii_case("ACTIVE.md")
        {
            return Err(format!(
                "Refused to archive protected or nested memory file `{rel}` (only top-level topic `.md` files may be archived)."
            ));
        }
        if !path_canon.is_file() {
            return Err(format!("Memory file not found: {}", display_path(&path_canon)));
        }
        vec![(rel, strip_win_verbatim(&path_canon))]
    };

    let today = today_iso();
    let archive_dir = mem_dir.join("archive");
    let mem_canon_check = canonicalize_nearest(&mem_dir);
    if !path_is_inside(&canonicalize_nearest(&archive_dir), &mem_canon_check) {
        return Err(format!(
            "Refused to archive: `{}` resolves outside project memory store",
            display_path(&archive_dir)
        ));
    }
    let mut total_moved = 0usize;
    let mut out_lines = Vec::new();

    for (rel_name, path) in candidates {
        let Some(content) = read_clean(&path) else {
            continue;
        };
        let lines: Vec<&str> = content.lines().collect();
        let mut kept: Vec<String> = Vec::new();
        let mut archived: Vec<String> = Vec::new();
        let mut moved_entries = 0usize;

        let mut i = 0;
        while i < lines.len() {
            let line = lines[i];
            let is_old = dated_bullet_iso(line)
                .and_then(days_since_iso)
                .map(|age| age > older_than_days)
                .unwrap_or(false);

            if is_old {
                moved_entries += 1;
                archived.push(line.to_string());
                i += 1;
                while i < lines.len() {
                    let next = lines[i];
                    if (next.starts_with("  ") || next.starts_with('\t')) && !next.trim().is_empty()
                    {
                        archived.push(next.to_string());
                        i += 1;
                    } else {
                        break;
                    }
                }
            } else {
                kept.push(line.to_string());
                i += 1;
            }
        }

        if moved_entries == 0 {
            continue;
        }
        total_moved += moved_entries;

        if dry_run {
            out_lines.push(format!(
                "[DRY RUN] Would archive {moved_entries} entry(ies) from {rel_name} -> archive/{rel_name} (older than {older_than_days}d)"
            ));
            for preview in archived.iter().take(5) {
                out_lines.push(format!("  {preview}"));
            }
            continue;
        }

        fs::create_dir_all(&archive_dir)
            .map_err(|e| format!("Failed creating {}: {e}", archive_dir.display()))?;
        let dest = archive_dir.join(&rel_name);
        let mut arch_body =
            read_clean(&dest).unwrap_or_else(|| format!("# Archived Memory — {rel_name}\n"));
        if !arch_body.ends_with('\n') {
            arch_body.push('\n');
        }
        arch_body.push_str(&format!("\n## Archived {today}\n"));
        for l in &archived {
            arch_body.push_str(l);
            arch_body.push('\n');
        }
        atomic_write_str(&dest, &arch_body)?;

        let mut kept_body = kept.join("\n");
        if !kept_body.ends_with('\n') {
            kept_body.push('\n');
        }
        let kept_body = refresh_last_updated(&kept_body, &today);
        atomic_write_str(&path, &kept_body)?;

        out_lines.push(format!(
            "Archived {moved_entries} entry(ies) from {rel_name} -> {} (older than {older_than_days}d)",
            display_path(&dest)
        ));
    }

    if total_moved == 0 {
        out_lines.push(format!(
            "No dated entries older than {older_than_days}d found to archive."
        ));
    } else if dry_run {
        out_lines.push(format!(
            "Dry run complete: {total_moved} total entry(ies) eligible for archiving."
        ));
    }
    Ok(out_lines.join("\n"))
}

fn derive_topic_meta(file_name: &str, content: &str) -> (String, String, String) {
    let fm = parse_frontmatter(content);
    let mut title = String::new();
    let mut headings: Vec<String> = fm.tags.into_iter().take(5).collect();
    let had_fm_tags = !headings.is_empty();
    for line in content.lines().skip(fm.body_start_idx) {
        let t = line.trim();
        if let Some(h1) = t.strip_prefix("# ") {
            if title.is_empty() {
                title = h1.trim().chars().take(65).collect();
            }
        } else if !had_fm_tags {
            if let Some(h2) = t.strip_prefix("## ") {
                let clean: String = h2
                    .trim()
                    .to_lowercase()
                    .chars()
                    .filter(|c| c.is_ascii_alphanumeric() || *c == ' ' || *c == '-')
                    .collect();
                for tok in clean.split_whitespace().take(2) {
                    if tok.len() >= 3
                        && !headings.contains(&tok.to_string())
                        && headings.len() < 5
                    {
                        headings.push(tok.to_string());
                    }
                }
            }
        }
    }
    if title.is_empty() {
        title = file_name.trim_end_matches(".md").replace(['-', '_'], " ");
    }
    if headings.is_empty() {
        for tok in file_name.trim_end_matches(".md").split(['-', '_']) {
            if tok.len() >= 2 && headings.len() < 4 {
                headings.push(tok.to_lowercase());
            }
        }
    }
    let dt = extract_verified_date(content)
        .map(String::from)
        .unwrap_or_else(today_iso);
    let safe_kw = headings.join(", ").replace('|', "/");
    let safe_title = title.replace('|', "/");
    (safe_kw, safe_title, dt)
}

/// Non-destructively syncs `.agents/memory/INDEX.md` against topic files on disk:
/// - Never overwrites existing `Keywords` or `Covers` cells.
/// - Refreshes trailing `YYYY-MM-DD` date cells when a topic file has a newer `_Last updated:_`.
/// - Appends rows for unindexed `.md` topic files.
/// - Flags dead `INDEX.md` links pointing to missing `.md` files (without deleting them).
pub fn cmd_reindex(workspace: &Path, dry_run: bool) -> Result<String, String> {
    use std::collections::{HashMap, HashSet};

    let mem_dir = require_project_mem_dir(workspace)?;
    let idx_path = mem_dir.join("INDEX.md");
    let raw_idx = read_clean(&idx_path)
        .ok_or_else(|| format!("INDEX.md not found in {}", mem_dir.display()))?;

    let mut topic_files: Vec<String> = Vec::new();
    if let Ok(entries) = fs::read_dir(&mem_dir) {
        for ent in entries.flatten() {
            let p = ent.path();
            if !p.is_file() {
                continue;
            }
            let nm = ent.file_name().to_string_lossy().to_string();
            if nm.ends_with(".md")
                && !nm.eq_ignore_ascii_case("INDEX.md")
                && !nm.eq_ignore_ascii_case("ACTIVE.md")
            {
                topic_files.push(nm);
            }
        }
    }
    topic_files.sort();

    let mut topic_dates: HashMap<String, String> = HashMap::new();
    for tf in &topic_files {
        if let Some(txt) = read_clean(&mem_dir.join(tf)) {
            if let Some(dt) = extract_verified_date(&txt) {
                topic_dates.insert(tf.to_lowercase(), dt.to_string());
            }
        }
    }

    let mut out_lines: Vec<String> = Vec::new();
    let mut dates_refreshed: Vec<String> = Vec::new();
    let mut dead_links: Vec<String> = Vec::new();
    let mut indexed_lower: HashSet<String> = HashSet::new();

    for line in raw_idx.lines() {
        let mut updated_line = line.to_string();
        if let Some(lp) = line.find("](") {
            let after = &line[lp + 2..];
            if let Some(rp) = after.find(')') {
                let target = after[..rp].trim();
                let target_low = target.to_lowercase();
                if target_low.ends_with(".md") && !target.contains('/') && !target.contains('\\') {
                    indexed_lower.insert(target_low.clone());
                    if !mem_dir.join(target).is_file() {
                        dead_links.push(target.to_string());
                    } else if let Some(file_dt) = topic_dates.get(&target_low) {
                        if let Some(row_dt) = extract_iso_date(line) {
                            if file_dt.as_str() > row_dt {
                                updated_line = line.replacen(row_dt, file_dt, 1);
                                dates_refreshed.push(format!("{target}: {row_dt} -> {file_dt}"));
                            }
                        }
                    }
                }
            }
        }
        out_lines.push(updated_line);
    }

    let mut added_rows: Vec<String> = Vec::new();
    for tf in &topic_files {
        if !indexed_lower.contains(&tf.to_lowercase()) {
            let content = read_clean(&mem_dir.join(tf)).unwrap_or_default();
            let (kw, covers, dt) = derive_topic_meta(tf, &content);
            let row = format!("| [{tf}]({tf}) | {kw} | {covers} | {dt} |");
            out_lines.push(row);
            added_rows.push(format!("{tf} (updated {dt})"));
        }
    }

    let changed = !dates_refreshed.is_empty() || !added_rows.is_empty();
    if changed && !dry_run {
        let mut final_body = out_lines.join("\n");
        if !final_body.ends_with('\n') {
            final_body.push('\n');
        }
        atomic_write_str(&idx_path, &final_body)?;
    }

    let prefix = if dry_run { "[DRY RUN] " } else { "" };
    let mut msg = format!(
        "{prefix}Memory Reindex ({}): {} date(s) refreshed, {} orphan(s) added, {} dead link(s) flagged",
        display_path(&mem_dir),
        dates_refreshed.len(),
        added_rows.len(),
        dead_links.len()
    );
    for d in &dates_refreshed {
        msg.push_str(&format!("\n  [DATE] {d}"));
    }
    for a in &added_rows {
        msg.push_str(&format!("\n  [ADD]  {a}"));
    }
    for dl in &dead_links {
        msg.push_str(&format!(
            "\n  [DEAD] {dl} (listed in INDEX.md but file missing on disk)"
        ));
    }
    if dry_run && changed {
        msg.push_str("\nRun with `dryRun: false` (or CLI `--apply`) to write INDEX.md.");
    }
    Ok(msg)
}
