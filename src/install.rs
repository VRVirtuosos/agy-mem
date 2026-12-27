use crate::check::check_store;
use crate::config::Config;
use crate::paths::{
    atomic_write_str, gemini_home, global_memory_dir, plugin_install_dir, rollback_dir, today_iso,
};
use crate::savings::startup_savings_oneliner;
use crate::templates;
use serde_json::{json, Value};
use std::env;
use std::fs;
use std::io::{BufRead, BufReader, Write};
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

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| format!("Failed creating {}: {e}", dst.display()))?;
    for ent in fs::read_dir(src)
        .map_err(|e| format!("Failed reading {}: {e}", src.display()))?
        .flatten()
    {
        let sp = ent.path();
        let dp = dst.join(ent.file_name());
        if sp.is_dir() {
            copy_dir_recursive(&sp, &dp)?;
        } else {
            fs::copy(&sp, &dp)
                .map_err(|e| format!("Failed copying {} -> {}: {e}", sp.display(), dp.display()))?;
        }
    }
    Ok(())
}

fn remove_dir_best_effort(dir: &Path) -> bool {
    if let Ok(entries) = fs::read_dir(dir) {
        for ent in entries.flatten() {
            let p = ent.path();
            if p.is_dir() {
                let _ = remove_dir_best_effort(&p);
            } else {
                let _ = fs::remove_file(&p);
            }
        }
    }
    fs::remove_dir(dir).is_ok()
}

fn has_active_manifest(dir: &Path) -> bool {
    dir.join("plugin.json").is_file()
        || dir.join("hooks.json").is_file()
        || dir.join("mcp_config.json").is_file()
}

/// Moves `src` into `dst` safely, surviving Windows live-session CWD locks by backing up
/// all files and stripping manifests so the replaced plugin is 100% deactivated immediately.
fn move_dir_safe(src: &Path, dst: &Path) -> Result<bool, String> {
    if !has_active_manifest(src) && dst.join("plugin.json").is_file() {
        return Ok(remove_dir_best_effort(src));
    }
    if dst.exists() {
        fs::remove_dir_all(dst)
            .map_err(|e| format!("Failed clearing old backup {}: {e}", dst.display()))?;
    }
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed creating {}: {e}", parent.display()))?;
    }
    if fs::rename(src, dst).is_ok() {
        return Ok(true);
    }
    copy_dir_recursive(src, dst)?;
    if fs::remove_dir_all(src).is_ok() {
        return Ok(true);
    }
    let removed_all = remove_dir_best_effort(src);
    if has_active_manifest(src) {
        return Err(format!(
            "Could not deactivate locked legacy plugin at {}",
            src.display()
        ));
    }
    Ok(removed_all)
}

/// Windows lock-safe binary upgrade: renames any live `.exe` to `.old` before copying.
fn install_binary_lock_safe(cur_exe: &Path, target_bin: &Path) -> Result<(), String> {
    let old_bin = target_bin.with_extension(if cfg!(windows) { "exe.old" } else { "old" });
    if old_bin.exists() {
        let _ = fs::remove_file(&old_bin);
    }
    let same_path = fs::canonicalize(cur_exe)
        .ok()
        .zip(fs::canonicalize(target_bin).ok())
        .map(|(a, b)| a == b)
        .unwrap_or(false);
    if same_path {
        return Ok(());
    }
    if target_bin.exists() && fs::rename(target_bin, &old_bin).is_err() {
        let _ = fs::remove_file(target_bin);
    }
    fs::copy(cur_exe, target_bin)
        .map_err(|e| format!("Failed copying binary to {}: {e}", target_bin.display()))?;
    if old_bin.exists() {
        let _ = fs::remove_file(&old_bin);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(target_bin, fs::Permissions::from_mode(0o755));
    }
    Ok(())
}

