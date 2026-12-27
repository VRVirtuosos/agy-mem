use crate::paths::{
    days_since_iso, extract_iso_date, find_project_memory_dir, list_md_files, read_clean,
    today_iso,
};
use crate::secrets::detect_secrets;
use crate::templates;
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

fn atomic_write(path: &Path, content: &str) -> Result<(), String> {
    let tmp = path.with_extension("md.tmp");
    if fs::write(&tmp, content).is_ok() {
        if fs::rename(&tmp, path).is_ok() {
            return Ok(());
        }
        let _ = fs::remove_file(&tmp);
    }
    fs::write(path, content).map_err(|e| format!("Failed writing {}: {e}", path.display()))
}

fn normalize_symptom(s: &str) -> String {
    s.trim()
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn has_duplicate_symptom(content: &str, symptom_norm: &str) -> bool {
    for line in content.lines() {
        let t = line.trim();
        if let Some(start) = t.find("**") {
            let rest = &t[start + 2..];
            if let Some(end) = rest.find("**") {
                let existing = normalize_symptom(&rest[..end]);
                if existing == symptom_norm {
                    return true;
                }
            }
        }
    }
    false
}

fn refresh_last_updated(content: &str, today: &str) -> String {
    let mut updated = false;
    let lines: Vec<String> = content
        .lines()
        .map(|line| {
            let low = line.to_lowercase();
            if !updated && low.contains("last updated:") {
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

pub fn cmd_lesson(symptom: &str, cause: &str, fix: &str, workspace: &Path) -> Result<(), String> {
    let sym = symptom.trim();
    let cau = cause.trim();
    let fx = fix.trim();
    if sym.is_empty() || cau.is_empty() || fx.is_empty() {
        return Err("Usage: agy-mem lesson \"<symptom>\" \"<root cause>\" \"<fix>\" [workspace]".into());
    }

    let mem_dir = require_project_mem_dir(workspace)?;
    let today = today_iso();
    let entry = format!("- [{today}] **{sym}** -> {cau} -> {fx}");

    let hits = detect_secrets(&entry);
    if !hits.is_empty() {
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

    let existing = read_clean(&target).unwrap_or_else(|| templates::project_lessons_md(&proj_name, &today));
    let sym_norm = normalize_symptom(sym);
    if has_duplicate_symptom(&existing, &sym_norm) {
        println!("Already recorded (duplicate symptom): **{sym}**");
        return Ok(());
    }

    let mut next_body = refresh_last_updated(&existing, &today);
    if !next_body.ends_with('\n') {
        next_body.push('\n');
    }
    next_body.push_str(&entry);
    next_body.push('\n');

    atomic_write(&target, &next_body)?;
    println!("Recorded lesson in {}:\n  {entry}", target.display());
    Ok(())
}

pub fn cmd_handoff(
    workspace: &Path,
    status: &str,
    goal: Option<&str>,
    next_items: &[String],
    blockers: Option<&str>,
) -> Result<(), String> {
    let st_low = status.trim().to_lowercase();
    if st_low != "active" && st_low != "idle" {
        return Err("Invalid --status value. Expected `active` or `idle`.".into());
    }

    let mem_dir = require_project_mem_dir(workspace)?;
    let proj_name = mem_dir
        .parent()
        .and_then(|p| p.parent())
        .and_then(|p| p.file_name())
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "project".into());
    let today = today_iso();

    let body = if st_low == "idle" {
        format!(
            "# Active Hand-Off ({proj_name})\nStatus: IDLE\nUpdated: {today}\n\n- No active mid-task checklist.\n"
        )
    } else {
        let mut lines = vec![
            format!("# Active Hand-Off ({proj_name})"),
            "Status: ACTIVE".to_string(),
            format!("Updated: {today}"),
            String::new(),
        ];
        if let Some(g) = goal.map(str::trim).filter(|s| !s.is_empty()) {
            lines.push("## Goal".to_string());
            lines.push(format!("- {g}"));
            lines.push(String::new());
        }
        if !next_items.is_empty() {
            lines.push("## Next".to_string());
            for item in next_items.iter().take(6) {
                let t = item.trim();
                if !t.is_empty() {
                    lines.push(format!("- {t}"));
                }
            }
            lines.push(String::new());
        }
        if let Some(b) = blockers.map(str::trim).filter(|s| !s.is_empty()) {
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
        let labels: Vec<&str> = hits.iter().map(|h| h.label).collect();
        return Err(format!(
            "Blocked potential secret ({}) from being written to ACTIVE.md.",
            labels.join(", ")
        ));
    }

    let target = mem_dir.join("ACTIVE.md");
    atomic_write(&target, &body)?;
    println!(
        "Updated {} -> Status: {} ({} lines)",
        target.display(),
        if st_low == "idle" { "IDLE" } else { "ACTIVE" },
        body.lines().count()
    );
    Ok(())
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
) -> Result<(), String> {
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
        let name = if raw.to_lowercase().ends_with(".md") {
            raw.to_string()
        } else {
            format!("{raw}.md")
        };
        let path = mem_dir.join(&name);
        if !path.is_file() {
            return Err(format!("Memory file not found: {}", path.display()));
        }
        vec![(name, path)]
    };

    let today = today_iso();
    let archive_dir = mem_dir.join("archive");
    let mut total_moved = 0usize;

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
                // Preserve any indented continuation lines belonging to this bullet
                while i < lines.len() {
                    let next = lines[i];
                    if (next.starts_with("  ") || next.starts_with('\t')) && !next.trim().is_empty() {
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
            println!(
                "[DRY RUN] Would archive {moved_entries} entry(ies) from {rel_name} -> archive/{rel_name} (older than {older_than_days}d)"
            );
            for preview in archived.iter().take(5) {
                println!("  {preview}");
            }
            continue;
        }

        fs::create_dir_all(&archive_dir)
            .map_err(|e| format!("Failed creating {}: {e}", archive_dir.display()))?;
        let dest = archive_dir.join(&rel_name);
        let mut arch_body = read_clean(&dest)
            .unwrap_or_else(|| format!("# Archived Memory — {rel_name}\n"));
        if !arch_body.ends_with('\n') {
            arch_body.push('\n');
        }
        arch_body.push_str(&format!("\n## Archived {today}\n"));
        for l in &archived {
            arch_body.push_str(l);
            arch_body.push('\n');
        }
        atomic_write(&dest, &arch_body)?;

        let mut kept_body = kept.join("\n");
        if !kept_body.ends_with('\n') {
            kept_body.push('\n');
        }
        let kept_body = refresh_last_updated(&kept_body, &today);
        atomic_write(&path, &kept_body)?;

        println!(
            "Archived {moved_entries} entry(ies) from {rel_name} -> {} (older than {older_than_days}d)",
            dest.display()
        );
    }

    if total_moved == 0 {
        println!("No dated entries older than {older_than_days}d found to archive.");
    } else if dry_run {
        println!("Dry run complete: {total_moved} total entry(ies) eligible for archiving.");
    }
    Ok(())
}
