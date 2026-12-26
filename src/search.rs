use crate::paths::{find_project_memory_dir, global_memory_dir, list_md_files, read_clean};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::Path;

#[derive(Debug, Clone)]
struct SectionDoc {
    scope: String,
    file: String,
    full_path: String,
    heading: String,
    start_line: usize,
    lines: Vec<String>,
    raw_lower: String,
    heading_lower: String,
    file_lower: String,
    tokens: Vec<String>,
    tf: HashMap<String, usize>,
}

#[derive(Debug, Serialize)]
pub struct SearchHit {
    pub score: f64,
    pub scope: String,
    pub file: String,
    pub path: String,
    pub line: usize,
    pub heading: String,
    pub snippet: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub full_section: Option<String>,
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
            // Adjacent transposition (e.g., "deploi" vs "deploy" or "teh" vs "the")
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

fn split_sections(
    scope: &str,
    file: &str,
    full_path: &str,
    content: &str,
) -> Vec<SectionDoc> {
    let mut sections = Vec::new();
    let mut cur_heading = "(top)".to_string();
    let mut cur_start = 1usize;
    let mut cur_lines: Vec<String> = Vec::new();

    let flush = |sections: &mut Vec<SectionDoc>,
                 heading: String,
                 start_line: usize,
                 lines: Vec<String>| {
        if lines.is_empty() {
            return;
        }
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
            start_line,
            lines,
            raw_lower,
            heading_lower,
            file_lower,
            tokens,
            tf,
        });
    };

    for (i, line) in content.lines().enumerate() {
        let trimmed = line.trim_start();
        let is_heading = (trimmed.starts_with("# ")
            || trimmed.starts_with("## ")
            || trimmed.starts_with("### "))
            && trimmed.len() > 2;
        if is_heading {
            if !cur_lines.is_empty() {
                flush(
                    &mut sections,
                    cur_heading,
                    cur_start,
                    std::mem::take(&mut cur_lines),
                );
            }
            cur_heading = trimmed.trim_start_matches('#').trim().to_string();
            cur_start = i + 1;
            cur_lines.push(line.to_string());
        } else {
            cur_lines.push(line.to_string());
        }
    }
    if !cur_lines.is_empty() {
        flush(&mut sections, cur_heading, cur_start, cur_lines);
    }
    sections
}

pub fn run_search(
    query: &str,
    workspace: &Path,
    scope: &str,
    limit: usize,
    expand_top: bool,
) -> Vec<SearchHit> {
    let terms = tokenize(query);
    if terms.is_empty() {
        return Vec::new();
    }
    let phrase = query.trim().to_lowercase();

    let mut files = Vec::new();
    if scope != "global" {
        if let Some(proj_dir) = find_project_memory_dir(workspace, false) {
            files.extend(list_md_files(&proj_dir, "project"));
        }
    }
    if scope != "project" {
        files.extend(list_md_files(&global_memory_dir(), "global"));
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
        return Vec::new();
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

            if eff_tf > 0.0 || file_hit || head_hit {
                matched_terms += 1;
                let doc_freq = df.get(q).copied().unwrap_or(1) as f64;
                let idf = ((n_docs - doc_freq + 0.5) / (doc_freq + 0.5) + 1.0).ln().max(0.2);
                let bm25 = idf * ((eff_tf * (k1 + 1.0)) / (eff_tf + k1 * (1.0 - b + b * (dl / avg_dl))));
                score += bm25 * 3.0;
                if head_hit {
                    score += 4.5;
                }
                if file_hit {
                    score += 3.0;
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
        scored.push((score, idx));
    }

    scored.sort_by(|a, b| b.0.total_cmp(&a.0));
    scored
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

            SearchHit {
                score: (score * 10.0).round() / 10.0,
                scope: doc.scope.clone(),
                file: doc.file.clone(),
                path: doc.full_path.clone(),
                line: doc.start_line + best_offset,
                heading: doc.heading.clone(),
                snippet: compact,
                full_section: if expand_top && rank == 0 {
                    Some(doc.lines.join("\n"))
                } else {
                    None
                },
            }
        })
        .collect()
}