pub fn cmd_init_msg(workspace: &Path) -> Result<String, String> {
    let ws = fs::canonicalize(workspace).unwrap_or_else(|_| workspace.to_path_buf());
    let mem_dir = ws.join(".agents").join("memory");
    let proj_name = ws
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "project".into());
    let today = today_iso();

    fs::create_dir_all(&mem_dir)
        .map_err(|e| format!("Failed creating {}: {e}", mem_dir.display()))?;

    let write_if_missing = |name: &str, content: String| -> Result<(), String> {
        let fp = mem_dir.join(name);
        if !fp.exists() {
            atomic_write_str(&fp, &content)?;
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

    Ok(format!("Initialized project memory at {}", mem_dir.display()))
}

pub fn cmd_init(workspace: &Path) -> Result<(), String> {
    let msg = cmd_init_msg(workspace)?;
    println!("{msg}");
    Ok(())
}

pub fn cmd_install(
    replace_node: bool,
    skip_doctor: bool,
    no_mcp: bool,
    lazy: bool,
) -> Result<(), String> {
    let plugin_dir = plugin_install_dir();
    let bin_dir = plugin_dir.join("bin");
    let assets_dir = plugin_dir.join("assets");
    let rules_dir = plugin_dir.join("rules");
    let skill_dir = plugin_dir.join("skills").join("agy-mem");
    let target_bin = bin_dir.join(bin_filename());
    let cur_exe = env::current_exe().map_err(|e| format!("Failed resolving current exe: {e}"))?;

    for d in [&bin_dir, &assets_dir, &rules_dir, &skill_dir] {
        fs::create_dir_all(d).map_err(|e| format!("Failed creating {}: {e}", d.display()))?;
    }

    install_binary_lock_safe(&cur_exe, &target_bin)?;

    atomic_write_str(&plugin_dir.join("plugin.json"), templates::PLUGIN_JSON)?;
    atomic_write_str(&assets_dir.join("logo.svg"), templates::LOGO_SVG)?;
    atomic_write_str(&plugin_dir.join("hooks.json"), templates::hooks_json())?;
    atomic_write_str(&rules_dir.join("AGENTS.md"), templates::RULES_AGENTS_MD)?;
    atomic_write_str(&skill_dir.join("SKILL.md"), templates::SKILL_AGY_MEM_MD)?;

    let mcp_fp = plugin_dir.join("mcp_config.json");
    if no_mcp {
        if mcp_fp.exists() {
            fs::remove_file(&mcp_fp)
                .map_err(|e| format!("Failed removing {}: {e}", mcp_fp.display()))?;
        }
    } else {
        atomic_write_str(&mcp_fp, &templates::mcp_config_json(&target_bin, lazy))?;
    }

    println!(
        "Installed plugin -> {} (MCP: {})",
        plugin_dir.display(),
        if no_mcp {
            "disabled / hooks-only"
        } else if lazy {
            "enabled / lazy"
        } else {
            "enabled / eager"
        }
    );

    // Handle conflicting sibling plugins cleanly (backup to rollback/, never delete!)
    let plugins_root = gemini_home().join("config").join("plugins");
    let rb_dir = rollback_dir();
    for sibling in ["antigravity-memory-layer", "local-memory"] {
        let sib_dir = plugins_root.join(sibling);
        if sib_dir.exists() {
            let active = has_active_manifest(&sib_dir);
            if replace_node {
                let backup_dst = rb_dir.join(sibling);
                let fully_removed = move_dir_safe(&sib_dir, &backup_dst)?;
                if active {
                    if fully_removed {
                        println!(
                            "Backed up legacy plugin `{sibling}` -> {} (restore anytime via `agy-mem rollback`)",
                            backup_dst.display()
                        );
                    } else {
                        println!(
                            "Backed up & deactivated legacy plugin `{sibling}` -> {} (empty folder handle clears after reload)",
                            backup_dst.display()
                        );
                    }
                }
            } else if active {
                println!(
                    "WARNING: Sibling memory plugin detected at {}. Re-run with --replace-node to back it up and avoid duplicate SessionStart hooks.",
                    sib_dir.display()
                );
            }
        }
    }

    let unified_dir = plugins_root.join("agy-fast-mem");
    if has_active_manifest(&unified_dir) {
        println!(
            "WARNING: Unified `agy-fast-mem` plugin detected at {}. It already includes the full agy-mem engine — remove one to prevent duplicate SessionStart hooks.",
            unified_dir.display()
        );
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
            atomic_write_str(&dest, &body)?;
            seeded += 1;
        }
    }
    println!(
        "Global memory store -> {} ({seeded} seeded, {kept} existing preserved)",
        global_dir.display()
    );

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

pub fn cmd_rollback() -> Result<(), String> {
    let rb_dir = rollback_dir();
    if !rb_dir.is_dir() {
        return Err(format!(
            "No rollback backup directory found at {}.",
            rb_dir.display()
        ));
    }
    let plugins_root = gemini_home().join("config").join("plugins");
    fs::create_dir_all(&plugins_root)
        .map_err(|e| format!("Failed creating {}: {e}", plugins_root.display()))?;

    let plugin_dir = plugin_install_dir();
    if plugin_dir.exists() {
        let _ = remove_dir_best_effort(&plugin_dir);
        println!("Removed plugin: {}", plugin_dir.display());
    }

    let mut restored = 0usize;
    for ent in fs::read_dir(&rb_dir)
        .map_err(|e| format!("Failed reading rollback dir: {e}"))?
        .flatten()
    {
        let src = ent.path();
        if !src.is_dir() {
            continue;
        }
        let dst = plugins_root.join(ent.file_name());
        let _ = move_dir_safe(&src, &dst)?;
        println!("Restored legacy plugin -> {}", dst.display());
        restored += 1;
    }

    if restored == 0 {
        println!("No legacy plugins were present in {}.", rb_dir.display());
    } else {
        println!("\nRollback complete ({restored} plugin(s) restored). Start a new chat session to reload.");
    }
    Ok(())
}

fn run_shell_hook(
    plugin_dir: &Path,
    command: &str,
    stdin_json: &str,
) -> Result<(String, u128), String> {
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

fn smoke_test_mcp(bin: &Path, workspace: &Path) -> Result<(usize, usize, u128), String> {
    let t0 = Instant::now();
    let mut child = Command::new(bin)
        .arg("mcp")
        .current_dir(workspace)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("spawn mcp failed: {e}"))?;

    let mut stdin = child.stdin.take().ok_or("missing mcp stdin")?;
    let stdout = child.stdout.take().ok_or("missing mcp stdout")?;
    let mut reader = BufReader::new(stdout);

    writeln!(
        stdin,
        "{}",
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": { "protocolVersion": "2025-03-26" }
        })
    )
    .map_err(|e| e.to_string())?;
    writeln!(
        stdin,
        "{}",
        json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" })
    )
    .map_err(|e| e.to_string())?;
    writeln!(
        stdin,
        "{}",
        json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {
                "name": "memory_ops",
                "arguments": {
                    "cwd": workspace.to_string_lossy(),
                    "ops": [{ "action": "check" }]
                }
            }
        })
    )
    .map_err(|e| e.to_string())?;
    stdin.flush().map_err(|e| e.to_string())?;
    drop(stdin);

    let mut l1 = String::new();
    let mut l2 = String::new();
    let mut l3 = String::new();
    reader.read_line(&mut l1).map_err(|e| e.to_string())?;
    reader.read_line(&mut l2).map_err(|e| e.to_string())?;
    reader.read_line(&mut l3).map_err(|e| e.to_string())?;
    let _ = child.wait();

    let v1: Value = serde_json::from_str(l1.trim()).map_err(|e| format!("init json: {e}"))?;
    if v1["result"]["serverInfo"]["name"].as_str() != Some("agy-mem") {
        return Err(format!("unexpected initialize response: {l1}"));
    }
    let v2: Value = serde_json::from_str(l2.trim()).map_err(|e| format!("list json: {e}"))?;
    let tools = v2["result"]["tools"]
        .as_array()
        .ok_or("missing tools array")?;
    let schema_bytes = serde_json::to_string(tools).map(|s| s.len()).unwrap_or(0);
    let v3: Value = serde_json::from_str(l3.trim()).map_err(|e| format!("call json: {e}"))?;
    if v3["result"]["content"][0]["text"].as_str().is_none() {
        return Err(format!("unexpected tools/call response: {l3}"));
    }
    Ok((tools.len(), schema_bytes, t0.elapsed().as_millis()))
}

