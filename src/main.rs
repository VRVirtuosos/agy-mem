mod check;
mod config;
mod hooks;
mod install;
mod mcp;
mod paths;
mod savings;
mod search;
mod secrets;
mod sha256;
mod stats;
mod templates;
mod write;

use crate::config::Config;
use crate::paths::{parse_duration_days, resolve_memory_file, unix_now_secs};
use crate::stats::{record_event, StatEvent};
use serde_json::json;
use std::env;
use std::path::PathBuf;
use std::process;

fn print_usage() {
    println!(
        "agy-mem v{} — Fast single-binary local Markdown AI memory engine\n\n\
         Usage:\n  \
           agy-mem install   [--replace-node] [--no-mcp] [--lazy] [--skip-doctor]\n  \
           agy-mem update    [--check] [--force]\n  \
           agy-mem uninstall\n  \
           agy-mem rollback\n  \
           agy-mem clean-cache [--dry-run]\n  \
           agy-mem reindex   [workspace] [--apply]\n  \
           agy-mem scan-secrets [path] [--staged] [--exclude-tests] [--json]\n  \
           agy-mem mcp       (persistent stdio MCP server exposing warm `memory_ops`)\n  \
           agy-mem init      [workspace]\n  \
           agy-mem stats     [workspace] [--json] [--reset]\n  \
           agy-mem savings   [workspace] [--json] [--reset]\n  \
           agy-mem outline   <file> [workspace] [--json]\n  \
           agy-mem read      <file> --section \"<heading>\" [workspace] [--json]\n  \
           agy-mem search    \"<query>\" [workspace] [--scope all|project|global] [--limit 8] [--include-archive] [--json]\n  \
           agy-mem context   \"<query>\" [workspace] [--scope all|project|global] [--limit 5] [--max-chars 1200] [--include-archive] [--json]\n  \
           agy-mem lesson    \"<symptom>\" \"<root cause>\" \"<fix>\" [workspace]\n  \
           agy-mem handoff   [workspace] --status active|idle [--goal \"...\"] [--next \"...\"] [--blockers \"...\"]\n  \
           agy-mem archive   <file|--all> [workspace] [--older-than 90d] [--dry-run]\n  \
           agy-mem check     [workspace] [--json]\n  \
           agy-mem status    [workspace] [--json]\n  \
           agy-mem doctor    [workspace]\n  \
           agy-mem hook      <session-start|secret-guard>\n  \
           agy-mem --version",
        env!("CARGO_PKG_VERSION")
    );
}

struct ParsedArgs {
    pos: Vec<String>,
    json: bool,
    reset: bool,
    replace_node: bool,
    skip_doctor: bool,
    no_mcp: bool,
    lazy: bool,
    include_archive: bool,
    dry_run: bool,
    all: bool,
    check_only: bool,
    force: bool,
    apply: bool,
    staged: bool,
    exclude_tests: bool,
    scope: String,
    limit: usize,
    max_chars: Option<usize>,
    section: Option<String>,
    status: Option<String>,
    goal: Option<String>,
    next_items: Vec<String>,
    blockers: Option<String>,
    older_than: Option<String>,
    workspace: Option<String>,
}

