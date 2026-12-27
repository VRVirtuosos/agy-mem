use crate::check::run_check;
use crate::config::Config;
use crate::install::cmd_init_msg;
use crate::paths::{
    enforce_inline_cap, parse_duration_days, resolve_memory_file, unix_now_secs,
};
use crate::savings::{compute_savings, format_savings_report};
use crate::search::{outline_file, read_section, run_search};
use crate::stats::{record_event_if, reset_stats, StatEvent};
use crate::write::{cmd_archive, cmd_handoff, cmd_lesson, cmd_reindex};
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::{json, Value};
use std::env;
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

const SUPPORTED_VERSIONS: &[&str] = &["2024-11-05", "2025-03-26", "2025-06-18", "2025-11-25"];
const DEFAULT_VERSION: &str = "2025-03-26";
const MAX_MCP_MESSAGE_BYTES: usize = 16 * 1024 * 1024;
const MAX_MCP_HEADER_LINE_BYTES: usize = 16 * 1024;

/// Returns razor-tight single-tool MCP JSON schema (`<= 1,000 B`, ~165-190 est. tokens).
pub fn mcp_tool_definitions() -> Value {
    json!([
        {
            "name": "memory_ops",
            "description": "Batch 1-10 warm memory actions (zero PowerShell). ops:[{action,file?,section?,query?,symptom?,cause?,fix?,status?,goal?,next?,blockers?,olderThan?,dryRun?,all?,reset?}]. Actions: savings|stats, outline, read_section, context, search, lesson, handoff, archive, reindex, check, init. Keep single small reads on built-in read_file.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "cwd": { "type": "string" },
                    "ops": { "type": "array", "items": { "type": "object" } },
                    "maxBytes": { "type": "integer" },
                    "toolSummary": { "type": "string" }
                },
                "required": ["ops"]
            }
        }
    ])
}

pub fn mcp_schema_byte_size() -> usize {
    serde_json::to_string(&mcp_tool_definitions())
        .map(|s| s.len())
        .unwrap_or(0)
}

fn parse_vec_or_json_string<T: DeserializeOwned>(val: Option<&Value>) -> Result<Vec<T>, String> {
    match val {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(arr)) => {
            let mut out = Vec::with_capacity(arr.len());
            for item in arr {
                let parsed: T = serde_json::from_value(item.clone())
                    .map_err(|e| format!("Invalid array item: {e}"))?;
                out.push(parsed);
            }
            Ok(out)
        }
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                return Ok(Vec::new());
            }
            serde_json::from_str::<Vec<T>>(trimmed)
                .map_err(|e| format!("Invalid JSON-stringified array: {e}"))
        }
        Some(other) => Err(format!("Expected array or JSON string, got {other}")),
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryOp {
    pub action: String,
    #[serde(default, alias = "path")]
    pub file: Option<String>,
    #[serde(default)]
    pub section: Option<String>,
    #[serde(default, alias = "q")]
    pub query: Option<String>,
    #[serde(default)]
    pub scope: Option<String>,
    #[serde(default)]
    pub include_archive: Option<bool>,
    #[serde(default)]
    pub max_chars: Option<usize>,
    #[serde(default)]
    pub symptom: Option<String>,
    #[serde(default, alias = "rootCause", alias = "root_cause")]
    pub cause: Option<String>,
    #[serde(default)]
    pub fix: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub goal: Option<String>,
    #[serde(
        default,
        deserialize_with = "crate::paths::deserialize_opt_string_or_vec"
    )]
    pub next: Option<Vec<String>>,
    #[serde(default)]
    pub blockers: Option<String>,
    #[serde(default)]
    pub older_than: Option<String>,
    #[serde(default)]
    pub dry_run: Option<bool>,
    #[serde(default)]
    pub all: Option<bool>,
    #[serde(default)]
    pub reset: Option<bool>,
}

