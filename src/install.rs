use crate::check::check_store;
use crate::config::Config;
use crate::paths::{gemini_home, global_memory_dir, plugin_install_dir, today_iso};
use crate::savings::startup_savings_oneliner;
use crate::templates;
use serde_json::json;
use std::env;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Instant;

fn bin_filename() -> &'static str {
    if cfg!(windows) {
        "agy-mem.exe"
    } else {
        "agy-mem"
    }
}

pub fn cmd_init(workspace: &Path) -> Result<(), String> {
    let ws = fs::canonicalize(workspace).unwrap_or_else(|_| workspace.to_path_buf());
    let mem_dir = ws.join(".agents").join("memory");
    let proj_name = ws
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "project".into());
    let today = today_iso();

    fs::create_dir_all(&mem_dir).map_err(|e| format!("Failed creating {}: {e}", mem_dir.display()))?;

    let write_if_missing = |name: &str, content: String| -> Result<(), String> {
        let fp = mem_dir.join(name);
        if !fp.exists() {
            fs::write(&fp, content).map_err(|e| format!("Failed writing {}: {e}", fp.display()))?;
        }
        Ok(())
    };

    write_if_missing("INDEX.md", templates::project_index_md(&proj_name, &today))?;
    write_if_missing("ACTIVE.md", templates::project_active_md(&proj_name, &today))?;
    write_if_missing(
        "lessons-and-gotchas.md",
        templates::project_lessons_md(&proj_name, &today),
    )?;

    let gitignore = ws.join(".gitignore");
    let entry = ".agents/memory/local/";
    if gitignore.is_file() {
        let cur = fs::read_to_string(&gitignore).unwrap_or_default();
        if !cur.contains(entry) {
            let mut f = fs::OpenOptions::new()
                .append(true)
                .open(&gitignore)
                .map_err(|e| format!("Failed updating .gitignore: {e}"))?;
            let _ = writeln!(f, "\n# Private machine-local AI memory scratch\n{entry}");
        }
    }

    println!("Initialized project memory at {}", mem_dir.display());
    Ok(())
}

pub fn cmd_install(replace_node: bool, skip_doctor: bool) -> Result<(), String> {
    let plugin_dir = plugin_install_dir();
    let bin_dir = plugin_dir.join("bin");
    let rules_dir = plugin_dir.join("rules");
    let skill_dir = plugin_dir.join("skills").join("agy-mem");
    let target_bin = bin_dir.join(bin_filename());
    let cur_exe = env::current_exe().map_err(|e| format!("Failed resolving current exe: {e}"))?;

    fs::create_dir_all(&bin_dir).map_err(|e| format!("Failed creating {}: {e}", bin_dir.display()))?;
    fs::create_dir_all(&rules_dir).map_err(|e| format!("Failed creating {}: {e}", rules_dir.display()))?;
    fs::create_dir_all(&skill_dir).map_err(|e| format!("Failed creating {}: {e}", skill_dir.display()))?;

    // Copy self into plugin/bin/ (skip if already running from exact target path)
    let same_path = fs::canonicalize(&cur_exe)
        .ok()
        .zip(fs::canonicalize(&target_bin).ok())
        .map(|(a, b)| a == b)
        .unwrap_or(false);
    if !same_path {
        fs::copy(&cur_exe, &target_bin)
            .map_err(|e| format!("Failed copying binary to {}: {e}", target_bin.display()))?;
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&target_bin, fs::Permissions::from_mode(0o755));
    }

    fs::write(plugin_dir.join("plugin.json"), templates::PLUGIN_JSON)
        .map_err(|e| format!("Failed writing plugin.json: {e}"))?;
    fs::write(plugin_dir.join("hooks.json"), templates::hooks_json())
        .map_err(|e| format!("Failed writing hooks.json: {e}"))?;
    fs::write(rules_dir.join("AGENTS.md"), templates::RULES_AGENTS_MD)
        .map_err(|e| format!("Failed writing rules/AGENTS.md: {e}"))?;
    fs::write(skill_dir.join("SKILL.md"), templates::SKILL_AGY_MEM_MD)
        .map_err(|e| format!("Failed writing skills/agy-mem/SKILL.md: {e}"))?;

    println!("Installed plugin -> {}", plugin_dir.display());

    // Handle conflicting Node/legacy plugins cleanly
    let plugins_root = gemini_home().join("config").join("plugins");
    for sibling in ["antigravity-memory-layer", "local-memory"] {
        let sib_dir = plugins_root.join(sibling);
        if sib_dir.exists() {
            if replace_node {
                fs::remove_dir_all(&sib_dir)
                    .map_err(|e| format!("Failed removing {}: {e}", sib_dir.display()))?;
                println!("Removed previous plugin (preventing duplicate hooks) -> {}", sib_dir.display());
            } else {
                println!(
                    "WARNING: Sibling memory plugin detected at {}. Re-run with --replace-node to avoid duplicate SessionStart hooks.",
                    sib_dir.display()
                );
            }
        }
    }

    // Non-destructively seed global memory store
    let global_dir = global_memory_dir();
    fs::create_dir_all(&global_dir)
        .map_err(|e| format!("Failed creating {}: {e}", global_dir.display()))?;
    let today = today_iso();
    let mut seeded = 0usize;
    let mut kept = 0usize;
    for (name, body) in [
        ("INDEX.md", templates::global_index_md(&today)),
        ("preferences.md", templates::global_preferences_md(&today)),
        ("projects-registry.md", templates::global_projects_md(&today)),
    ] {
        let dest = global_dir.join(name);
        if dest.exists() {
            kept += 1;
        } else {
            fs::write(&dest, body).map_err(|e| format!("Failed seeding {}: {e}", dest.display()))?;
            seeded += 1;
        }
    }
    println!(
        "Global memory store -> {} ({seeded} seeded, {kept} existing preserved)",
        global_dir.display()
    );

    // Write Windows helper shim inside global memory folder
    #[cfg(windows)]
    {
        let shim = global_dir.join("agy-mem.cmd");
        let shim_body = format!("@echo off\r\n\"{}\" %*\r\n", target_bin.display());
        let _ = fs::write(&shim, shim_body);
    }

    if !skip_doctor {
        println!();
        let ok = cmd_doctor(&env::current_dir().unwrap_or_else(|_| Path::new(".").to_path_buf()));
        if !ok {
            return Err("Doctor verification failed.".into());
        }
    }

    println!("\nNext: Open any project in Antigravity and start a new chat — compact memory loads automatically in ~3 ms!");
    Ok(())
}

