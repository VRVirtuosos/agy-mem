use crate::config::Config;
use crate::paths::{
    atomic_write_str, cache_dir, read_clean, stats_base_path, stats_log_path, unix_now_secs,
};
use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::Write;

const COMPACT_LOG_THRESHOLD_BYTES: u64 = 256 * 1024;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StatEvent {
    pub ts: u64,
    pub tool: String,
    #[serde(default)]
    pub calls: u64,
    #[serde(default)]
    pub logical_ops: u64,
    #[serde(default)]
    pub saved_bytes: u64,
    #[serde(default)]
    pub spilled_bytes: u64,
    #[serde(default)]
    pub ps_spawns_avoided: u64,
    #[serde(default)]
    pub secrets_blocked: u64,
}

impl StatEvent {
    pub fn secret_blocked(tool: &str) -> Self {
        Self {
            ts: unix_now_secs(),
            tool: tool.to_string(),
            secrets_blocked: 1,
            ..Default::default()
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CumulativeStats {
    pub total_calls: u64,
    pub total_logical_ops: u64,
    pub tier2_reviews_avoided: u64,
    pub saved_bytes: u64,
    pub saved_est_tokens: u64,
    pub spilled_bytes_offloaded: u64,
    pub spilled_est_tokens: u64,
    pub ps_spawns_avoided: u64,
    pub est_seconds_saved: f64,
    pub secrets_blocked: u64,
}

impl CumulativeStats {
    fn apply(&mut self, ev: &StatEvent) {
        self.total_calls += ev.calls;
        self.total_logical_ops += ev.logical_ops;
        self.tier2_reviews_avoided += ev.logical_ops.saturating_sub(ev.calls);
        self.saved_bytes += ev.saved_bytes;
        self.spilled_bytes_offloaded += ev.spilled_bytes;
        self.ps_spawns_avoided += ev.ps_spawns_avoided;
        self.secrets_blocked += ev.secrets_blocked;
    }

    fn finalize_derived(&mut self) {
        self.saved_est_tokens = (self.saved_bytes as usize).div_ceil(4) as u64;
        self.spilled_est_tokens = (self.spilled_bytes_offloaded as usize).div_ceil(4) as u64;
        let secs =
            (self.tier2_reviews_avoided as f64) * 1.40 + (self.ps_spawns_avoided as f64) * 0.45;
        self.est_seconds_saved = (secs * 10.0).round() / 10.0;
    }
}

/// Appends one compact NDJSON delta to `~/.gemini/cache/agy-mem/stats.jsonl` when `enabled` is true.
/// Never called from `SessionStart` (which remains 100% read-only).
pub fn record_event_if(enabled: bool, ev: &StatEvent) {
    if !enabled {
        return;
    }
    let dir = cache_dir();
    if fs::create_dir_all(&dir).is_err() {
        return;
    }
    let Ok(line) = serde_json::to_string(ev) else {
        return;
    };
    let path = stats_log_path();
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(f, "{line}");
    }
}

/// Convenience wrapper for callers that haven't already loaded `Config`.
pub fn record_event(ev: &StatEvent) {
    let cfg = Config::load();
    record_event_if(cfg.stats_tracking, ev);
}

fn apply_log_lines(agg: &mut CumulativeStats, raw_log: &str) {
    for line in raw_log.lines() {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        if let Ok(ev) = serde_json::from_str::<StatEvent>(t) {
            agg.apply(&ev);
        }
    }
}

pub fn load_cumulative_stats() -> CumulativeStats {
    let base_path = stats_base_path();
    let log_path = stats_log_path();

    let mut agg: CumulativeStats = read_clean(&base_path)
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();

    // Lock-free atomic compaction: rotate active log to a unique `.compact.<pid>.<ts>` file
    // before merging so concurrent writers appending to `stats.jsonl` never lose events!
    let should_compact = fs::metadata(&log_path)
        .map(|m| m.len() > COMPACT_LOG_THRESHOLD_BYTES)
        .unwrap_or(false);
    if should_compact {
        let compact_path = cache_dir().join(format!(
            "stats.compact.{}.{}.jsonl",
            std::process::id(),
            unix_now_secs()
        ));
        if fs::rename(&log_path, &compact_path).is_ok() {
            if let Some(raw_compact) = read_clean(&compact_path) {
                apply_log_lines(&mut agg, &raw_compact);
            }
            agg.finalize_derived();
            if let Ok(json_base) = serde_json::to_string_pretty(&agg) {
                if atomic_write_str(&base_path, &json_base).is_ok() {
                    let _ = fs::remove_file(&compact_path);
                }
            }
        }
    }

    if let Some(raw_log) = read_clean(&log_path) {
        apply_log_lines(&mut agg, &raw_log);
    }
    agg.finalize_derived();
    agg
}

pub fn reset_stats() -> Result<(), String> {
    let base = stats_base_path();
    let log = stats_log_path();
    if base.exists() {
        fs::remove_file(&base).map_err(|e| format!("Failed removing {}: {e}", base.display()))?;
    }
    if log.exists() {
        fs::remove_file(&log).map_err(|e| format!("Failed removing {}: {e}", log.display()))?;
    }
    Ok(())
}
