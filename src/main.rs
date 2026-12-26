mod check;
mod hooks;
mod install;
mod paths;
mod search;
mod secrets;
mod templates;

use serde_json::json;
use std::env;
use std::path::PathBuf;
use std::process;

fn print_usage() {
    println!(
        "agy-mem v{} — Fast single-binary local Markdown AI memory engine\n\n\
         Usage:\n  \
           agy-mem install   [--replace-node] [--skip-doctor]\n  \
           agy-mem uninstall\n  \
           agy-mem init      [workspace]\n  \
           agy-mem search    \"<query>\" [workspace] [--scope all|project|global] [--limit 8] [--json]\n  \
           agy-mem context   \"<query>\" [workspace] [--scope all|project|global] [--limit 5] [--json]\n  \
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
    replace_node: bool,
    skip_doctor: bool,
    scope: String,
    limit: usize,
}

fn parse_flags(args: &[String], default_limit: usize) -> ParsedArgs {
    let mut out = ParsedArgs {
        pos: Vec::new(),
        json: false,
        replace_node: false,
        skip_doctor: false,
        scope: "all".into(),
        limit: default_limit,
    };
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => out.json = true,
            "--replace-node" => out.replace_node = true,
            "--skip-doctor" => out.skip_doctor = true,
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
        "hook" => match args.get(1).map(String::as_str) {
            Some("session-start") => hooks::handle_session_start(),
            Some("secret-guard") => hooks::handle_secret_guard(),
            _ => {
                print!("{{}}");
            }
        },
        "install" => {
            let f = parse_flags(&args[1..], 8);
            if let Err(e) = install::cmd_install(f.replace_node, f.skip_doctor) {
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
        "init" => {
            let f = parse_flags(&args[1..], 8);
            let ws = resolve_ws(f.pos.first());
            if let Err(e) = install::cmd_init(&ws) {
                eprintln!("ERROR: {e}");
                process::exit(1);
            }
        }
        "search" | "context" => {
            let expand_top = args[0] == "context";
            let f = parse_flags(&args[1..], if expand_top { 5 } else { 8 });
            let Some(query) = f.pos.first() else {
                eprintln!("Usage: agy-mem {} \"<query>\" [workspace]", args[0]);
                process::exit(1);
            };
            let ws = resolve_ws(f.pos.get(1));
            let hits = search::run_search(query, &ws, &f.scope, f.limit, expand_top);
            if f.json {
                let payload = json!({
                    "ok": true,
                    "query": query,
                    "total": hits.len(),
                    "results": hits
                });
                println!("{}", serde_json::to_string_pretty(&payload).unwrap_or_default());
            } else if hits.is_empty() {
                println!("No memory matches for \"{query}\".");
            } else {
                for h in &hits {
                    println!("[{:.1}] ({}) {}:{} | {}", h.score, h.scope, h.file, h.line, h.heading);
                    println!("    {}", h.snippet);
                }
                if expand_top {
                    if let Some(full) = hits.first().and_then(|h| h.full_section.as_deref()) {
                        println!("\n--- Top Match ({}) ---\n{full}", hits[0].file);
                    }
                }
            }
        }
        "check" | "status" => {
            let f = parse_flags(&args[1..], 8);
            let ws = resolve_ws(f.pos.first());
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
            let ws = resolve_ws(f.pos.first());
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
