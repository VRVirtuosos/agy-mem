use crate::config::Config;
use crate::hooks::is_active_idle;
use crate::paths::{
    canonicalize_nearest, days_since_iso, extract_links_header, extract_md_links,
    extract_verified_date, find_project_memory_dir, global_memory_dir, list_md_files,
    parse_frontmatter, path_is_inside, read_clean,
};
use crate::secrets::detect_secrets;
use crate::write::{jaccard_similar, normalize_symptom, parse_lesson_bullet};
use serde::Serialize;
use std::path::Path;

pub const LIMIT_INDEX: usize = 60;
pub const LIMIT_ACTIVE: usize = 40;
pub const LIMIT_TOPIC: usize = 150;

#[derive(Debug, Serialize)]
pub struct FileStat {
    pub scope: String,
    pub file: String,
    pub lines: usize,
    pub cap: usize,
}

#[derive(Debug, Serialize)]
pub struct CheckIssue {
    pub severity: String,
    pub scope: String,
    pub msg: String,
}

#[derive(Debug, Serialize)]
pub struct CheckReport {
    pub ok: bool,
    pub files: Vec<FileStat>,
    pub issues: Vec<CheckIssue>,
}

fn has_recognized_active_status(content: &str) -> bool {
    let fm = parse_frontmatter(content);
    let check_tok = |raw: &str| -> bool {
        let tok = raw
            .trim()
            .to_ascii_lowercase()
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-')
            .next()
            .unwrap_or("")
            .to_string();
        matches!(
            tok.as_str(),
            "active"
                | "idle"
                | "in_progress"
                | "in-progress"
                | "wip"
                | "open"
                | "blocked"
                | "paused"
                | "done"
                | "complete"
                | "completed"
        )
    };
    if let Some(st) = fm.status {
        if check_tok(st) {
            return true;
        }
    }
    for line in content.lines().skip(fm.body_start_idx).take(12) {
        let trimmed = line.trim();
        let low = trimmed.to_lowercase();
        if let Some(rest) = low.strip_prefix("status:") {
            if check_tok(rest) {
                return true;
            }
        }
    }
    false
}

pub fn check_store(dir: &Path, label: &str) -> (Vec<FileStat>, Vec<CheckIssue>) {
    let cfg = Config::load();
    check_store_with_stale(dir, label, cfg.stale_topic_days)
}