fn parse_flags(args: &[String], default_limit: usize) -> ParsedArgs {
    let mut out = ParsedArgs {
        pos: Vec::new(),
        json: false,
        reset: false,
        replace_node: false,
        skip_doctor: false,
        no_mcp: false,
        lazy: false,
        include_archive: false,
        dry_run: false,
        all: false,
        check_only: false,
        force: false,
        apply: false,
        staged: false,
        exclude_tests: false,
        scope: "all".into(),
        limit: default_limit,
        max_chars: None,
        section: None,
        status: None,
        goal: None,
        next_items: Vec::new(),
        blockers: None,
        older_than: None,
        workspace: None,
    };
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => out.json = true,
            "--reset" | "--reset-stats" => out.reset = true,
            "--replace-node" | "--replace-legacy" => out.replace_node = true,
            "--skip-doctor" => out.skip_doctor = true,
            "--no-mcp" => out.no_mcp = true,
            "--lazy" => out.lazy = true,
            "--include-archive" => out.include_archive = true,
            "--dry-run" => out.dry_run = true,
            "--all" => out.all = true,
            "--check" => out.check_only = true,
            "--force" => out.force = true,
            "--apply" => out.apply = true,
            "--staged" => out.staged = true,
            "--exclude-tests" => out.exclude_tests = true,
            "--scope" => {
                if let Some(val) = args.get(i + 1) {
                    out.scope = val.to_lowercase();
                    i += 1;
                }
            }
            "--limit" => {
                if let Some(val) = args.get(i + 1) {
                    if let Ok(n) = val.parse::<usize>() {
                        out.limit = n.clamp(1, 30);
                    }
                    i += 1;
                }
            }
            "--max-chars" => {
                if let Some(val) = args.get(i + 1) {
                    if let Ok(n) = val.parse::<usize>() {
                        out.max_chars = Some(n.clamp(200, 20_000));
                    }
                    i += 1;
                }
            }
            "--section" | "-s" => {
                if let Some(val) = args.get(i + 1) {
                    out.section = Some(val.clone());
                    i += 1;
                }
            }
            "--status" => {
                if let Some(val) = args.get(i + 1) {
                    out.status = Some(val.clone());
                    i += 1;
                }
            }
            "--goal" => {
                if let Some(val) = args.get(i + 1) {
                    out.goal = Some(val.clone());
                    i += 1;
                }
            }
            "--next" => {
                if let Some(val) = args.get(i + 1) {
                    out.next_items.push(val.clone());
                    i += 1;
                }
            }
            "--blockers" => {
                if let Some(val) = args.get(i + 1) {
                    out.blockers = Some(val.clone());
                    i += 1;
                }
            }
            "--older-than" => {
                if let Some(val) = args.get(i + 1) {
                    out.older_than = Some(val.clone());
                    i += 1;
                }
            }
            "--workspace" | "-w" | "--cwd" => {
                if let Some(val) = args.get(i + 1) {
                    out.workspace = Some(val.clone());
                    i += 1;
                }
            }
            other => out.pos.push(other.to_string()),
        }
        i += 1;
    }
    out
}

fn resolve_ws(arg: Option<&String>) -> PathBuf {
    match arg {
        Some(s) if !s.trim().is_empty() => PathBuf::from(s),
        _ => env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
    }
}