pub fn run_memory_ops(
    cwd: &Path,
    ops: &[MemoryOp],
    max_bytes_override: Option<usize>,
) -> (bool, String) {
    let cfg = Config::load();
    let max_bytes = max_bytes_override
        .unwrap_or(cfg.max_output_bytes)
        .clamp(1500, 32_000);
    let capped: Vec<&MemoryOp> = ops.iter().take(10).collect();
    if capped.is_empty() {
        return (false, "ERROR: `ops` array cannot be empty.".into());
    }

    let mut full_out = String::new();
    let mut all_ok = true;
    let mut saved_bytes = 0usize;

    for (idx, op) in capped.iter().enumerate() {
        let act = op.action.trim().to_lowercase();
        full_out.push_str(&format!("=== Op{} [{}] ===\n", idx + 1, act));
        match act.as_str() {
            "savings" | "stats" => {
                if op.reset.unwrap_or(false) {
                    match reset_stats() {
                        Ok(()) => full_out.push_str("Live cumulative stats ledger reset.\n"),
                        Err(e) => {
                            all_ok = false;
                            full_out.push_str(&format!("ERROR: {e}\n"));
                        }
                    }
                } else {
                    let rep = compute_savings(cwd);
                    full_out.push_str(&format_savings_report(&rep));
                }
            }
            "outline" => {
                let Some(file) = op.file.as_deref() else {
                    all_ok = false;
                    full_out.push_str("ERROR: missing `file`\n");
                    continue;
                };
                match resolve_memory_file(file, cwd)
                    .ok_or_else(|| format!("Memory file not found: {file}"))
                    .and_then(|mf| outline_file(&mf))
                {
                    Ok(res) => {
                        full_out.push_str(&format!(
                            "[{}] {} ({} lines, ~{} tok)\n",
                            res.scope, res.file, res.total_lines, res.total_est_tokens
                        ));
                        for s in &res.sections {
                            full_out.push_str(&format!(
                                "  L{:<3}-L{:<3} {} ({} lines, ~{} tok)\n",
                                s.start_line, s.end_line, s.heading, s.lines, s.est_tokens
                            ));
                        }
                    }
                    Err(e) => {
                        all_ok = false;
                        full_out.push_str(&format!("ERROR: {e}\n"));
                    }
                }
            }
            "read_section" | "read" => {
                let (Some(file), Some(sec)) = (op.file.as_deref(), op.section.as_deref()) else {
                    all_ok = false;
                    full_out.push_str("ERROR: `read_section` requires `file` and `section`\n");
                    continue;
                };
                match resolve_memory_file(file, cwd)
                    .ok_or_else(|| format!("Memory file not found: {file}"))
                    .and_then(|mf| read_section(&mf, sec))
                {
                    Ok(res) => {
                        saved_bytes += res
                            .stats
                            .full_chars
                            .saturating_sub(res.stats.returned_chars);
                        full_out.push_str(&format!(
                            "--- [{}] {} L{}-L{} ({}) ---\n{}\n",
                            res.scope, res.file, res.start_line, res.end_line, res.heading, res.content
                        ));
                        if !res.related.is_empty() {
                            full_out.push_str(&format!("Related: {}\n", res.related.join(", ")));
                        }
                        full_out.push_str(&format!(
                            "[Tokens: ~{} vs ~{} full (-{:.1}%)]\n",
                            res.stats.returned_tokens, res.stats.full_tokens, res.stats.saved_pct
                        ));
                    }
                    Err(e) => {
                        all_ok = false;
                        full_out.push_str(&format!("ERROR: {e}\n"));
                    }
                }
            }
            "search" | "context" => {
                let Some(q) = op.query.as_deref().filter(|s| !s.trim().is_empty()) else {
                    all_ok = false;
                    full_out.push_str("ERROR: missing `query`\n");
                    continue;
                };
                let expand = act == "context";
                let scope = op.scope.as_deref().unwrap_or("all");
                let inc_arch = op.include_archive.unwrap_or(false);
                let eff_max = if expand {
                    Some(op.max_chars.unwrap_or(cfg.default_context_max_chars))
                } else {
                    None
                };
                let outcome = run_search(q, cwd, scope, 6, expand, inc_arch, eff_max);
                if outcome.hits.is_empty() {
                    full_out.push_str("  (no matches)\n");
                } else {
                    for h in &outcome.hits {
                        full_out.push_str(&format!(
                            "  [{:.1}] ({}) {}:{}-{} | {} — {}\n",
                            h.score, h.scope, h.file, h.line, h.end_line, h.heading, h.snippet
                        ));
                    }
                    if let Some(first) = outcome.hits.first() {
                        if let Some(ref full) = first.full_section {
                            full_out.push_str(&format!("\n--- Top Match ({}) ---\n{full}\n", first.file));
                        }
                        if !first.related.is_empty() {
                            full_out.push_str(&format!("Related: {}\n", first.related.join(", ")));
                        }
                    }
                    if let Some(ref st) = outcome.stats {
                        saved_bytes += st.full_chars.saturating_sub(st.returned_chars);
                        full_out.push_str(&format!(
                            "[Tokens: ~{} vs ~{} full (-{:.1}%)]\n",
                            st.returned_tokens, st.full_tokens, st.saved_pct
                        ));
                    }
                }
            }
            "lesson" => {
                let (Some(sym), Some(cause), Some(fix)) = (
                    op.symptom.as_deref(),
                    op.cause.as_deref(),
                    op.fix.as_deref(),
                ) else {
                    all_ok = false;
                    full_out.push_str("ERROR: `lesson` requires `symptom`, `cause`, `fix`\n");
                    continue;
                };
                match cmd_lesson(sym, cause, fix, cwd) {
                    Ok(msg) => full_out.push_str(&format!("{msg}\n")),
                    Err(e) => {
                        all_ok = false;
                        full_out.push_str(&format!("ERROR: {e}\n"));
                    }
                }
            }
            "handoff" => {
                let status = op.status.as_deref().unwrap_or("active");
                let next = op.next.clone().unwrap_or_default();
                match cmd_handoff(
                    cwd,
                    status,
                    op.goal.as_deref(),
                    &next,
                    op.blockers.as_deref(),
                ) {
                    Ok(msg) => full_out.push_str(&format!("{msg}\n")),
                    Err(e) => {
                        all_ok = false;
                        full_out.push_str(&format!("ERROR: {e}\n"));
                    }
                }
            }
            "archive" => {
                let older_spec = op.older_than.as_deref().unwrap_or("90d");
                let Some(days) = parse_duration_days(older_spec) else {
                    all_ok = false;
                    full_out.push_str(&format!("ERROR: invalid olderThan `{older_spec}`\n"));
                    continue;
                };
                let all_flag = op.all.unwrap_or(op.file.is_none());
                let dry = op.dry_run.unwrap_or(false);
                match cmd_archive(op.file.as_deref(), all_flag, cwd, days, dry) {
                    Ok(msg) => full_out.push_str(&format!("{msg}\n")),
                    Err(e) => {
                        all_ok = false;
                        full_out.push_str(&format!("ERROR: {e}\n"));
                    }
                }
            }
            "reindex" => {
                let dry = op.dry_run.unwrap_or(true);
                match cmd_reindex(cwd, dry) {
                    Ok(msg) => full_out.push_str(&format!("{msg}\n")),
                    Err(e) => {
                        all_ok = false;
                        full_out.push_str(&format!("ERROR: {e}\n"));
                    }
                }
            }
            "check" | "status" => {
                let rep = run_check(cwd);
                let errs = rep.issues.iter().filter(|i| i.severity == "error").count();
                let warns = rep.issues.len() - errs;
                full_out.push_str(&format!(
                    "Memory Check: {} file(s) | {errs} error(s) | {warns} warning(s)\n",
                    rep.files.len()
                ));
                for iss in &rep.issues {
                    full_out.push_str(&format!(
                        "  {} [{}] {}\n",
                        iss.severity.to_uppercase(),
                        iss.scope,
                        iss.msg
                    ));
                }
                if !rep.ok {
                    all_ok = false;
                }
            }
            "init" => match cmd_init_msg(cwd) {
                Ok(msg) => full_out.push_str(&format!("{msg}\n")),
                Err(e) => {
                    all_ok = false;
                    full_out.push_str(&format!("ERROR: {e}\n"));
                }
            },
            other => {
                all_ok = false;
                full_out.push_str(&format!("ERROR: unknown memory action `{other}`\n"));
            }
        }
        full_out.push('\n');
    }

    let (inline, spilled_bytes) =
        enforce_inline_cap("memory_ops", &full_out, max_bytes, cfg.enable_spill);

    let ps_avoided = if cfg!(windows) {
        capped.len() as u64
    } else {
        0
    };
    record_event_if(
        cfg.stats_tracking,
        &StatEvent {
            ts: unix_now_secs(),
            tool: "memory_ops".into(),
            calls: 1,
            logical_ops: capped.len() as u64,
            saved_bytes: saved_bytes as u64,
            spilled_bytes: spilled_bytes as u64,
            ps_spawns_avoided: ps_avoided,
            ..Default::default()
        },
    );

    (all_ok, inline)
}

