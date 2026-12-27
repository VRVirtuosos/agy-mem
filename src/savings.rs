use crate::hooks::build_session_start_message;
use crate::paths::{
    estimate_tokens, find_project_memory_dir, global_memory_dir, list_md_files, read_clean,
};
use crate::search::split_sections;
use crate::templates;
use serde::Serialize;
use std::path::Path;

const V1_RULES_EST_TOKENS: usize = 390;

#[derive(Debug, Serialize)]
pub struct SizeMetric {
    pub files: usize,
    pub chars: usize,
    pub est_tokens: usize,
}

#[derive(Debug, Serialize)]
pub struct DeltaMetric {
    pub saved_tokens: usize,
    pub saved_pct: f64,
}

#[derive(Debug, Serialize)]
pub struct SectionLookupMetric {
    pub topic_files: usize,
    pub avg_file_tokens: usize,
    pub avg_section_tokens: usize,
    pub saved_per_read_tokens: usize,
    pub saved_per_read_pct: f64,
}

#[derive(Debug, Serialize)]
pub struct RulesMetric {
    pub v1_est_tokens: usize,
    pub v11_chars: usize,
    pub v11_est_tokens: usize,
    pub saved_tokens: usize,
    pub saved_pct: f64,
    pub skill_always_on_tokens: usize,
}

#[derive(Debug, Serialize)]
pub struct SessionProjection {
    pub sessions: usize,
    pub saved_vs_full_dump_tokens: usize,
    pub saved_vs_v1_tokens: usize,
}

#[derive(Debug, Serialize)]
pub struct SavingsReport {
    pub workspace: String,
    pub token_estimator: &'static str,
    pub full_dump: SizeMetric,
    pub raw_index_v1: SizeMetric,
    pub compact_v11: SizeMetric,
    pub startup_saved_vs_full: DeltaMetric,
    pub startup_saved_vs_v1: DeltaMetric,
    pub section_lookup: SectionLookupMetric,
    pub rules_overhead: RulesMetric,
    pub projections: Vec<SessionProjection>,
}

fn pct(saved: usize, base: usize) -> f64 {
    if base == 0 {
        0.0
    } else {
        ((saved as f64 / base as f64) * 1000.0).round() / 10.0
    }
}

pub fn compute_savings(workspace: &Path) -> SavingsReport {
    let mut all_files = list_md_files(&global_memory_dir(), "global");
    if let Some(proj_dir) = find_project_memory_dir(workspace, false) {
        all_files.extend(list_md_files(&proj_dir, "project"));
    }

    let mut total_chars = 0usize;
    let mut topic_files = 0usize;
    let mut topic_total_tokens = 0usize;
    let mut section_count = 0usize;
    let mut section_total_tokens = 0usize;

    for f in &all_files {
        let Some(content) = read_clean(&f.full_path) else {
            continue;
        };
        let c = content.chars().count();
        total_chars += c;

        if f.rel_name != "INDEX.md" && f.rel_name != "ACTIVE.md" && !f.rel_name.starts_with("local/") {
            topic_files += 1;
            topic_total_tokens += estimate_tokens(c);
            let secs = split_sections(
                &f.scope,
                &f.rel_name,
                &f.full_path.to_string_lossy(),
                &content,
            );
            for s in secs {
                let sc: usize = s.lines.iter().map(|l| l.chars().count() + 1).sum();
                section_count += 1;
                section_total_tokens += estimate_tokens(sc);
            }
        }
    }

    let full_tokens = estimate_tokens(total_chars);
    let roots = vec![workspace.to_path_buf()];

    let md_msg = build_session_start_message(&roots, Some("markdown")).unwrap_or_default();
    let md_chars = md_msg.chars().count();
    let md_tokens = estimate_tokens(md_chars);

    let compact_msg = build_session_start_message(&roots, Some("compact")).unwrap_or_default();
    let compact_chars = compact_msg.chars().count();
    let compact_tokens = estimate_tokens(compact_chars);

    let saved_vs_full = full_tokens.saturating_sub(compact_tokens);
    let saved_vs_v1 = md_tokens.saturating_sub(compact_tokens);

    let avg_file_tokens = topic_total_tokens.checked_div(topic_files).unwrap_or(0);
    let avg_section_tokens = section_total_tokens.checked_div(section_count).unwrap_or(0);
    let saved_per_read_tokens = avg_file_tokens.saturating_sub(avg_section_tokens);

    let v11_rules_chars = templates::RULES_AGENTS_MD.chars().count();
    let v11_rules_tokens = estimate_tokens(v11_rules_chars);
    let rules_saved = V1_RULES_EST_TOKENS.saturating_sub(v11_rules_tokens);

    // Assume 2 targeted section reads per session for realistic cumulative projections.
    let per_session_vs_full = saved_vs_full + saved_per_read_tokens.saturating_mul(2);
    let per_session_vs_v1 = saved_vs_v1 + rules_saved + saved_per_read_tokens.saturating_mul(2);

    let projections = [10usize, 50, 100]
        .into_iter()
        .map(|sessions| SessionProjection {
            sessions,
            saved_vs_full_dump_tokens: per_session_vs_full * sessions,
            saved_vs_v1_tokens: per_session_vs_v1 * sessions,
        })
        .collect();

    SavingsReport {
        workspace: workspace.display().to_string(),
        token_estimator: "~4 chars/token (est. tokens)",
        full_dump: SizeMetric {
            files: all_files.len(),
            chars: total_chars,
            est_tokens: full_tokens,
        },
        raw_index_v1: SizeMetric {
            files: all_files.len().min(3),
            chars: md_chars,
            est_tokens: md_tokens,
        },
        compact_v11: SizeMetric {
            files: all_files.len().min(3),
            chars: compact_chars,
            est_tokens: compact_tokens,
        },
        startup_saved_vs_full: DeltaMetric {
            saved_tokens: saved_vs_full,
            saved_pct: pct(saved_vs_full, full_tokens),
        },
        startup_saved_vs_v1: DeltaMetric {
            saved_tokens: saved_vs_v1,
            saved_pct: pct(saved_vs_v1, md_tokens),
        },
        section_lookup: SectionLookupMetric {
            topic_files,
            avg_file_tokens,
            avg_section_tokens,
            saved_per_read_tokens,
            saved_per_read_pct: pct(saved_per_read_tokens, avg_file_tokens),
        },
        rules_overhead: RulesMetric {
            v1_est_tokens: V1_RULES_EST_TOKENS,
            v11_chars: v11_rules_chars,
            v11_est_tokens: v11_rules_tokens,
            saved_tokens: rules_saved,
            saved_pct: pct(rules_saved, V1_RULES_EST_TOKENS),
            skill_always_on_tokens: 0,
        },
        projections,
    }
}

