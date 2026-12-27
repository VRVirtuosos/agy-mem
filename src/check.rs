use crate::config::Config;
use crate::paths::{
    days_since_iso, extract_links_header, find_project_memory_dir, global_memory_dir,
    list_md_files, read_clean,
};
use crate::secrets::detect_secrets;
use regex::Regex;
use serde::Serialize;
use std::path::Path;
use std::sync::OnceLock;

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

fn link_target_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)\[[^\]]*\]\(([^)#\s]+\.md)\)").expect("valid link regex"))
}

fn date_meta_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)(?:Last updated|Verified|Updated):\s*(20\d{2}-\d{2}-\d{2})")
            .expect("valid date regex")
    })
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
        for cap in link_target_re().captures_iter(idx) {
            let target = &cap[1];
            if target.starts_with("http://")
                || target.starts_with("https://")
                || target.starts_with("file://")
            {
                continue;
            }
            if !dir.join(target).exists() {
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

        // Validate optional cross-topic `Links: file-a.md, file-b.md` header
        for target in extract_links_header(&content) {
            if !dir.join(&target).is_file() {
                issues.push(CheckIssue {
                    severity: "error".into(),
                    scope: label.into(),
                    msg: format!("Broken Links: target `{target}` in {}", f.rel_name),
                });
            }
        }

        if f.rel_name != "INDEX.md" {
            if let Some(cap_dt) = date_meta_re().captures(&content) {
                if let Some(age) = days_since_iso(&cap_dt[1]) {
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