fn resolve_ws_from(f: &ParsedArgs, pos_idx: usize) -> PathBuf {
    resolve_ws(f.workspace.as_ref().or_else(|| f.pos.get(pos_idx)))
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() {
        print_usage();
        process::exit(1);
    }

    match args[0].as_str() {
        "-v" | "--version" | "version" => {
            println!("agy-mem {}", env!("CARGO_PKG_VERSION"));
        }
        "-h" | "--help" | "help" => {
            print_usage();
        }
        "mcp" => mcp::run_mcp_server(),
        "hook" => match args.get(1).map(String::as_str) {
            Some("session-start") => hooks::handle_session_start(),
            Some("secret-guard") => hooks::handle_secret_guard(),
            _ => print!("{{}}"),
        },
        "install" => {
            let f = parse_flags(&args[1..], 8);
            if let Err(e) = install::cmd_install(f.replace_node, f.skip_doctor, f.no_mcp, f.lazy) {
                eprintln!("ERROR: {e}");
                process::exit(1);
            }
        }
        "uninstall" => {
            if let Err(e) = install::cmd_uninstall() {
                eprintln!("ERROR: {e}");
                process::exit(1);
            }
        }
        "rollback" => {
            if let Err(e) = install::cmd_rollback() {
                eprintln!("ERROR: {e}");
                process::exit(1);
            }
        }
        "clean-cache" => {
            let f = parse_flags(&args[1..], 8);
            match install::cmd_clean_cache(f.dry_run) {
                Ok(msg) => println!("{msg}"),
                Err(e) => {
                    eprintln!("ERROR: {e}");
                    process::exit(1);
                }
            }
        }
        "update" => {
            let f = parse_flags(&args[1..], 8);
            match install::cmd_update(f.check_only, f.force) {
                Ok(msg) => println!("{msg}"),
                Err(e) => {
                    eprintln!("ERROR: {e}");
                    process::exit(1);
                }
            }
        }
        "reindex" => {
            let f = parse_flags(&args[1..], 8);
            let ws = resolve_ws_from(&f, 0);
            match write::cmd_reindex(&ws, !f.apply) {
                Ok(msg) => println!("{msg}"),
                Err(e) => {
                    eprintln!("ERROR: {e}");
                    process::exit(1);
                }
            }
        }
        "scan-secrets" => {
            let f = parse_flags(&args[1..], 8);
            let target = resolve_ws_from(&f, 0);
            match secrets::cmd_scan_secrets(&target, f.staged, f.exclude_tests, f.json) {
                Ok((clean, msg)) => {
                    println!("{msg}");
                    if !clean {
                        process::exit(1);
                    }
                }
                Err(e) => {
                    eprintln!("ERROR: {e}");
                    process::exit(1);
                }
            }
        }
        "init" => {
            let f = parse_flags(&args[1..], 8);
            let ws = resolve_ws_from(&f, 0);
            if let Err(e) = install::cmd_init(&ws) {
                eprintln!("ERROR: {e}");
                process::exit(1);
            }
        }
        "savings" | "stats" => {
            let f = parse_flags(&args[1..], 8);
            if f.reset {
                match stats::reset_stats() {
                    Ok(()) => {
                        println!("Live cumulative stats ledger reset.");
                        return;
                    }
                    Err(e) => {
                        eprintln!("ERROR: {e}");
                        process::exit(1);
                    }
                }
            }
            let ws = resolve_ws_from(&f, 0);
            let report = savings::compute_savings(&ws);
            if f.json {
                println!("{}", serde_json::to_string_pretty(&report).unwrap_or_default());
            } else {
                savings::print_savings_report(&report);
            }
        }
        "outline" => {
            let f = parse_flags(&args[1..], 8);
            let Some(file_arg) = f.pos.first() else {
                eprintln!("Usage: agy-mem outline <file> [workspace] [--json]");
                process::exit(1);
            };
            let ws = resolve_ws_from(&f, 1);
            let Some(mf) = resolve_memory_file(file_arg, &ws) else {
                eprintln!("ERROR: Memory file not found: {file_arg}");
                process::exit(1);
            };
            match search::outline_file(&mf) {
                Ok(res) => {
                    if f.json {
                        println!("{}", serde_json::to_string_pretty(&res).unwrap_or_default());
                    } else {
                        println!(
                            "[{}] {} ({} lines, ~{} est. tokens)",
                            res.scope, res.file, res.total_lines, res.total_est_tokens
                        );
                        if !res.links.is_empty() {
                            println!("Links: {}", res.links.join(", "));
                        }
                        for s in &res.sections {
                            let hashes = if s.level == 0 {
                                String::new()
                            } else {
                                format!("{} ", "#".repeat(s.level))
                            };
                            println!(
                                "  L{:<3}-L{:<3} {}{} ({} lines, ~{} tok)",
                                s.start_line, s.end_line, hashes, s.heading, s.lines, s.est_tokens
                            );
                        }
                    }
                }
                Err(e) => {
                    eprintln!("ERROR: {e}");
                    process::exit(1);
                }
            }
        }
        "read" => {
            let f = parse_flags(&args[1..], 8);
            let Some(file_arg) = f.pos.first() else {
                eprintln!("Usage: agy-mem read <file> --section \"<heading>\" [workspace] [--json]");
                process::exit(1);
            };
            let Some(sec_query) = f.section.as_deref() else {
                eprintln!(
                    "ERROR: Missing `--section \"<heading>\"`. Use `agy-mem outline {file_arg}` to list headings."
                );
                process::exit(1);
            };
            let ws = resolve_ws_from(&f, 1);
            let Some(mf) = resolve_memory_file(file_arg, &ws) else {
                eprintln!("ERROR: Memory file not found: {file_arg}");
                process::exit(1);
            };
            match search::read_section(&mf, sec_query) {
                Ok(res) => {
                    let saved_b = res
                        .stats
                        .full_chars
                        .saturating_sub(res.stats.returned_chars) as u64;
                    record_event(&StatEvent {
                        ts: unix_now_secs(),
                        tool: "read_section".into(),
                        calls: 1,
                        logical_ops: 1,
                        saved_bytes: saved_b,
                        ..Default::default()
                    });
                    if f.json {
                        println!("{}", serde_json::to_string_pretty(&res).unwrap_or_default());
                    } else {
                        println!(
                            "--- [{}] {} L{}-L{} ({}) ---\n{}",
                            res.scope, res.file, res.start_line, res.end_line, res.heading, res.content
                        );
                        if !res.related.is_empty() {
                            println!("\nRelated: {}", res.related.join(", "));
                        }
                        println!(
                            "[Tokens: ~{} est. tok vs ~{} full file | saved ~{} tok ({:.1}%)]",
                            res.stats.returned_tokens,
                            res.stats.full_tokens,
                            res.stats.saved_tokens,
                            res.stats.saved_pct
                        );
                    }
                }
                Err(e) => {
                    eprintln!("ERROR: {e}");
                    process::exit(1);
                }
            }
        }
        "search" | "context" => {
            let expand_top = args[0] == "context";
            let f = parse_flags(&args[1..], if expand_top { 5 } else { 8 });
            let Some(query) = f.pos.first() else {
                eprintln!("Usage: agy-mem {} \"<query>\" [workspace]", args[0]);
                process::exit(1);
            };
            let ws = resolve_ws_from(&f, 1);
            let cfg = Config::load();
            let eff_max_chars = if expand_top {
                Some(f.max_chars.unwrap_or(cfg.default_context_max_chars))
            } else {
                None
            };
            let outcome = search::run_search(
                query,
                &ws,
                &f.scope,
                f.limit,
                expand_top,
                f.include_archive,
                eff_max_chars,
            );
            if let Some(ref st) = outcome.stats {
                record_event(&StatEvent {
                    ts: unix_now_secs(),
                    tool: "context".into(),
                    calls: 1,
                    logical_ops: 1,
                    saved_bytes: st.full_chars.saturating_sub(st.returned_chars) as u64,
                    ..Default::default()
                });
            }
            if f.json {
                let payload = json!({
                    "ok": true,
                    "query": query,
                    "total": outcome.hits.len(),
                    "results": outcome.hits,
                    "stats": outcome.stats
                });
                println!("{}", serde_json::to_string_pretty(&payload).unwrap_or_default());
            } else if outcome.hits.is_empty() {
                println!("No memory matches for \"{query}\".");
            } else {
                for h in &outcome.hits {
                    println!(
                        "[{:.1}] ({}) {}:{}-{} | {}",
                        h.score, h.scope, h.file, h.line, h.end_line, h.heading
                    );
                    println!("    {}", h.snippet);
                }
                if expand_top {
                    if let Some(first) = outcome.hits.first() {
                        if let Some(full) = first.full_section.as_deref() {
                            println!("\n--- Top Match ({}) ---\n{full}", first.file);
                        }
                        if !first.related.is_empty() {
                            println!("\nRelated: {}", first.related.join(", "));
                        }
                        if let Some(ref st) = outcome.stats {
                            println!(
                                "[Tokens: ~{} est. tok vs ~{} full file | saved ~{} tok ({:.1}%)]",
                                st.returned_tokens, st.full_tokens, st.saved_tokens, st.saved_pct
                            );
                        }
                    }
                }
            }
        }
        "lesson" => {
            let f = parse_flags(&args[1..], 8);
            if f.pos.len() < 3 {
                eprintln!(
                    "Usage: agy-mem lesson \"<symptom>\" \"<root cause>\" \"<fix>\" [workspace]"
                );
                process::exit(1);
            }
            let ws = resolve_ws_from(&f, 3);
            match write::cmd_lesson(&f.pos[0], &f.pos[1], &f.pos[2], &ws) {
                Ok(msg) => println!("{msg}"),
                Err(e) => {
                    eprintln!("ERROR: {e}");
                    process::exit(1);
                }
            }
        }
        "handoff" => {
            let f = parse_flags(&args[1..], 8);
            let Some(status) = f.status.as_deref() else {
                eprintln!("Usage: agy-mem handoff [workspace] --status active|idle [--goal \"...\"] [--next \"...\"] [--blockers \"...\"]");
                process::exit(1);
            };
            let ws = resolve_ws_from(&f, 0);
            match write::cmd_handoff(
                &ws,
                status,
                f.goal.as_deref(),
                &f.next_items,
                f.blockers.as_deref(),
            ) {
                Ok(msg) => println!("{msg}"),
                Err(e) => {
                    eprintln!("ERROR: {e}");
                    process::exit(1);
                }
            }
        }
        "archive" => {
            let f = parse_flags(&args[1..], 8);
            let older_spec = f.older_than.as_deref().unwrap_or("90d");
            let Some(older_days) = parse_duration_days(older_spec) else {
                eprintln!("ERROR: Invalid --older-than value \"{older_spec}\" (examples: 90d, 30d, 6m, 1y)");
                process::exit(1);
            };
            let (target_file, ws) = if f.all {
                (None, resolve_ws_from(&f, 0))
            } else {
                (f.pos.first().map(String::as_str), resolve_ws_from(&f, 1))
            };
            match write::cmd_archive(target_file, f.all, &ws, older_days, f.dry_run) {
                Ok(msg) => println!("{msg}"),
                Err(e) => {
                    eprintln!("ERROR: {e}");
                    process::exit(1);
                }
            }
        }
        "check" | "status" => {
            let f = parse_flags(&args[1..], 8);
            let ws = resolve_ws_from(&f, 0);
            let report = check::run_check(&ws);
            if f.json {
                println!("{}", serde_json::to_string_pretty(&report).unwrap_or_default());
            } else {
                let errs = report.issues.iter().filter(|i| i.severity == "error").count();
                let warns = report.issues.len() - errs;
                println!(
                    "Memory Check: {} file(s) scanned | {errs} error(s) | {warns} warning(s)",
                    report.files.len()
                );
                for s in &report.files {
                    println!("  [{}] {:<32} {:>3} / {} lines", s.scope, s.file, s.lines, s.cap);
                }
                for iss in &report.issues {
                    println!(
                        "  {} [{}] {}",
                        iss.severity.to_uppercase(),
                        iss.scope,
                        iss.msg
                    );
                }
            }
            if !report.ok {
                process::exit(1);
            }
        }
        "doctor" => {
            let f = parse_flags(&args[1..], 8);
            let ws = resolve_ws_from(&f, 0);
            if !ws.is_dir() {
                eprintln!(
                    "ERROR: Workspace directory not found: {} (usage: agy-mem doctor [workspace] or --workspace <dir>)",
                    ws.display()
                );
                process::exit(1);
            }
            if !install::cmd_doctor(&ws) {
                process::exit(1);
            }
        }
        other => {
            eprintln!("Unknown command: {other}");
            print_usage();
            process::exit(1);
        }
    }
}
