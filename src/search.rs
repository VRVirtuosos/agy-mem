use crate::paths::{
    estimate_tokens, extract_links_header, find_project_memory_dir, global_memory_dir,
    list_md_files_with_archive, parse_frontmatter, read_clean, MemoryFile,
};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::Path;

#[derive(Debug, Clone)]
pub struct SectionDoc {
    pub scope: String,
    pub file: String,
    pub full_path: String,
    pub heading: String,
    pub level: usize,
    pub start_line: usize,
    pub end_line: usize,
    pub lines: Vec<String>,
    pub file_chars: usize,
    pub related_links: Vec<String>,
    tags_lower: Vec<String>,
    is_deprecated: bool,
    raw_lower: String,
    heading_lower: String,
    file_lower: String,
    tokens: Vec<String>,
    tf: HashMap<String, usize>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TokenSavingsStat {
    pub returned_chars: usize,
    pub returned_tokens: usize,
    pub full_chars: usize,
    pub full_tokens: usize,
    pub saved_tokens: usize,
    pub saved_pct: f64,
}

impl TokenSavingsStat {
    pub fn compute(returned_chars: usize, full_chars: usize) -> Self {
        let returned_tokens = estimate_tokens(returned_chars);
        let full_tokens = estimate_tokens(full_chars).max(returned_tokens);
        let saved_tokens = full_tokens.saturating_sub(returned_tokens);
        let saved_pct = if full_tokens == 0 {
            0.0
        } else {
            ((saved_tokens as f64 / full_tokens as f64) * 1000.0).round() / 10.0
        };
        Self {
            returned_chars,
            returned_tokens,
            full_chars,
            full_tokens,
            saved_tokens,
            saved_pct,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct SearchHit {
    pub score: f64,
    pub scope: String,
    pub file: String,
    pub path: String,
    pub line: usize,
    pub end_line: usize,
    pub heading: String,
    pub snippet: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub full_section: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub related: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct SearchOutcome {
    pub hits: Vec<SearchHit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stats: Option<TokenSavingsStat>,
}

#[derive(Debug, Serialize)]
pub struct SectionOutline {
    pub heading: String,
    pub level: usize,
    pub start_line: usize,
    pub end_line: usize,
    pub lines: usize,
    pub est_tokens: usize,
}

#[derive(Debug, Serialize)]
pub struct OutlineResult {
    pub scope: String,
    pub file: String,
    pub path: String,
    pub total_lines: usize,
    pub total_chars: usize,
    pub total_est_tokens: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<String>,
    pub sections: Vec<SectionOutline>,
}

#[derive(Debug, Serialize)]
pub struct ReadSectionResult {
    pub scope: String,
    pub file: String,
    pub path: String,
    pub heading: String,
    pub start_line: usize,
    pub end_line: usize,
    pub content: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub related: Vec<String>,
    pub stats: TokenSavingsStat,
}

fn tokenize(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.'))
        .filter(|s| s.len() >= 2)
        .map(|s| s.trim_matches('.').to_string())
        .filter(|s| s.len() >= 2)
        .collect()
}

/// Damerau-Levenshtein distance <= 1 fast check (for typo-tolerant fuzzy matching on terms >= 4 chars).
fn is_edit_distance_le_1(a: &str, b: &str) -> bool {
    let ab: Vec<char> = a.chars().collect();
    let bb: Vec<char> = b.chars().collect();
    let la = ab.len();
    let lb = bb.len();
    if la.abs_diff(lb) > 1 {
        return false;
    }
    if ab == bb {
        return true;
    }
    let mut i = 0;
    let mut j = 0;
    let mut edits = 0;
    while i < la && j < lb {
        if ab[i] == bb[j] {
            i += 1;
            j += 1;
        } else {
            edits += 1;
            if edits > 1 {
                return false;
            }
            if i + 1 < la && j + 1 < lb && ab[i] == bb[j + 1] && ab[i + 1] == bb[j] {
                i += 2;
                j += 2;
            } else if la > lb {
                i += 1;
            } else if lb > la {
                j += 1;
            } else {
                i += 1;
                j += 1;
            }
        }
    }
    if i < la || j < lb {
        edits += 1;
    }
    edits <= 1
}

/// Detects fenced code block delimiters (``` or ~~~ with >= 3 consecutive characters).
fn detect_fence_marker(trimmed: &str) -> Option<(char, usize)> {
    let first = trimmed.chars().next()?;
    if first != '`' && first != '~' {
        return None;
    }
    let count = trimmed.chars().take_while(|&c| c == first).count();
    if count >= 3 {
        Some((first, count))
    } else {
        None
    }
}

/// Splits Markdown content into sections, skipping optional YAML frontmatter (preserving exact
/// 1-based line numbers) and ignoring `# comments` inside fenced code blocks.
pub fn split_sections(
    scope: &str,
    file: &str,
    full_path: &str,
    content: &str,
) -> Vec<SectionDoc> {
    let fm = parse_frontmatter(content);
    let tags_lower = fm.tags;
    let is_deprecated = fm.status.is_some_and(|s| {
        s.eq_ignore_ascii_case("deprecated") || s.eq_ignore_ascii_case("superseded")
    });

    let mut sections = Vec::new();
    let mut cur_heading = "(top)".to_string();
    let mut cur_level = 0usize;
    let mut cur_start = fm.body_start_idx + 1;
    let mut cur_lines: Vec<String> = Vec::new();
    let mut active_fence: Option<(char, usize)> = None;

    let file_chars = content.chars().count();
    let related_links = extract_links_header(content);

    let flush = |sections: &mut Vec<SectionDoc>,
                 heading: String,
                 level: usize,
                 start_line: usize,
                 lines: Vec<String>| {
        if lines.is_empty() {
            return;
        }
        let end_line = start_line + lines.len() - 1;
        let joined = lines.join("\n");
        let raw_lower = joined.to_lowercase();
        let heading_lower = heading.to_lowercase();
        let file_lower = file.to_lowercase();
        let tokens = tokenize(&joined);
        let mut tf = HashMap::new();
        for tok in &tokens {
            *tf.entry(tok.clone()).or_insert(0usize) += 1;
        }
        sections.push(SectionDoc {
            scope: scope.to_string(),
            file: file.to_string(),
            full_path: full_path.to_string(),
            heading,
            level,
            start_line,
            end_line,
            lines,
            file_chars,
            related_links: related_links.clone(),
            tags_lower: tags_lower.clone(),
            is_deprecated,
            raw_lower,
            heading_lower,
            file_lower,
            tokens,
            tf,
        });
    };

    for (i, line) in content.lines().enumerate().skip(fm.body_start_idx) {
        let trimmed = line.trim_start();

        if let Some((f_char, f_len)) = active_fence {
            if let Some((c, len)) = detect_fence_marker(trimmed) {
                let rest = trimmed[len..].trim();
                if c == f_char && len >= f_len && rest.is_empty() {
                    active_fence = None;
                }
            }
            cur_lines.push(line.to_string());
            continue;
        } else if let Some((c, len)) = detect_fence_marker(trimmed) {
            active_fence = Some((c, len));
            cur_lines.push(line.to_string());
            continue;
        }

        let heading_level = if trimmed.starts_with("### ") {
            3
        } else if trimmed.starts_with("## ") {
            2
        } else if trimmed.starts_with("# ") {
            1
        } else {
            0
        };

        if heading_level > 0 && trimmed.len() > heading_level + 1 {
            if !cur_lines.is_empty() {
                let only_blank_top = cur_level == 0
                    && cur_heading == "(top)"
                    && cur_lines.iter().all(|l| l.trim().is_empty());
                if only_blank_top {
                    cur_lines.clear();
                } else {
                    flush(
                        &mut sections,
                        cur_heading,
                        cur_level,
                        cur_start,
                        std::mem::take(&mut cur_lines),
                    );
                }
            }
            cur_heading = trimmed[heading_level..].trim().to_string();
            cur_level = heading_level;
            cur_start = i + 1;
            cur_lines.push(line.to_string());
        } else {
            cur_lines.push(line.to_string());
        }
    }
    if !cur_lines.is_empty() {
        flush(&mut sections, cur_heading, cur_level, cur_start, cur_lines);
    }
    sections
}

pub fn outline_file(file: &MemoryFile) -> Result<OutlineResult, String> {
    let content =
        read_clean(&file.full_path).ok_or_else(|| format!("Failed reading {}", file.full_path.display()))?;
    let total_lines = content.lines().count();
    let total_chars = content.chars().count();
    let links = extract_links_header(&content);
    let secs = split_sections(
        &file.scope,
        &file.rel_name,
        &file.full_path.to_string_lossy(),
        &content,
    );
    let sections = secs
        .into_iter()
        .map(|s| {
            let sec_chars: usize = s.lines.iter().map(|l| l.chars().count() + 1).sum();
            SectionOutline {
                heading: s.heading,
                level: s.level,
                start_line: s.start_line,
                end_line: s.end_line,
                lines: s.lines.len(),
                est_tokens: estimate_tokens(sec_chars),
            }
        })
        .collect();

    Ok(OutlineResult {
        scope: file.scope.clone(),
        file: file.rel_name.clone(),
        path: file.full_path.to_string_lossy().to_string(),
        total_lines,
        total_chars,
        total_est_tokens: estimate_tokens(total_chars),
        links,
        sections,
    })
}

pub fn read_section(file: &MemoryFile, query: &str) -> Result<ReadSectionResult, String> {
    let content =
        read_clean(&file.full_path).ok_or_else(|| format!("Failed reading {}", file.full_path.display()))?;
    let secs = split_sections(
        &file.scope,
        &file.rel_name,
        &file.full_path.to_string_lossy(),
        &content,
    );
    let q_clean = query.trim().trim_start_matches('#').trim().to_lowercase();
    if q_clean.is_empty() {
        return Err("Section heading query cannot be empty.".into());
    }

    // 1. Exact case-insensitive heading match
    let matched = secs
        .iter()
        .find(|s| s.heading_lower == q_clean)
        // 2. Substring match
        .or_else(|| secs.iter().find(|s| s.heading_lower.contains(&q_clean)))
        // 3. Token / fuzzy match
        .or_else(|| {
            let q_terms = tokenize(&q_clean);
            if q_terms.is_empty() {
                return None;
            }
            secs.iter()
                .filter_map(|s| {
                    let h_terms = tokenize(&s.heading_lower);
                    let score: usize = q_terms
                        .iter()
                        .filter(|qt| {
                            h_terms.iter().any(|ht| {
                                ht == *qt
                                    || ht.contains(qt.as_str())
                                    || (qt.len() >= 4
                                        && ht.len() >= 4
                                        && is_edit_distance_le_1(qt, ht))
                            })
                        })
                        .count();
                    if score > 0 {
                        Some((score, s))
                    } else {
                        None
                    }
                })
                .max_by_key(|(sc, _)| *sc)
                .map(|(_, s)| s)
        });

    let Some(sec) = matched else {
        let avail: Vec<String> = secs.iter().map(|s| format!("\"{}\"", s.heading)).collect();
        return Err(format!(
            "No section matching \"{query}\" in {}. Available headings: {}",
            file.rel_name,
            avail.join(", ")
        ));
    };

    let body = sec.lines.join("\n");
    let stats = TokenSavingsStat::compute(body.chars().count(), sec.file_chars);
    Ok(ReadSectionResult {
        scope: sec.scope.clone(),
        file: sec.file.clone(),
        path: sec.full_path.clone(),
        heading: sec.heading.clone(),
        start_line: sec.start_line,
        end_line: sec.end_line,
        content: body,
        related: sec.related_links.clone(),
        stats,
    })
}

fn clip_section_chars(lines: &[String], max_chars: usize, start_line: usize, end_line: usize) -> String {
    let joined = lines.join("\n");
    if joined.chars().count() <= max_chars {
        return joined;
    }
    let mut out = String::new();
    let budget = max_chars.saturating_sub(90);
    for line in lines {
        let add = line.chars().count() + usize::from(!out.is_empty());
        if out.chars().count() + add > budget && !out.is_empty() {
            break;
        }
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(line);
    }
    if out.is_empty() {
        out = joined.chars().take(budget).collect();
    }
    format!(
        "{out}\n... [clipped at {max_chars} chars; full section is L{start_line}-L{end_line}]"
    )
}

pub fn run_search(
    query: &str,
    workspace: &Path,
    scope: &str,
    limit: usize,
    expand_top: bool,
    include_archive: bool,
    max_chars: Option<usize>,
) -> SearchOutcome {
    let terms = tokenize(query);
    if terms.is_empty() {
        return SearchOutcome {
            hits: Vec::new(),
            stats: None,
        };
    }
    let phrase = query.trim().to_lowercase();

    let mut files = Vec::new();
    if scope != "global" {
        if let Some(proj_dir) = find_project_memory_dir(workspace, false) {
            files.extend(list_md_files_with_archive(&proj_dir, "project", include_archive));
        }
    }
    if scope != "project" {
        files.extend(list_md_files_with_archive(
            &global_memory_dir(),
            "global",
            include_archive,
        ));
    }

    let mut docs = Vec::new();
    for f in files {
        if let Some(text) = read_clean(&f.full_path) {
            docs.extend(split_sections(
                &f.scope,
                &f.rel_name,
                &f.full_path.to_string_lossy(),
                &text,
            ));
        }
    }
    if docs.is_empty() {
        return SearchOutcome {
            hits: Vec::new(),
            stats: None,
        };
    }

    // Compute BM25 stats (document frequency & average section length)
    let n_docs = docs.len() as f64;
    let avg_dl = (docs.iter().map(|d| d.tokens.len()).sum::<usize>() as f64 / n_docs).max(1.0);
    let mut df: HashMap<String, usize> = HashMap::new();
    for d in &docs {
        let uniq: HashSet<&String> = d.tf.keys().collect();
        for tok in uniq {
            *df.entry(tok.clone()).or_insert(0) += 1;
        }
    }

    let k1 = 1.5f64;
    let b = 0.75f64;
    let mut scored: Vec<(f64, usize)> = Vec::new();

    for (idx, doc) in docs.iter().enumerate() {
        let dl = doc.tokens.len().max(1) as f64;
        let mut score = 0.0f64;
        let mut matched_terms = 0usize;

        for q in &terms {
            let exact_tf = doc.tf.get(q).copied().unwrap_or(0) as f64;
            let substr_hit = doc.raw_lower.contains(q.as_str());
            let file_hit = doc.file_lower.contains(q.as_str());
            let head_hit = doc.heading_lower.contains(q.as_str());
            let tag_hit = doc
                .tags_lower
                .iter()
                .any(|t| t == q || t.contains(q.as_str()));

            let mut fuzzy_tf = 0.0f64;
            if exact_tf == 0.0 && !substr_hit && q.len() >= 4 {
                for (tok, &cnt) in &doc.tf {
                    if tok.len() >= 4 && is_edit_distance_le_1(q, tok) {
                        fuzzy_tf += (cnt as f64) * 0.65;
                    }
                }
            }

            let eff_tf = if exact_tf > 0.0 {
                exact_tf
            } else if substr_hit {
                1.0
            } else {
                fuzzy_tf
            };

            if eff_tf > 0.0 || file_hit || head_hit || tag_hit {
                matched_terms += 1;
                let doc_freq = df.get(q).copied().unwrap_or(1) as f64;
                let idf = ((n_docs - doc_freq + 0.5) / (doc_freq + 0.5) + 1.0)
                    .ln()
                    .max(0.2);
                let bm25 = idf
                    * ((eff_tf * (k1 + 1.0)) / (eff_tf + k1 * (1.0 - b + b * (dl / avg_dl))));
                score += bm25 * 3.0;
                if head_hit {
                    score += 4.5;
                }
                if file_hit {
                    score += 3.0;
                }
                if tag_hit {
                    score += 4.0;
                }
            }
        }

        if matched_terms == 0 {
            continue;
        }
        if terms.len() > 1 && matched_terms == terms.len() {
            score *= 1.65;
        }
        if !phrase.is_empty() && doc.raw_lower.contains(&phrase) {
            score += 4.0;
        }
        if doc.is_deprecated {
            score *= 0.5;
        }
        scored.push((score, idx));
    }

    scored.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut top_stats = None;
    let hits: Vec<SearchHit> = scored
        .into_iter()
        .take(limit)
        .enumerate()
        .map(|(rank, (score, idx))| {
            let doc = &docs[idx];
            let mut best_offset = 0usize;
            let mut best_line = doc.heading.clone();
            for (li, line) in doc.lines.iter().enumerate() {
                let t = line.trim();
                if t.is_empty() || t.starts_with('#') {
                    continue;
                }
                let low = t.to_lowercase();
                if terms.iter().any(|q| low.contains(q.as_str())) {
                    best_offset = li;
                    best_line = t.to_string();
                    break;
                }
            }
            if best_line == doc.heading {
                if let Some((li, line)) = doc
                    .lines
                    .iter()
                    .enumerate()
                    .find(|(_, l)| !l.trim().is_empty() && !l.trim_start().starts_with('#'))
                {
                    best_offset = li;
                    best_line = line.trim().to_string();
                }
            }
            let compact: String = best_line
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(140)
                .collect();

            let full_section = if expand_top && rank == 0 {
                let expanded = match max_chars {
                    Some(cap) => clip_section_chars(&doc.lines, cap, doc.start_line, doc.end_line),
                    None => doc.lines.join("\n"),
                };
                top_stats = Some(TokenSavingsStat::compute(
                    expanded.chars().count(),
                    doc.file_chars,
                ));
                Some(expanded)
            } else {
                None
            };

            SearchHit {
                score: (score * 10.0).round() / 10.0,
                scope: doc.scope.clone(),
                file: doc.file.clone(),
                path: doc.full_path.clone(),
                line: doc.start_line + best_offset,
                end_line: doc.end_line,
                heading: doc.heading.clone(),
                snippet: compact,
                full_section,
                related: if rank == 0 {
                    doc.related_links.clone()
                } else {
                    Vec::new()
                },
            }
        })
        .collect();

    SearchOutcome {
        hits,
        stats: top_stats,
    }
}