#[derive(Clone, Copy)]
enum Framing {
    ContentLength,
    Ndjson,
}

enum ReadError {
    Io,
    Parse(String),
    FatalOversize(String, Framing),
}

fn read_bounded_line<R: BufRead>(reader: &mut R, limit: usize) -> Result<Option<String>, ReadError> {
    let mut buf: Vec<u8> = Vec::new();
    loop {
        let avail = reader.fill_buf().map_err(|_| ReadError::Io)?;
        if avail.is_empty() {
            if buf.is_empty() {
                return Ok(None);
            }
            break;
        }
        if let Some(pos) = avail.iter().position(|&b| b == b'\n') {
            let take = pos + 1;
            if buf.len() + take > limit {
                reader.consume(take);
                return Err(ReadError::FatalOversize(
                    format!("MCP line exceeded {limit} byte limit"),
                    Framing::Ndjson,
                ));
            }
            buf.extend_from_slice(&avail[..take]);
            reader.consume(take);
            break;
        } else {
            let len = avail.len();
            if buf.len() + len > limit {
                reader.consume(len);
                return Err(ReadError::FatalOversize(
                    format!("MCP line exceeded {limit} byte limit"),
                    Framing::Ndjson,
                ));
            }
            buf.extend_from_slice(avail);
            reader.consume(len);
        }
    }
    String::from_utf8(buf)
        .map(Some)
        .map_err(|e| ReadError::Parse(format!("Invalid UTF-8: {e}")))
}

