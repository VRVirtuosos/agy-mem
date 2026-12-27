use crate::paths::{global_memory_dir, read_clean};
use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct Config {
    pub inject_format: String,
    pub max_inject_chars: usize,
    pub inject_active: bool,
    pub stale_topic_days: i64,
    pub stale_active_days: i64,
    pub default_context_max_chars: usize,
    pub warnings: Vec<String>,
    pub source_path: Option<PathBuf>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            inject_format: "compact".to_string(),
            max_inject_chars: 3500,
            inject_active: true,
            stale_topic_days: 45,
            stale_active_days: 7,
            default_context_max_chars: 1200,
            warnings: Vec::new(),
            source_path: None,
        }
    }
}

fn strip_inline_comment(raw: &str) -> &str {
    let mut in_single = false;
    let mut in_double = false;
    for (idx, ch) in raw.char_indices() {
        match ch {
            '\'' if !in_double => in_single = !in_single,
            '"' if !in_single => in_double = !in_double,
            '#' if !in_single && !in_double => return &raw[..idx],
            _ => {}
        }
    }
    raw
}

fn unquote(raw: &str) -> String {
    let t = raw.trim();
    if t.len() >= 2
        && ((t.starts_with('"') && t.ends_with('"')) || (t.starts_with('\'') && t.ends_with('\'')))
    {
        t[1..t.len() - 1].to_string()
    } else {
        t.to_string()
    }
}

impl Config {
    /// Loads optional `<global_memory>/config.toml` using a zero-dependency key=value parser.
    /// Never fails or panics — records any syntax/key problems into `warnings`.
    pub fn load() -> Self {
        let mut cfg = Self::default();
        let path = global_memory_dir().join("config.toml");
        let Some(raw) = read_clean(&path) else {
            return cfg;
        };
        cfg.source_path = Some(path);

        for (idx, line) in raw.lines().enumerate() {
            let line_no = idx + 1;
            let cleaned = strip_inline_comment(line).trim();
            if cleaned.is_empty() || cleaned.starts_with('[') {
                continue;
            }
            let Some((k_raw, v_raw)) = cleaned.split_once('=') else {
                cfg.warnings
                    .push(format!("config.toml:{line_no}: expected `key = value`"));
                continue;
            };
            let key = k_raw.trim().to_lowercase();
            let val = unquote(v_raw);

            match key.as_str() {
                "inject_format" => {
                    let low = val.to_lowercase();
                    if low == "compact" || low == "markdown" {
                        cfg.inject_format = low;
                    } else {
                        cfg.warnings.push(format!(
                            "config.toml:{line_no}: inject_format must be \"compact\" or \"markdown\" (got \"{val}\")"
                        ));
                    }
                }
                "max_inject_chars" => match val.parse::<usize>() {
                    Ok(n) => cfg.max_inject_chars = n.clamp(500, 16_000),
                    Err(_) => cfg.warnings.push(format!(
                        "config.toml:{line_no}: max_inject_chars must be an integer (got \"{val}\")"
                    )),
                },
                "inject_active" => match val.to_lowercase().as_str() {
                    "true" | "1" | "yes" => cfg.inject_active = true,
                    "false" | "0" | "no" => cfg.inject_active = false,
                    _ => cfg.warnings.push(format!(
                        "config.toml:{line_no}: inject_active must be true or false (got \"{val}\")"
                    )),
                },
                "stale_topic_days" => match val.parse::<i64>() {
                    Ok(n) => cfg.stale_topic_days = n.clamp(1, 3650),
                    Err(_) => cfg.warnings.push(format!(
                        "config.toml:{line_no}: stale_topic_days must be an integer (got \"{val}\")"
                    )),
                },
                "stale_active_days" => match val.parse::<i64>() {
                    Ok(n) => cfg.stale_active_days = n.clamp(1, 365),
                    Err(_) => cfg.warnings.push(format!(
                        "config.toml:{line_no}: stale_active_days must be an integer (got \"{val}\")"
                    )),
                },
                "default_context_max_chars" => match val.parse::<usize>() {
                    Ok(n) => cfg.default_context_max_chars = n.clamp(200, 12_000),
                    Err(_) => cfg.warnings.push(format!(
                        "config.toml:{line_no}: default_context_max_chars must be an integer (got \"{val}\")"
                    )),
                },
                other => {
                    cfg.warnings.push(format!(
                        "config.toml:{line_no}: unknown setting `{other}`"
                    ));
                }
            }
        }
        cfg
    }
}