fn run_agy_validate(plugin_dir: &Path) -> Option<Result<(), String>> {
    let output = if cfg!(windows) {
        let mut c = Command::new("cmd");
        c.args(["/c", "agy", "plugin", "validate", "--strict"])
            .arg(plugin_dir);
        c.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .ok()?
    } else {
        Command::new("agy")
            .args(["plugin", "validate", "--strict"])
            .arg(plugin_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .ok()?
    };

    let stderr_str = String::from_utf8_lossy(&output.stderr);
    let stdout_str = String::from_utf8_lossy(&output.stdout);
    // If `agy` is not installed on PATH, skip silently instead of failing CI/minimal machines
    if !output.status.success()
        && (stderr_str.contains("not recognized")
            || stderr_str.contains("not found")
            || stderr_str.contains("No such file"))
    {
        return None;
    }
    if output.status.success() {
        Some(Ok(()))
    } else {
        Some(Err(format!("{}{}", stdout_str.trim(), stderr_str.trim())))
    }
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
        fail(
            "Plugin binary",
            format!("Missing {} (run `agy-mem install`)", target_bin.display()),
        );
    }

    for mf in ["plugin.json", "hooks.json"] {
        let fp = plugin_dir.join(mf);
        match fs::read_to_string(&fp)
            .ok()
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        {
            Some(_) => pass(mf, fp.display().to_string()),
            None => fail(mf, format!("Missing or invalid JSON at {}", fp.display())),
        }
    }

    let logo_fp = plugin_dir.join("assets").join("logo.svg");
    if logo_fp.is_file() {
        pass("Plugin logo", logo_fp.display().to_string());
    } else {
        fail("Plugin logo", format!("Missing {}", logo_fp.display()));
    }

    let skill_fp = plugin_dir.join("skills").join("agy-mem").join("SKILL.md");
    match fs::read_to_string(&skill_fp) {
        Ok(text) if text.contains("name: agy-mem") => {
            pass("Bundled skill", skill_fp.display().to_string());
        }
        _ => fail(
            "Bundled skill",
            format!(
                "Missing or invalid SKILL.md at {} (re-run `agy-mem install`)",
                skill_fp.display()
            ),
        ),
    }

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

    // Check conflicting sibling memory plugins (by active manifest, never empty shells)
    let plugins_root = gemini_home().join("config").join("plugins");
    let mut conflicts = Vec::new();
    for sib in ["antigravity-memory-layer", "local-memory", "agy-fast-mem"] {
        if has_active_manifest(&plugins_root.join(sib)) {
            conflicts.push(sib);
        }
    }
    if conflicts.is_empty() {
        pass("Hook conflict check", "no duplicate memory plugins active".into());
    } else {
        println!(
            "  [WARN] Hook conflict check: sibling plugin(s) {} also active (duplicate SessionStart hooks!)",
            conflicts.join(", ")
        );
    }

    let mcp_fp = plugin_dir.join("mcp_config.json");
    let mcp_enabled = mcp_fp.is_file();
    if mcp_enabled {
        match fs::read_to_string(&mcp_fp)
            .ok()
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        {
            Some(_) => pass("mcp_config.json", mcp_fp.display().to_string()),
            None => fail("mcp_config.json", format!("Invalid JSON at {}", mcp_fp.display())),
        }
    } else {
        pass("MCP mode", "disabled (--no-mcp, hooks-only)".into());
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
            Ok((stdout, ms)) => match serde_json::from_str::<Value>(&stdout) {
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
            Ok((stdout, ms)) => match serde_json::from_str::<Value>(&stdout) {
                Ok(v) if v["decision"].as_str() == Some("deny") => {
                    pass(
                        "PreToolUse secret-guard",
                        format!("{ms} ms, blocked synthetic secret cleanly"),
                    );
                }
                Ok(_) => fail("PreToolUse secret-guard", format!("expected deny, got: {stdout}")),
                Err(e) => fail("PreToolUse secret-guard", format!("invalid JSON: {e}")),
            },
            Err(e) => fail("PreToolUse secret-guard", e),
        }

        if mcp_enabled {
            match smoke_test_mcp(&target_bin, workspace) {
                Ok((tool_cnt, schema_bytes, ms)) => {
                    pass(
                        "MCP stdio server",
                        format!(
                            "{ms} ms round-trip, {tool_cnt} tool, schema = {schema_bytes} B (~{} est. tok; budget <= 1000 B)",
                            schema_bytes.div_ceil(4)
                        ),
                    );
                }
                Err(e) => fail("MCP stdio server", e),
            }
        }
    }

    if let Some(res) = run_agy_validate(&plugin_dir) {
        match res {
            Ok(()) => pass("agy validate --strict", "PASSED".into()),
            Err(e) => fail("agy validate --strict", format!("FAILED: {e}")),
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

    println!("\nSTATUS: {}", if failed { "FAILED" } else { "READY" });
    !failed
}
