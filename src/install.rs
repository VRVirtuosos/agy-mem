use crate::check::check_store;
use crate::config::Config;
use crate::paths::{
    atomic_write_str, display_path, gemini_home, global_memory_dir, plugin_install_dir,
    rollback_dir, spills_dir, strip_win_verbatim, today_iso, unix_now_secs,
};
use crate::savings::startup_savings_oneliner;
use crate::templates;
use serde_json::{json, Value};
use std::env;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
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
        let Ok(ft) = ent.file_type() else {
            continue;
        };
        if ft.is_symlink() {
            continue;
        }
        let dp = dst.join(ent.file_name());
        if ft.is_dir() {
            copy_dir_recursive(&sp, &dp)?;
        } else if ft.is_file() {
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
            let Ok(ft) = ent.file_type() else {
                continue;
            };
            if ft.is_symlink() {
                let _ = fs::remove_file(&p).or_else(|_| fs::remove_dir(&p));
            } else if ft.is_dir() {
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

/// Windows lock-safe binary upgrade: cleans unlocked `.old` leftovers and rotates any live `.exe`
/// (with timestamped fallback for back-to-back live upgrades) before copying the new binary.
fn install_binary_lock_safe(cur_exe: &Path, target_bin: &Path) -> Result<(), String> {
    if let Some(bin_dir) = target_bin.parent() {
        if let Ok(entries) = fs::read_dir(bin_dir) {
            for ent in entries.flatten() {
                let p = ent.path();
                if p.is_file()
                    && p.file_name()
                        .map(|n| n.to_string_lossy().ends_with(".old"))
                        .unwrap_or(false)
                {
                    let _ = fs::remove_file(&p);
                }
            }
        }
    }
    let same_path = fs::canonicalize(cur_exe)
        .ok()
        .zip(fs::canonicalize(target_bin).ok())
        .map(|(a, b)| a == b)
        .unwrap_or(false);
    if same_path {
        return Ok(());
    }

    let mut rotated_old: Option<PathBuf> = None;
    if target_bin.exists() {
        let primary_old = target_bin.with_extension(if cfg!(windows) { "exe.old" } else { "old" });
        if fs::rename(target_bin, &primary_old).is_ok() {
            rotated_old = Some(primary_old);
        } else {
            let ts = unix_now_secs();
            let fallback_old = target_bin.with_file_name(if cfg!(windows) {
                format!("agy-mem.{ts}.exe.old")
            } else {
                format!("agy-mem.{ts}.old")
            });
            if fs::rename(target_bin, &fallback_old).is_ok() {
                rotated_old = Some(fallback_old);
            } else {
                let _ = fs::remove_file(target_bin);
            }
        }
    }
    fs::copy(cur_exe, target_bin)
        .map_err(|e| format!("Failed copying binary to {}: {e}", target_bin.display()))?;
    if let Some(ref old_p) = rotated_old {
        let _ = fs::remove_file(old_p);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(target_bin, fs::Permissions::from_mode(0o755));
    }
    Ok(())
}

pub fn cmd_init_msg(workspace: &Path) -> Result<String, String> {
    let ws = strip_win_verbatim(
        &fs::canonicalize(workspace).unwrap_or_else(|_| workspace.to_path_buf()),
    );
    let mem_dir = ws.join(".agents").join("memory");
    let proj_name = ws
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "project".into());
    let today = today_iso();

    fs::create_dir_all(&mem_dir)
        .map_err(|e| format!("Failed creating {}: {e}", display_path(&mem_dir)))?;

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

    Ok(format!("Initialized project memory at {}", display_path(&mem_dir)))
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

/// Detects existing `(no_mcp, lazy)` preferences from the installed plugin directory
/// so `agy-mem update` preserves `--no-mcp` and `--lazy` instead of resetting them.
fn detect_existing_mcp_prefs(plugin_dir: &Path) -> (bool, bool) {
    let cfg_path = plugin_dir.join("mcp_config.json");
    if !cfg_path.is_file() {
        // If plugin.json exists without mcp_config.json, user chose `--no-mcp`
        return (plugin_dir.join("plugin.json").is_file(), false);
    }
    let Ok(raw) = fs::read_to_string(&cfg_path) else {
        return (false, false);
    };
    let Ok(v) = serde_json::from_str::<Value>(&raw) else {
        return (false, false);
    };
    let lazy = v
        .pointer("/mcpServers/mem/tools/memory_ops/eager")
        .and_then(|b| b.as_bool())
        == Some(false);
    (false, lazy)
}

fn platform_release_asset() -> Result<&'static str, String> {
    match (env::consts::OS, env::consts::ARCH) {
        ("windows", "x86_64") => Ok("agy-mem-windows-x64.exe"),
        ("macos", "aarch64") => Ok("agy-mem-macos-arm64"),
        ("linux", "x86_64") => Ok("agy-mem-linux-x64"),
        (os, arch) => Err(format!(
            "No prebuilt release asset for {os}/{arch}. Build from source instead:\n  git clone https://github.com/VRVirtuosos/agy-mem.git && cd agy-mem && cargo build --release"
        )),
    }
}

fn parse_semver(tag: &str) -> Option<(u64, u64, u64)> {
    let clean = tag.trim().strip_prefix('v').unwrap_or(tag.trim());
    let mut parts = clean.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next()?.parse::<u64>().ok()?;
    let patch = parts.next()?.parse::<u64>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

fn is_valid_release_tag(tag: &str) -> bool {
    tag.starts_with('v') && parse_semver(tag).is_some()
}

fn fetch_text_http(url: &str) -> Result<String, String> {
    let curl = Command::new("curl")
        .args([
            "-fsSL",
            "--proto",
            "=https",
            "--tlsv1.2",
            "--connect-timeout",
            "10",
            "--max-time",
            "30",
            "-H",
            "User-Agent: agy-mem-updater",
            url,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output();
    if let Ok(o) = curl {
        if o.status.success() {
            return Ok(String::from_utf8_lossy(&o.stdout).to_string());
        }
    }
    #[cfg(windows)]
    {
        let ps_cmd = format!(
            "$ProgressPreference='SilentlyContinue'; (Invoke-WebRequest -Uri '{}' -UseBasicParsing -Headers @{{'User-Agent'='agy-mem-updater'}}).Content",
            url.replace('\'', "''")
        );
        let ps = Command::new("powershell")
            .args(["-NoProfile", "-Command", &ps_cmd])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .map_err(|e| format!("Failed fetching {url}: {e}"))?;
        if ps.status.success() {
            Ok(String::from_utf8_lossy(&ps.stdout).to_string())
        } else {
            Err(format!(
                "HTTP fetch failed for {url}: {}",
                String::from_utf8_lossy(&ps.stderr).trim()
            ))
        }
    }
    #[cfg(not(windows))]
    {
        Err(format!("Failed fetching {url} via curl"))
    }
}

fn download_file_http(url: &str, dest: &Path) -> Result<(), String> {
    let curl = Command::new("curl")
        .args([
            "-fsSL",
            "--proto",
            "=https",
            "--tlsv1.2",
            "--connect-timeout",
            "10",
            "--max-time",
            "120",
            "-H",
            "User-Agent: agy-mem-updater",
            "-o",
        ])
        .arg(dest)
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output();
    if let Ok(o) = curl {
        if o.status.success() && dest.is_file() {
            return Ok(());
        }
    }
    #[cfg(windows)]
    {
        let ps_cmd = format!(
            "$ProgressPreference='SilentlyContinue'; Invoke-WebRequest -Uri '{}' -OutFile '{}' -UseBasicParsing -Headers @{{'User-Agent'='agy-mem-updater'}}",
            url.replace('\'', "''"),
            dest.display().to_string().replace('\'', "''")
        );
        let ps = Command::new("powershell")
            .args(["-NoProfile", "-Command", &ps_cmd])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .output()
            .map_err(|e| format!("Failed downloading {url}: {e}"))?;
        if ps.status.success() && dest.is_file() {
            Ok(())
        } else {
            Err(format!(
                "Download failed for {url}: {}",
                String::from_utf8_lossy(&ps.stderr).trim()
            ))
        }
    }
    #[cfg(not(windows))]
    {
        Err(format!("Failed downloading {url} via curl"))
    }
}

/// Checks for or installs the latest `agy-mem` GitHub Release using pure-Rust SHA-256 verification,
/// a live `--version` smoke test, Windows lock-safe rotation, and preserved `--no-mcp`/`--lazy` prefs.
pub fn cmd_update(check_only: bool, force: bool) -> Result<String, String> {
    let asset = platform_release_asset()?;
    let cur_ver = env!("CARGO_PKG_VERSION");
    let cur_sem = parse_semver(cur_ver).unwrap_or((0, 0, 0));

    let api_body = fetch_text_http("https://api.github.com/repos/VRVirtuosos/agy-mem/releases/latest")?;
    let rel_json: Value =
        serde_json::from_str(&api_body).map_err(|e| format!("Invalid GitHub API JSON: {e}"))?;
    let latest_tag = rel_json
        .get("tag_name")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "GitHub release JSON missing `tag_name`".to_string())?
        .trim()
        .to_string();
    if !is_valid_release_tag(&latest_tag) {
        return Err(format!("Refusing unexpected release tag `{latest_tag}`"));
    }
    let latest_sem = parse_semver(&latest_tag).unwrap();

    if latest_sem < cur_sem && !force {
        return Err(format!(
            "Refusing downgrade: installed v{cur_ver} > latest release {latest_tag} (pass `--force` to override)"
        ));
    }
    if latest_sem == cur_sem && !force {
        return Ok(format!(
            "agy-mem is already up to date (v{cur_ver} == {latest_tag})."
        ));
    }
    if check_only {
        return Ok(format!(
            "Update available: v{cur_ver} -> {latest_tag} ({asset}). Run `agy-mem update` to install."
        ));
    }

    let tmp_dir = env::temp_dir().join(format!(
        "agy-mem-update-{}",
        crate::paths::unix_now_secs()
    ));
    fs::create_dir_all(&tmp_dir)
        .map_err(|e| format!("Failed creating temp dir {}: {e}", tmp_dir.display()))?;

    let result = (|| -> Result<String, String> {
        let base_url = format!(
            "https://github.com/VRVirtuosos/agy-mem/releases/download/{latest_tag}"
        );
        let tmp_bin = tmp_dir.join(bin_filename());
        let tmp_sums = tmp_dir.join("SHA256SUMS.txt");

        download_file_http(&format!("{base_url}/{asset}"), &tmp_bin)?;
        download_file_http(&format!("{base_url}/SHA256SUMS.txt"), &tmp_sums)?;

        let sums_txt = fs::read_to_string(&tmp_sums)
            .map_err(|e| format!("Failed reading SHA256SUMS.txt: {e}"))?;
        let expected_hash = sums_txt
            .lines()
            .find_map(|l| {
                let mut parts = l.split_whitespace();
                let hash = parts.next()?;
                let fname = parts.next()?.trim_start_matches('*');
                if fname == asset
                    && hash.len() == 64
                    && hash.bytes().all(|b| b.is_ascii_hexdigit())
                {
                    Some(hash.to_lowercase())
                } else {
                    None
                }
            })
            .ok_or_else(|| format!("Valid SHA-256 entry for `{asset}` not found in SHA256SUMS.txt"))?;
        let actual_hash = crate::sha256::sha256_file(&tmp_bin)?;
        if actual_hash != expected_hash {
            return Err(format!(
                "SHA-256 mismatch for {asset}! Expected {expected_hash}, got {actual_hash}"
            ));
        }

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&tmp_bin, fs::Permissions::from_mode(0o755));
        }

        let smoke = Command::new(&tmp_bin)
            .arg("--version")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .map_err(|e| format!("Smoke test failed on downloaded binary: {e}"))?;
        if !smoke.status.success() {
            return Err(format!(
                "Downloaded binary failed `--version` smoke test (exit {:?})",
                smoke.status.code()
            ));
        }

        let plugin_dir = plugin_install_dir();
        let (no_mcp, lazy) = detect_existing_mcp_prefs(&plugin_dir);
        let mut args: Vec<String> = vec!["install".into(), "--skip-doctor".into()];
        if no_mcp {
            args.push("--no-mcp".into());
        }
        if lazy {
            args.push("--lazy".into());
        }

        let inst = Command::new(&tmp_bin)
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .map_err(|e| format!("Failed running downloaded installer: {e}"))?;
        if !inst.status.success() {
            return Err(format!(
                "Installer failed: {}",
                String::from_utf8_lossy(&inst.stderr).trim()
            ));
        }
        Ok(format!(
            "Updated agy-mem: v{cur_ver} -> {latest_tag} (SHA-256 verified: {actual_hash}, MCP prefs preserved).\nReload Antigravity (or start a new chat) to activate {latest_tag}."
        ))
    })();

    let _ = fs::remove_dir_all(&tmp_dir);
    result
}

pub fn cmd_clean_cache(dry_run: bool) -> Result<String, String> {
    let mut removed_files = 0usize;
    let mut freed_bytes = 0u64;

    let spills = spills_dir();
    if spills.is_dir() {
        if let Ok(entries) = fs::read_dir(&spills) {
            for ent in entries.flatten() {
                let p = ent.path();
                if let Ok(meta) = fs::symlink_metadata(&p) {
                    if meta.file_type().is_file() {
                        freed_bytes += meta.len();
                        removed_files += 1;
                        if !dry_run {
                            let _ = fs::remove_file(&p);
                        }
                    }
                }
            }
        }
    }

    let bin_dir = plugin_install_dir().join("bin");
    if bin_dir.is_dir() {
        if let Ok(entries) = fs::read_dir(&bin_dir) {
            for ent in entries.flatten() {
                let p = ent.path();
                if let Ok(meta) = fs::symlink_metadata(&p) {
                    if meta.file_type().is_file()
                        && p.file_name()
                            .map(|n| n.to_string_lossy().ends_with(".old"))
                            .unwrap_or(false)
                    {
                        freed_bytes += meta.len();
                        removed_files += 1;
                        if !dry_run {
                            let _ = fs::remove_file(&p);
                        }
                    }
                }
            }
        }
    }

    let prefix = if dry_run { "[DRY RUN] " } else { "" };
    Ok(format!(
        "{prefix}Cache cleanup complete: {removed_files} file(s) (~{:.1} KB) {} (Markdown memories, rollback backups, and live stats preserved).",
        (freed_bytes as f64) / 1024.0,
        if dry_run { "eligible to remove" } else { "removed" }
    ))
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
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            c.arg("/S")
                .arg("/C")
                .raw_arg(format!("\"{}\"", command.trim()));
        }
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
                    "Content": format!("leak: {}_{}", "ghp", "1234567890abcdefghijklmnopqrstuvwxyz1234")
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