fn read_mcp_message<R: BufRead>(reader: &mut R) -> Result<Option<(Value, Framing)>, ReadError> {
    loop {
        let Some(line) = read_bounded_line(reader, MAX_MCP_MESSAGE_BYTES)? else {
            return Ok(None);
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.starts_with('{') {
            let val: Value =
                serde_json::from_str(trimmed).map_err(|e| ReadError::Parse(e.to_string()))?;
            return Ok(Some((val, Framing::Ndjson)));
        }
        if trimmed.to_lowercase().starts_with("content-length:") {
            let len_str = trimmed["content-length:".len()..].trim();
            let content_len: usize = len_str
                .parse()
                .map_err(|e| ReadError::FatalOversize(format!("Invalid Content-Length: {e}"), Framing::ContentLength))?;
            if content_len > MAX_MCP_MESSAGE_BYTES {
                return Err(ReadError::FatalOversize(
                    format!("Content-Length {content_len} exceeds {MAX_MCP_MESSAGE_BYTES} byte limit"),
                    Framing::ContentLength,
                ));
            }
            while let Some(hdr) = read_bounded_line(reader, MAX_MCP_HEADER_LINE_BYTES)? {
                if hdr.trim().is_empty() {
                    break;
                }
            }
            let mut body = vec![0u8; content_len];
            reader.read_exact(&mut body).map_err(|_| ReadError::Io)?;
            let val: Value =
                serde_json::from_slice(&body).map_err(|e| ReadError::Parse(e.to_string()))?;
            return Ok(Some((val, Framing::ContentLength)));
        }
    }
}

fn write_mcp_message<W: Write>(writer: &mut W, msg: &Value, framing: Framing) -> io::Result<()> {
    let payload = serde_json::to_string(msg)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    match framing {
        Framing::ContentLength => {
            write!(writer, "Content-Length: {}\r\n\r\n{}", payload.len(), payload)?;
        }
        Framing::Ndjson => {
            writeln!(writer, "{payload}")?;
        }
    }
    writer.flush()
}

pub fn run_mcp_server() {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut reader = BufReader::new(stdin.lock());
    let mut writer = stdout.lock();
    let default_cwd = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));

    loop {
        let (msg, framing) = match read_mcp_message(&mut reader) {
            Ok(Some(pair)) => pair,
            Ok(None) => break,
            Err(ReadError::Parse(e)) => {
                let err_resp = json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": {
                        "code": -32700,
                        "message": format!("Parse error: {e}")
                    }
                });
                if write_mcp_message(&mut writer, &err_resp, Framing::Ndjson).is_err() {
                    break;
                }
                continue;
            }
            Err(ReadError::FatalOversize(e, err_framing)) => {
                let err_resp = json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": {
                        "code": -32700,
                        "message": format!("Message too large / framing error: {e}")
                    }
                });
                let _ = write_mcp_message(&mut writer, &err_resp, err_framing);
                break;
            }
            Err(ReadError::Io) => break,
        };
        let method = msg.get("method").and_then(|v| v.as_str()).unwrap_or("");
        let id = msg.get("id").cloned();

        if id.is_none() || method.starts_with("notifications/") {
            continue;
        }
        let req_id = id.unwrap();

        let response = match method {
            "initialize" => {
                let requested = msg
                    .get("params")
                    .and_then(|p| p.get("protocolVersion"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim();
                let proto = if SUPPORTED_VERSIONS.contains(&requested) {
                    requested
                } else {
                    DEFAULT_VERSION
                };
                json!({
                    "jsonrpc": "2.0",
                    "id": req_id,
                    "result": {
                        "protocolVersion": proto,
                        "capabilities": { "tools": {} },
                        "serverInfo": {
                            "name": "agy-mem",
                            "version": env!("CARGO_PKG_VERSION")
                        }
                    }
                })
            }
            "ping" => json!({ "jsonrpc": "2.0", "id": req_id, "result": {} }),
            "tools/list" => json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "result": { "tools": mcp_tool_definitions() }
            }),
            "resources/list" => json!({ "jsonrpc": "2.0", "id": req_id, "result": { "resources": [] } }),
            "resources/templates/list" => json!({ "jsonrpc": "2.0", "id": req_id, "result": { "resourceTemplates": [] } }),
            "prompts/list" => json!({ "jsonrpc": "2.0", "id": req_id, "result": { "prompts": [] } }),
            "tools/call" => {
                let params = msg.get("params").cloned().unwrap_or_else(|| json!({}));
                let tool_name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
                let args = params
                    .get("arguments")
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                let cwd = args
                    .get("cwd")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(PathBuf::from)
                    .unwrap_or_else(|| default_cwd.clone());
                let max_bytes = args
                    .get("maxBytes")
                    .and_then(|v| v.as_u64())
                    .map(|n| n as usize);
                let (ok, text) = if tool_name == "memory_ops" {
                    match parse_vec_or_json_string::<MemoryOp>(args.get("ops")) {
                        Ok(ops) => run_memory_ops(&cwd, &ops, max_bytes),
                        Err(e) => (false, format!("ERROR parsing `ops`: {e}")),
                    }
                } else {
                    (false, format!("Unknown tool: {tool_name}"))
                };
                json!({
                    "jsonrpc": "2.0",
                    "id": req_id,
                    "result": {
                        "content": [{ "type": "text", "text": text }],
                        "isError": !ok
                    }
                })
            }
            other => json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "error": { "code": -32601, "message": format!("Method not found: {other}") }
            }),
        };

        if write_mcp_message(&mut writer, &response, framing).is_err() {
            break;
        }
    }
}