pub fn cmd_uninstall() -> Result<(), String> {
    let plugin_dir = plugin_install_dir();
    if plugin_dir.exists() {
        fs::remove_dir_all(&plugin_dir)
            .map_err(|e| format!("Failed removing {}: {e}", plugin_dir.display()))?;
        println!("Removed plugin: {}", plugin_dir.display());
    } else {
        println!("Plugin not installed at: {}", plugin_dir.display());
    }
    println!(
        "Your Markdown memories were preserved safely at: {}",
        global_memory_dir().display()
    );
    Ok(())
}

fn run_shell_hook(plugin_dir: &Path, command: &str, stdin_json: &str) -> Result<(String, u128), String> {
    let t0 = Instant::now();
    let mut cmd = if cfg!(windows) {
        let mut c = Command::new("cmd");
        c.args(["/c", command]);
        c
    } else {
        let mut c = Command::new("sh");
        c.args(["-c", command]);
        c
    };
    let mut child = cmd
        .current_dir(plugin_dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("spawn failed: {e}"))?;

    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(stdin_json.as_bytes());
    }
    let output = child
        .wait_with_output()
        .map_err(|e| format!("wait failed: {e}"))?;
    let elapsed = t0.elapsed().as_millis();
    if !output.status.success() {
        return Err(format!(
            "exit={:?} stderr={}",
            output.status.code(),
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    Ok((String::from_utf8_lossy(&output.stdout).to_string(), elapsed))
}

pub fn cmd_doctor(workspace: &Path) -> bool {
    let mut failed = false;
    let pass = |lbl: &str, detail: String| println!("  [PASS] {lbl}: {detail}");
    let mut fail = |lbl: &str, detail: String| {
        failed = true;
        println!("  [FAIL] {lbl}: {detail}");
    };

    println!("agy-mem — Doctor (v{})", env!("CARGO_PKG_VERSION"));
    let plugin_dir = plugin_install_dir();
    let target_bin = plugin_dir.join("bin").join(bin_filename());

    if target_bin.is_file() {
        let kb = fs::metadata(&target_bin).map(|m| m.len() / 1024).unwrap_or(0);
        pass("Plugin binary", format!("{} ({kb} KB)", target_bin.display()));
    } else {
        fail("Plugin binary", format!("Missing {} (run `agy-mem install`)", target_bin.display()));
    }

    for mf in ["plugin.json", "hooks.json"] {
        let fp = plugin_dir.join(mf);
        match fs::read_to_string(&fp)
            .ok()
            .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        {
            Some(_) => pass(mf, fp.display().to_string()),
            None => fail(mf, format!("Missing or invalid JSON at {}", fp.display())),
        }
    }

    let skill_fp = plugin_dir.join("skills").join("agy-mem").join("SKILL.md");
    match fs::read_to_string(&skill_fp) {
        Ok(text) if text.contains("name: agy-mem") => {
            pass("Bundled skill", skill_fp.display().to_string());
        }
        _ => fail(
            "Bundled skill",
            format!("Missing or invalid SKILL.md at {} (re-run `agy-mem install`)", skill_fp.display()),
        ),
    }

    // Check optional config.toml
    let cfg = Config::load();
    if let Some(ref cfg_path) = cfg.source_path {
        if cfg.warnings.is_empty() {
            pass(
                "config.toml",
                format!(
                    "{} (format={}, max_inject_chars={})",
                    cfg_path.display(),
                    cfg.inject_format,
                    cfg.max_inject_chars
                ),
            );
        } else {
            println!(
                "  [WARN] config.toml ({}): {}",
                cfg_path.display(),
                cfg.warnings.join(" | ")
            );
        }
    } else {
        pass(
            "config.toml",
            format!("using built-in defaults (format={})", cfg.inject_format),
        );
    }

    // Check conflicting sibling memory plugins
    let plugins_root = gemini_home().join("config").join("plugins");
    let mut conflicts = Vec::new();
    for sib in ["antigravity-memory-layer", "local-memory"] {
        if plugins_root.join(sib).exists() {
            conflicts.push(sib);
        }
    }
    if conflicts.is_empty() {
        pass("Hook conflict check", "no duplicate memory plugins active".into());
    } else {
        println!(
            "  [WARN] Hook conflict check: sibling plugin(s) {} also installed (run `agy-mem install --replace-node`)",
            conflicts.join(", ")
        );
    }

    if target_bin.is_file() {
        let ss_cmd = if cfg!(windows) {
            r".\bin\agy-mem.exe hook session-start"
        } else {
            "./bin/agy-mem hook session-start"
        };
        let ss_in = json!({
            "conversationId": "doctor",
            "workspacePaths": [workspace.to_string_lossy()],
            "cwd": workspace.to_string_lossy(),
            "hookEventName": "SessionStart"
        })
        .to_string();

        match run_shell_hook(&plugin_dir, ss_cmd, &ss_in) {
            Ok((stdout, ms)) => match serde_json::from_str::<serde_json::Value>(&stdout) {
                Ok(v) => {
                    let injected = v["injectSteps"][0]["systemMessage"]["systemMessage"]
                        .as_str()
                        .unwrap_or("");
                    if !injected.is_empty() || stdout.trim() == "{}" {
                        let extra = startup_savings_oneliner(workspace)
                            .map(|s| format!(" | {s}"))
                            .unwrap_or_default();
                        pass(
                            "SessionStart hook",
                            format!("{ms} ms, {} chars injected{extra}", injected.len()),
                        );
                    } else {
                        fail("SessionStart hook", format!("unexpected payload: {stdout}"));
                    }
                }
                Err(e) => fail("SessionStart hook", format!("invalid JSON: {e}")),
            },
            Err(e) => fail("SessionStart hook", e),
        }

        let sg_cmd = if cfg!(windows) {
            r".\bin\agy-mem.exe hook secret-guard"
        } else {
            "./bin/agy-mem hook secret-guard"
        };
        let sg_in = json!({
            "cwd": workspace.to_string_lossy(),
            "toolCall": {
                "name": "write_file",
                "args": {
                    "Path": workspace.join(".agents").join("memory").join("doctor-test.md").to_string_lossy(),
                    "Content": "leak: ghp_1234567890abcdefghijklmnopqrstuvwxyz1234"
                }
            }
        })
        .to_string();

        match run_shell_hook(&plugin_dir, sg_cmd, &sg_in) {
            Ok((stdout, ms)) => match serde_json::from_str::<serde_json::Value>(&stdout) {
                Ok(v) if v["decision"].as_str() == Some("deny") => {
                    pass("PreToolUse secret-guard", format!("{ms} ms, blocked synthetic secret cleanly"));
                }
                Ok(_) => fail("PreToolUse secret-guard", format!("expected deny, got: {stdout}")),
                Err(e) => fail("PreToolUse secret-guard", format!("invalid JSON: {e}")),
            },
            Err(e) => fail("PreToolUse secret-guard", e),
        }
    }

    let g_dir = global_memory_dir();
    let (g_stats, g_issues) = check_store(&g_dir, "global");
    let g_errs = g_issues.iter().filter(|i| i.severity == "error").count();
    if g_dir.join("INDEX.md").is_file() && g_errs == 0 {
        pass(
            "Global memory store",
            format!("{} ({} file(s), 0 errors)", g_dir.display(), g_stats.len()),
        );
    } else {
        fail(
            "Global memory store",
            format!("{} missing INDEX.md or has {g_errs} error(s)", g_dir.display()),
        );
    }

    println!(
        "\nSTATUS: {}",
        if failed { "FAILED" } else { "READY" }
    );
    !failed
}