pub fn print_savings_report(r: &SavingsReport) {
    println!("agy-mem v{} — Live Token Savings Report", env!("CARGO_PKG_VERSION"));
    println!("Workspace: {}  (estimator: {})\n", r.workspace, r.token_estimator);

    println!("1. Startup Recall (per new session & subagent):");
    println!(
        "   Full Memory Dump ({} files):  {:>6} chars | ~{:>5} est. tokens",
        r.full_dump.files, r.full_dump.chars, r.full_dump.est_tokens
    );
    println!(
        "   Raw Markdown Index (v1.0):    {:>6} chars | ~{:>5} est. tokens",
        r.raw_index_v1.chars, r.raw_index_v1.est_tokens
    );
    println!(
        "   Compact Wire Format (v1.1):   {:>6} chars | ~{:>5} est. tokens",
        r.compact_v11.chars, r.compact_v11.est_tokens
    );
    println!(
        "   -> Saved vs. Full Dump:       ~{} est. tokens ({:.1}%)",
        r.startup_saved_vs_full.saved_tokens, r.startup_saved_vs_full.saved_pct
    );
    println!(
        "   -> Saved vs. v1.0 Markdown:   ~{} est. tokens ({:.1}%)\n",
        r.startup_saved_vs_v1.saved_tokens, r.startup_saved_vs_v1.saved_pct
    );

    println!("2. Targeted Section Reads (`outline` + `read --section` / `context`):");
    println!(
        "   Avg. full topic file ({} files): ~{} est. tokens",
        r.section_lookup.topic_files, r.section_lookup.avg_file_tokens
    );
    println!(
        "   Avg. single section read:        ~{} est. tokens",
        r.section_lookup.avg_section_tokens
    );
    println!(
        "   -> Saved per lookup:             ~{} est. tokens ({:.1}%)\n",
        r.section_lookup.saved_per_read_tokens, r.section_lookup.saved_per_read_pct
    );

    println!("3. Always-Loaded Plugin Rules Overhead (per session & subagent):");
    println!(
        "   v1.0 rules/AGENTS.md:         ~{} est. tokens",
        r.rules_overhead.v1_est_tokens
    );
    println!(
        "   v1.1 rules/AGENTS.md:         ~{} est. tokens ({} chars; -{} tokens / -{:.1}%)",
        r.rules_overhead.v11_est_tokens,
        r.rules_overhead.v11_chars,
        r.rules_overhead.saved_tokens,
        r.rules_overhead.saved_pct
    );
    println!("   Bundled agy-mem skill:         0 always-on tokens (loads only on demand)\n");

    println!("4. Projected Cumulative Savings (assuming 2 targeted section lookups/session):");
    for p in &r.projections {
        println!(
            "   {:>3} sessions:  ~{:>7} est. tokens saved vs. Full Dump  |  ~{:>6} est. tokens saved vs. v1.0",
            p.sessions, p.saved_vs_full_dump_tokens, p.saved_vs_v1_tokens
        );
    }
}

pub fn startup_savings_oneliner(workspace: &Path) -> Option<String> {
    let r = compute_savings(workspace);
    if r.full_dump.est_tokens == 0 {
        return None;
    }
    Some(format!(
        "~{} est. tok vs ~{} full dump (-{:.1}%) / ~{} v1.0 (-{:.1}%)",
        r.compact_v11.est_tokens,
        r.full_dump.est_tokens,
        r.startup_saved_vs_full.saved_pct,
        r.raw_index_v1.est_tokens,
        r.startup_saved_vs_v1.saved_pct
    ))
}