pub fn check_store_with_stale(
    dir: &Path,
    label: &str,
    stale_days: i64,
) -> (Vec<FileStat>, Vec<CheckIssue>) {
    let mut stats = Vec::new();
    let mut issues = Vec::new();
    if !dir.exists() {
        return (stats, issues);
    }

    let store_canon = canonicalize_nearest(dir);
    let workspace_canon = if label == "project"
        && dir.file_name().and_then(|s| s.to_str()) == Some("memory")
        && dir
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
            == Some(".agents")
    {
        dir.parent()
            .and_then(|p| p.parent())
            .map(canonicalize_nearest)
    } else {
        None
    };

    let index_path = dir.join("INDEX.md");
    let index_text = read_clean(&index_path);
    if index_text.is_none() {
        issues.push(CheckIssue {
            severity: "error".into(),
            scope: label.into(),
            msg: "Missing INDEX.md".into(),
        });
    }

    if let Some(ref idx) = index_text {
        for target in extract_md_links(idx) {
            let cand = dir.join(&target);
            let cand_c = canonicalize_nearest(&cand);
            if !path_is_inside(&cand_c, &store_canon) {
                issues.push(CheckIssue {
                    severity: "error".into(),
                    scope: label.into(),
                    msg: format!("INDEX.md link escapes memory store: {target}"),
                });
            } else if !cand_c.exists() {
                issues.push(CheckIssue {
                    severity: "error".into(),
                    scope: label.into(),
                    msg: format!("Broken INDEX.md link: {target}"),
                });
            }
        }
    }

    let index_low = index_text.as_deref().unwrap_or("").to_lowercase();
    for f in list_md_files(dir, label) {
        let content = read_clean(&f.full_path).unwrap_or_default();
        let trimmed = content.trim();
        let line_count = if trimmed.is_empty() {
            0
        } else {
            trimmed.lines().count()
        };
        let is_local = f.rel_name.starts_with("local/");
        let cap = if f.rel_name == "INDEX.md" {
            LIMIT_INDEX
        } else if f.rel_name == "ACTIVE.md" {
            LIMIT_ACTIVE
        } else {
            LIMIT_TOPIC
        };

        stats.push(FileStat {
            scope: f.scope.clone(),
            file: f.rel_name.clone(),
            lines: line_count,
            cap,
        });

        if line_count > cap {
            issues.push(CheckIssue {
                severity: "warn".into(),
                scope: label.into(),
                msg: format!("{} is {line_count} lines (cap {cap})", f.rel_name),
            });
        }

        if !is_local
            && f.rel_name != "INDEX.md"
            && f.rel_name != "ACTIVE.md"
            && index_text.is_some()
            && !index_low.contains(&f.rel_name.to_lowercase())
        {
            issues.push(CheckIssue {
                severity: "warn".into(),
                scope: label.into(),
                msg: format!("Orphan file not listed in INDEX.md: {}", f.rel_name),
            });
        }

        let base_dir = f.full_path.parent().unwrap_or(dir);
        for target in extract_links_header(&content) {
            let cand = if base_dir.join(&target).exists() {
                base_dir.join(&target)
            } else {
                dir.join(&target)
            };
            let cand_c = canonicalize_nearest(&cand);
            if !path_is_inside(&cand_c, &store_canon) {
                issues.push(CheckIssue {
                    severity: "error".into(),
                    scope: label.into(),
                    msg: format!(
                        "Links: target `{target}` in {} escapes memory store",
                        f.rel_name
                    ),
                });
            } else if !cand_c.is_file() {
                issues.push(CheckIssue {
                    severity: "error".into(),
                    scope: label.into(),
                    msg: format!("Broken Links: target `{target}` in {}", f.rel_name),
                });
            }
        }

        // Full ICM "Walk Test" verification of inline Markdown links across all topic files & ACTIVE.md
        if f.rel_name != "INDEX.md" {
            for target in extract_md_links(&content) {
                let has_sep = target.contains('/') || target.contains('\\');
                let is_sibling_md =
                    !has_sep && !target.starts_with("..") && target.to_ascii_lowercase().ends_with(".md");
                if is_sibling_md {
                    let cand = if base_dir.join(&target).exists() {
                        base_dir.join(&target)
                    } else {
                        dir.join(&target)
                    };
                    let cand_c = canonicalize_nearest(&cand);
                    if !path_is_inside(&cand_c, &store_canon) || !cand_c.is_file() {
                        issues.push(CheckIssue {
                            severity: "error".into(),
                            scope: label.into(),
                            msg: format!("Broken sibling link `{target}` in {}", f.rel_name),
                        });
                    }
                } else if has_sep || target.starts_with("..") {
                    let cand = base_dir.join(&target);
                    let cand_c = canonicalize_nearest(&cand);
                    let in_store = path_is_inside(&cand_c, &store_canon);
                    let in_ws = workspace_canon
                        .as_ref()
                        .is_some_and(|wc| path_is_inside(&cand_c, wc));

                    let ws_rel_ok = if !target.starts_with("..") {
                        workspace_canon.as_ref().is_some_and(|wc| {
                            let w_cand = canonicalize_nearest(&wc.join(&target));
                            path_is_inside(&w_cand, wc) && w_cand.exists()
                        })
                    } else {
                        false
                    };
                    if ws_rel_ok {
                        continue;
                    }
                    if !in_store && !in_ws {
                        issues.push(CheckIssue {
                            severity: "warn".into(),
                            scope: label.into(),
                            msg: format!(
                                "Relative link `{target}` in {} escapes workspace/memory store",
                                f.rel_name
                            ),
                        });
                    } else if !cand_c.exists() {
                        issues.push(CheckIssue {
                            severity: "warn".into(),
                            scope: label.into(),
                            msg: format!("Broken relative link `{target}` in {}", f.rel_name),
                        });
                    }
                }
            }
        }

        if f.rel_name.eq_ignore_ascii_case("ACTIVE.md") && !has_recognized_active_status(&content) {
            issues.push(CheckIssue {
                severity: "warn".into(),
                scope: label.into(),
                msg: "ACTIVE.md is missing a recognized Status: (ACTIVE or IDLE)".into(),
            });
        }

        if f.rel_name.eq_ignore_ascii_case("lessons-and-gotchas.md") {
            let bullets: Vec<(usize, String)> = content
                .lines()
                .enumerate()
                .filter_map(|(li, l)| parse_lesson_bullet(l).map(|(s, _)| (li + 1, s)))
                .take(120)
                .collect();
            let mut dup_warns = 0usize;
            'dup_outer: for i in 0..bullets.len() {
                for j in (i + 1)..bullets.len() {
                    let (l1, s1) = &bullets[i];
                    let (l2, s2) = &bullets[j];
                    if normalize_symptom(s1) == normalize_symptom(s2)
                        || jaccard_similar(s1, s2, 0.80, 3)
                    {
                        issues.push(CheckIssue {
                            severity: "warn".into(),
                            scope: label.into(),
                            msg: format!(
                                "Possible duplicate lesson in lessons-and-gotchas.md: L{l1} & L{l2} (\"{s1}\" ~ \"{s2}\")"
                            ),
                        });
                        dup_warns += 1;
                        if dup_warns >= 5 {
                            break 'dup_outer;
                        }
                    }
                }
            }
        }

        if f.rel_name != "INDEX.md"
            && !(f.rel_name.eq_ignore_ascii_case("ACTIVE.md") && is_active_idle(&content))
        {
            if let Some(dt) = extract_verified_date(&content) {
                if let Some(age) = days_since_iso(dt) {
                    if age > stale_days {
                        issues.push(CheckIssue {
                            severity: "warn".into(),
                            scope: label.into(),
                            msg: format!(
                                "{} last verified {age}d ago (>{stale_days}d)",
                                f.rel_name
                            ),
                        });
                    }
                }
            }
        }

        for hit in detect_secrets(&content) {
            issues.push(CheckIssue {
                severity: "error".into(),
                scope: label.into(),
                msg: format!(
                    "SECRET LEAK ({}) in {}:{}",
                    hit.label, f.rel_name, hit.line
                ),
            });
        }
    }

    (stats, issues)
}

pub fn run_check(workspace: &Path) -> CheckReport {
    let cfg = Config::load();
    let (mut files, mut issues) =
        check_store_with_stale(&global_memory_dir(), "global", cfg.stale_topic_days);
    for w in cfg.warnings {
        issues.push(CheckIssue {
            severity: "warn".into(),
            scope: "config".into(),
            msg: w,
        });
    }
    if let Some(proj_dir) = find_project_memory_dir(workspace, false) {
        let (p_files, p_issues) =
            check_store_with_stale(&proj_dir, "project", cfg.stale_topic_days);
        files.extend(p_files);
        issues.extend(p_issues);
    }
    let has_errors = issues.iter().any(|i| i.severity == "error");
    CheckReport {
        ok: !has_errors,
        files,
        issues,
    }
}
