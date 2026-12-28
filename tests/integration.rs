use serde_json::{json, Value};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

fn bin_path() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_agy-mem"))
}

struct Sandbox {
    root: PathBuf,
    gemini_home: PathBuf,
    mem_home: PathBuf,
    project_dir: PathBuf,
}

impl Sandbox {
    fn new(tag: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("agy-mem-rs-{tag}-{nanos}"));
        let gemini_home = root.join("gemini-home");
        let mem_home = gemini_home.join("memory");
        let project_dir = root.join("sample-project");
        fs::create_dir_all(&mem_home).unwrap();
        fs::create_dir_all(&project_dir).unwrap();
        fs::write(project_dir.join(".gitignore"), "target/\n").unwrap();
        Self {
            root,
            gemini_home,
            mem_home,
            project_dir,
        }
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn run_bin(sb: &Sandbox, args: &[&str], stdin_data: Option<&str>) -> (i32, String, String) {
    let mut cmd = Command::new(bin_path());
    cmd.args(args)
        .env("GEMINI_HOME", &sb.gemini_home)
        .env("ANTIGRAVITY_MEMORY_HOME", &sb.mem_home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().expect("spawn agy-mem");
    if let Some(data) = stdin_data {
        if let Some(mut si) = child.stdin.take() {
            let _ = si.write_all(data.as_bytes());
        }
    }
    let out = child.wait_with_output().expect("wait agy-mem");
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).to_string(),
        String::from_utf8_lossy(&out.stderr).to_string(),
    )
}

fn run_installed_hook(sb: &Sandbox, plugin_dir: &Path, sub: &str, payload: &Value) -> Value {
    let hook_cmd = if cfg!(windows) {
        format!(r".\bin\agy-mem.exe hook {sub}")
    } else {
        format!("./bin/agy-mem hook {sub}")
    };
    let mut cmd = if cfg!(windows) {
        let mut c = Command::new("cmd");
        c.args(["/c", &hook_cmd]);
        c
    } else {
        let mut c = Command::new("sh");
        c.args(["-c", &hook_cmd]);
        c
    };
    let mut child = cmd
        .current_dir(plugin_dir)
        .env("GEMINI_HOME", &sb.gemini_home)
        .env("ANTIGRAVITY_MEMORY_HOME", &sb.mem_home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn shell hook");
    if let Some(mut si) = child.stdin.take() {
        let _ = si.write_all(payload.to_string().as_bytes());
    }
    let out = child.wait_with_output().expect("wait shell hook");
    assert!(
        out.status.success(),
        "hook failed: stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_str(&String::from_utf8_lossy(&out.stdout)).expect("valid JSON hook stdout")
}

#[test]
fn install_upgrade_skill_replace_node_doctor_rollback_and_uninstall() {
    let sb = Sandbox::new("install");
    let old_node_dir = sb
        .gemini_home
        .join("config")
        .join("plugins")
        .join("antigravity-memory-layer");
    fs::create_dir_all(&old_node_dir).unwrap();
    fs::write(old_node_dir.join("plugin.json"), r#"{"name":"antigravity-memory-layer"}"#).unwrap();

    let (code, stdout, stderr) = run_bin(&sb, &["install", "--replace-node"], None);
    assert_eq!(code, 0, "stderr={stderr}\nstdout={stdout}");
    assert!(stdout.contains("STATUS: READY"), "stdout={stdout}");
    assert!(stdout.contains("[PASS] Bundled skill"), "stdout={stdout}");
    assert!(stdout.contains("[PASS] MCP stdio server"), "stdout={stdout}");
    assert!(!old_node_dir.exists(), "old Node plugin should be removed");
    let backup_manifest = sb
        .gemini_home
        .join("cache")
        .join("agy-mem")
        .join("rollback")
        .join("antigravity-memory-layer")
        .join("plugin.json");
    assert!(backup_manifest.is_file(), "old Node plugin should be backed up for rollback");

    let plugin_dir = sb.gemini_home.join("config").join("plugins").join("agy-mem");
    assert!(plugin_dir.join("plugin.json").is_file());
    assert!(plugin_dir.join("hooks.json").is_file());
    assert!(plugin_dir.join("mcp_config.json").is_file());
    assert!(plugin_dir.join("assets").join("logo.svg").is_file());
    assert!(plugin_dir.join("rules").join("AGENTS.md").is_file());

    let pjson: Value =
        serde_json::from_str(&fs::read_to_string(plugin_dir.join("plugin.json")).unwrap()).unwrap();
    assert_eq!(pjson["displayName"].as_str(), Some("agy-mem"));
    assert_eq!(pjson["logo"].as_str(), Some("assets/logo.svg"));
    assert_eq!(pjson["license"].as_str(), Some("MIT"));
    assert!(pjson["keywords"].as_array().unwrap().len() >= 3);
    assert!(pjson["suggestedPrompts"].as_array().unwrap().len() >= 3);

    let mcp_cfg: Value =
        serde_json::from_str(&fs::read_to_string(plugin_dir.join("mcp_config.json")).unwrap())
            .unwrap();
    assert_eq!(
        mcp_cfg["mcpServers"]["mem"]["tools"]["memory_ops"]["eager"].as_bool(),
        Some(true)
    );

    let skill_path = plugin_dir.join("skills").join("agy-mem").join("SKILL.md");
    assert!(skill_path.is_file());
    let skill_text = fs::read_to_string(&skill_path).unwrap();
    assert!(skill_text.contains("name: agy-mem"));
    assert!(skill_text.contains("memory_ops"));

    // Rules file must remain compact (< 900 chars)
    let rules_text = fs::read_to_string(plugin_dir.join("rules").join("AGENTS.md")).unwrap();
    assert!(
        rules_text.chars().count() < 900,
        "rules too big: {}",
        rules_text.chars().count()
    );

    // Customize preferences.md and re-install with --lazy -> preserves edits & sets eager: false
    let pref = sb.mem_home.join("preferences.md");
    fs::write(&pref, "# My Prefs\n_Last updated: 2026-12-27_\nPreserve me!\n").unwrap();
    let (code_lazy, _, stderr_lazy) = run_bin(&sb, &["install", "--lazy", "--skip-doctor"], None);
    assert_eq!(code_lazy, 0, "stderr={stderr_lazy}");
    assert!(fs::read_to_string(&pref).unwrap().contains("Preserve me!"));
    let mcp_lazy: Value =
        serde_json::from_str(&fs::read_to_string(plugin_dir.join("mcp_config.json")).unwrap())
            .unwrap();
    assert_eq!(
        mcp_lazy["mcpServers"]["mem"]["tools"]["memory_ops"]["eager"].as_bool(),
        Some(false)
    );

    // Re-install with --no-mcp -> explicitly deletes stale mcp_config.json & reports 0 B MCP schema
    let (code_nomcp, out_nomcp, stderr_nomcp) = run_bin(&sb, &["install", "--no-mcp"], None);
    assert_eq!(code_nomcp, 0, "stderr={stderr_nomcp}\nstdout={out_nomcp}");
    assert!(
        !plugin_dir.join("mcp_config.json").exists(),
        "stale mcp_config.json must be removed on --no-mcp"
    );
    let (_, sv_nomcp, _) = run_bin(
        &sb,
        &["savings", sb.project_dir.to_str().unwrap(), "--json"],
        None,
    );
    let sv_json: Value = serde_json::from_str(&sv_nomcp).unwrap();
    assert_eq!(sv_json["rules_overhead"]["mcp_enabled"].as_bool(), Some(false));
    assert_eq!(sv_json["rules_overhead"]["mcp_schema_bytes"].as_u64(), Some(0));

    // Rollback restores antigravity-memory-layer and removes agy-mem while preserving user memories
    let (code_rb, out_rb, err_rb) = run_bin(&sb, &["rollback"], None);
    assert_eq!(code_rb, 0, "stderr={err_rb}\nstdout={out_rb}");
    assert!(!plugin_dir.exists(), "rollback should remove agy-mem plugin");
    assert!(old_node_dir.join("plugin.json").is_file(), "rollback should restore Node plugin");
    assert!(pref.is_file(), "rollback must preserve user memories");

    // Re-install & uninstall cleanly
    let (code2, _, stderr2) = run_bin(&sb, &["install", "--skip-doctor"], None);
    assert_eq!(code2, 0, "stderr={stderr2}");
    let (code3, _, stderr3) = run_bin(&sb, &["uninstall"], None);
    assert_eq!(code3, 0, "stderr={stderr3}");
    assert!(!plugin_dir.exists());
    assert!(pref.is_file());
}

#[test]
fn session_start_compact_markdown_config_and_fallbacks() {
    let sb = Sandbox::new("session");
    let (code, _, stderr) = run_bin(&sb, &["install", "--skip-doctor"], None);
    assert_eq!(code, 0, "stderr={stderr}");
    let plugin_dir = sb.gemini_home.join("config").join("plugins").join("agy-mem");

    let (ic, _, istderr) = run_bin(&sb, &["init", sb.project_dir.to_str().unwrap()], None);
    assert_eq!(ic, 0, "stderr={istderr}");

    let payload = json!({
        "conversationId": "c1",
        "workspacePaths": [sb.project_dir.to_string_lossy()],
        "cwd": sb.project_dir.to_string_lossy(),
        "hookEventName": "SessionStart"
    });

    // 1. Default compact format omits IDLE ACTIVE.md and compresses tables
    let out_compact = run_installed_hook(&sb, &plugin_dir, "session-start", &payload);
    let msg_compact = out_compact["injectSteps"][0]["systemMessage"]["systemMessage"]
        .as_str()
        .expect("systemMessage string");
    assert!(msg_compact.contains("G("), "msg={msg_compact}");
    assert!(msg_compact.contains("P:sample-project("), "msg={msg_compact}");
    assert!(msg_compact.contains("preferences.md |"), "msg={msg_compact}");
    assert!(!msg_compact.contains("ACTIVE("), "IDLE active should be skipped");

    // 2. Opt into markdown format + unknown key warning via config.toml
    fs::write(
        sb.mem_home.join("config.toml"),
        "inject_format = \"markdown\"\nmax_inject_chars = 3500\nbogus_setting = true\n",
    )
    .unwrap();
    let out_md = run_installed_hook(&sb, &plugin_dir, "session-start", &payload);
    let msg_md = out_md["injectSteps"][0]["systemMessage"]["systemMessage"]
        .as_str()
        .unwrap();
    assert!(msg_md.contains("### Global Memory Index"));
    assert!(msg_md.contains("### Project Memory Index: sample-project"));
    assert!(
        msg_compact.len() < msg_md.len(),
        "compact ({}) should be smaller than markdown ({})",
        msg_compact.len(),
        msg_md.len()
    );

    // Doctor reports unknown config key warning cleanly without failing
    let (dc, d_out, _) = run_bin(&sb, &["doctor", sb.project_dir.to_str().unwrap()], None);
    assert_eq!(dc, 0, "d_out={d_out}");
    assert!(d_out.contains("unknown setting `bogus_setting`"), "d_out={d_out}");

    // 3. Remove config.toml back to compact + verify stale ACTIVE.md + bullet-list INDEX.md fallback
    let _ = fs::remove_file(sb.mem_home.join("config.toml"));
    fs::write(
        sb.project_dir.join(".agents").join("memory").join("INDEX.md"),
        "# Bullet Index\n- lessons-and-gotchas.md: Important traps\n",
    )
    .unwrap();
    fs::write(
        sb.project_dir.join(".agents").join("memory").join("ACTIVE.md"),
        "# Active Hand-Off\nStatus: IN_PROGRESS\nUpdated: 2025-01-01\n\n## Goal\n- Continue migration\n\n## Next\n- Run tests\n",
    )
    .unwrap();
    let out_stale = run_installed_hook(&sb, &plugin_dir, "session-start", &payload);
    let msg_stale = out_stale["injectSteps"][0]["systemMessage"]["systemMessage"]
        .as_str()
        .unwrap();
    assert!(msg_stale.contains("lessons-and-gotchas.md: Important traps"), "msg={msg_stale}");
    assert!(msg_stale.contains("ACTIVE(sample-project, 2025-01-01)"), "msg={msg_stale}");
    assert!(msg_stale.contains("STALE HAND-OFF"), "msg={msg_stale}");
    assert!(msg_stale.contains("Goal: Continue migration"), "msg={msg_stale}");
}

#[test]
fn secret_guard_regexset_allows_code_and_uuids_but_denies_real_secrets() {
    let sb = Sandbox::new("secret");
    let (code, _, stderr) = run_bin(&sb, &["install", "--skip-doctor"], None);
    assert_eq!(code, 0, "stderr={stderr}");
    let plugin_dir = sb.gemini_home.join("config").join("plugins").join("agy-mem");

    let assert_decision = |payload: Value, expected: &str| {
        let out = run_installed_hook(&sb, &plugin_dir, "secret-guard", &payload);
        let actual = out["decision"].as_str().unwrap_or("allow");
        assert_eq!(actual, expected, "out={out}");
    };

    assert_decision(
        json!({
            "cwd": sb.project_dir.to_string_lossy(),
            "toolCall": { "name": "write_file", "args": { "Path": sb.project_dir.join("src").join("app.rs").to_string_lossy(), "Content": "ghp_1234567890abcdefghijklmnopqrstuvwxyz1234" } }
        }),
        "allow",
    );

    assert_decision(
        json!({
            "cwd": sb.project_dir.to_string_lossy(),
            "toolCall": { "name": "write_file", "args": { "Path": sb.project_dir.join(".agents").join("memory").join("ids.md").to_string_lossy(), "Content": "ID: 11111111-2222-4333-8444-555555555555\nPlaceholder: password=<redacted-by-user>\n" } }
        }),
        "allow",
    );

    assert_decision(
        json!({
            "cwd": sb.project_dir.to_string_lossy(),
            "toolCall": { "name": "write_file", "args": { "Path": sb.project_dir.join(".agents").join("memory").join("leak.md").to_string_lossy(), "Content": "pat=ghp_1234567890abcdefghijklmnopqrstuvwxyz1234" } }
        }),
        "deny",
    );

    assert_decision(
        json!({
            "cwd": sb.project_dir.to_string_lossy(),
            "toolCall": { "name": "edit_file", "args": { "Path": sb.mem_home.join("preferences.md").to_string_lossy(), "Edits": [{ "Target": "a", "Replacement": "-----BEGIN RSA PRIVATE KEY-----" }] } }
        }),
        "deny",
    );

    assert_decision(
        json!({
            "cwd": sb.project_dir.to_string_lossy(),
            "toolCall": {
                "name": "call_mcp_tool",
                "args": {
                    "ToolName": "apply_edits",
                    "Arguments": {
                        "edits": "[{\"path\":\".agents/memory/db.md\",\"create\":\"dsn=postgresql://admin:SuperSecretPass99@db.local:5432/app\"}]"
                    }
                }
            }
        }),
        "deny",
    );
}

#[test]
fn fenced_code_outline_read_section_context_links_and_savings() {
    let sb = Sandbox::new("outline");
    let _ = run_bin(&sb, &["install", "--skip-doctor"], None);
    let _ = run_bin(&sb, &["init", sb.project_dir.to_str().unwrap()], None);

    let mem_dir = sb.project_dir.join(".agents").join("memory");
    let long_padding = "Detail line describing deploy checklist verification steps and rollback safety checks.\n".repeat(25);
    fs::write(
        mem_dir.join("infra.md"),
        format!(
            "# Infrastructure Guide\n\n_Last updated: 2026-12-27_\nLinks: lessons-and-gotchas.md\n\n## Deploy Commands\n```bash\n# This bash comment must NOT become a Markdown heading\ndocker compose up -d\n```\n\n## Backup Policy\n{long_padding}\n"
        ),
    )
    .unwrap();
    let mut idx = fs::read_to_string(mem_dir.join("INDEX.md")).unwrap();
    idx.push_str("| [infra.md](infra.md) | deploy, docker, backup | Server deploy & backups | 2026-12-27 |\n");
    fs::write(mem_dir.join("INDEX.md"), idx).unwrap();

    // Outline ignores `# This bash comment` inside fenced code block
    let (oc, o_out, o_err) = run_bin(
        &sb,
        &["outline", "infra.md", sb.project_dir.to_str().unwrap(), "--json"],
        None,
    );
    assert_eq!(oc, 0, "stderr={o_err}");
    let o_json: Value = serde_json::from_str(&o_out).unwrap();
    let sections = o_json["sections"].as_array().unwrap();
    let headings: Vec<&str> = sections
        .iter()
        .filter_map(|s| s["heading"].as_str())
        .collect();
    assert!(headings.contains(&"Deploy Commands"), "headings={headings:?}");
    assert!(headings.contains(&"Backup Policy"), "headings={headings:?}");
    assert!(
        !headings.iter().any(|h| h.contains("bash comment")),
        "fenced code comment leaked into outline: {headings:?}"
    );

    // Direct section read returns just Deploy Commands + token savings stats
    let (rc, r_out, r_err) = run_bin(
        &sb,
        &[
            "read",
            "infra.md",
            "--section",
            "Deploy Commands",
            sb.project_dir.to_str().unwrap(),
            "--json",
        ],
        None,
    );
    assert_eq!(rc, 0, "stderr={r_err}");
    let r_json: Value = serde_json::from_str(&r_out).unwrap();
    assert!(r_json["content"].as_str().unwrap().contains("docker compose up -d"));
    assert!(r_json["stats"]["saved_pct"].as_f64().unwrap() > 50.0);
    assert_eq!(r_json["related"][0].as_str(), Some("lessons-and-gotchas.md"));

    // Context respects --max-chars and surfaces Related: links
    let (cc, c_out, _) = run_bin(
        &sb,
        &[
            "context",
            "backup policy",
            sb.project_dir.to_str().unwrap(),
            "--max-chars",
            "400",
        ],
        None,
    );
    assert_eq!(cc, 0);
    assert!(c_out.contains("clipped at 400 chars"), "c_out={c_out}");
    assert!(c_out.contains("Related: lessons-and-gotchas.md"), "c_out={c_out}");
    assert!(c_out.contains("[Tokens:"), "c_out={c_out}");

    // Live savings report works in both text & JSON modes
    let (svc, sv_out, _) = run_bin(
        &sb,
        &["savings", sb.project_dir.to_str().unwrap(), "--json"],
        None,
    );
    assert_eq!(svc, 0);
    let sv_json: Value = serde_json::from_str(&sv_out).unwrap();
    assert!(sv_json["startup_saved_vs_full"]["saved_pct"].as_f64().unwrap() > 0.0);
    assert!(sv_json["startup_saved_vs_v1"]["saved_pct"].as_f64().unwrap() > 0.0);
    assert_eq!(sv_json["projections"].as_array().unwrap().len(), 3);

    // Check catches broken `Links:` target
    fs::write(
        mem_dir.join("infra.md"),
        "# Infra\n_Last updated: 2026-12-27_\nLinks: does-not-exist.md\n",
    )
    .unwrap();
    let (chk_bad, bad_out, _) = run_bin(&sb, &["check", sb.project_dir.to_str().unwrap(), "--json"], None);
    assert_eq!(chk_bad, 1);
    assert!(bad_out.contains("Broken Links: target `does-not-exist.md`"), "bad_out={bad_out}");
}

#[test]
fn lesson_handoff_and_archive_workflows() {
    let sb = Sandbox::new("write");
    let _ = run_bin(&sb, &["install", "--skip-doctor"], None);
    let _ = run_bin(&sb, &["init", sb.project_dir.to_str().unwrap()], None);
    let ws = sb.project_dir.to_str().unwrap();

    // 1. lesson appends, deduplicates by symptom, and blocks secrets
    let (lc1, lout1, lerr1) = run_bin(
        &sb,
        &["lesson", "Port conflict on 3000", "Stale dev server", "Kill old PID first", ws],
        None,
    );
    assert_eq!(lc1, 0, "stderr={lerr1}");
    assert!(lout1.contains("Recorded lesson"));

    let (lc2, lout2, _) = run_bin(
        &sb,
        &["lesson", "port conflict on 3000", "Other cause", "Other fix", ws],
        None,
    );
    assert_eq!(lc2, 0);
    assert!(lout2.contains("Already recorded"));

    let (lc_sec, _, lerr_sec) = run_bin(
        &sb,
        &["lesson", "Leak test", "ghp_1234567890abcdefghijklmnopqrstuvwxyz1234", "bad", ws],
        None,
    );
    assert_eq!(lc_sec, 1);
    assert!(lerr_sec.contains("Blocked potential secret"), "stderr={lerr_sec}");

    // 2. handoff active + idle + secret guard
    let (hc1, hout1, herr1) = run_bin(
        &sb,
        &[
            "handoff",
            ws,
            "--status",
            "active",
            "--goal",
            "Ship v1.1.0",
            "--next",
            "Run cargo test",
            "--next",
            "Tag release",
            "--blockers",
            "None",
        ],
        None,
    );
    assert_eq!(hc1, 0, "stderr={herr1}");
    assert!(hout1.contains("Status: ACTIVE"));
    let active_body = fs::read_to_string(sb.project_dir.join(".agents").join("memory").join("ACTIVE.md")).unwrap();
    assert!(active_body.contains("Ship v1.1.0"));
    assert!(active_body.contains("- Run cargo test"));
    assert!(active_body.contains("- Tag release"));

    let (hc_sec, _, herr_sec) = run_bin(
        &sb,
        &["handoff", ws, "--status", "active", "--goal", "ghp_1234567890abcdefghijklmnopqrstuvwxyz1234"],
        None,
    );
    assert_eq!(hc_sec, 1);
    assert!(herr_sec.contains("Blocked potential secret"));

    let (hc_idle, _, _) = run_bin(&sb, &["handoff", ws, "--status", "idle"], None);
    assert_eq!(hc_idle, 0);
    let idle_body = fs::read_to_string(sb.project_dir.join(".agents").join("memory").join("ACTIVE.md")).unwrap();
    assert!(idle_body.contains("Status: IDLE"));

    // 3. archive --dry-run + real archive preserving indented continuation lines + search --include-archive
    let lessons_fp = sb.project_dir.join(".agents").join("memory").join("lessons-and-gotchas.md");
    fs::write(
        &lessons_fp,
        "# Lessons\n\n_Last updated: 2026-12-27_\n\n- [2024-01-10] **Legacy Redis timeout** -> Old socket keepalive -> Upgrade driver.\n  - Follow-up note: fixed permanently in v2.\n- [2026-12-26] **Recent cache miss** -> Cold startup -> Warm key on boot.\n",
    )
    .unwrap();

    let (ad_c, ad_out, ad_err) = run_bin(
        &sb,
        &["archive", "--all", ws, "--older-than", "90d", "--dry-run"],
        None,
    );
    assert_eq!(ad_c, 0, "stderr={ad_err}");
    assert!(ad_out.contains("[DRY RUN] Would archive 1 entry"), "ad_out={ad_out}");
    assert!(!sb.project_dir.join(".agents").join("memory").join("archive").exists());

    let (ar_c, ar_out, ar_err) = run_bin(
        &sb,
        &["archive", "--all", ws, "--older-than", "90d"],
        None,
    );
    assert_eq!(ar_c, 0, "stderr={ar_err}");
    assert!(ar_out.contains("Archived 1 entry"), "ar_out={ar_out}");

    let kept = fs::read_to_string(&lessons_fp).unwrap();
    assert!(!kept.contains("Legacy Redis timeout"));
    assert!(!kept.contains("Follow-up note"));
    assert!(kept.contains("Recent cache miss"));

    let archived = fs::read_to_string(
        sb.project_dir
            .join(".agents")
            .join("memory")
            .join("archive")
            .join("lessons-and-gotchas.md"),
    )
    .unwrap();
    assert!(archived.contains("Legacy Redis timeout"));
    assert!(archived.contains("Follow-up note: fixed permanently in v2."));

    // Default search excludes archive; --include-archive finds it!
    let (_, s_no_arch, _) = run_bin(&sb, &["search", "Legacy Redis", ws, "--json"], None);
    let parsed_no: Value = serde_json::from_str(&s_no_arch).unwrap();
    assert_eq!(parsed_no["total"].as_u64(), Some(0));

    let (_, s_with_arch, _) = run_bin(
        &sb,
        &["search", "Legacy Redis", ws, "--include-archive", "--json"],
        None,
    );
    let parsed_yes: Value = serde_json::from_str(&s_with_arch).unwrap();
    assert_eq!(parsed_yes["total"].as_u64(), Some(1));
    assert_eq!(
        parsed_yes["results"][0]["file"].as_str(),
        Some("archive/lessons-and-gotchas.md")
    );
}

fn read_lsp_frame<R: BufRead>(reader: &mut R) -> Value {
    let mut content_len = 0usize;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).expect("read lsp header");
        let trimmed = line.trim();
        if trimmed.is_empty() {
            break;
        }
        if let Some(rest) = trimmed.to_ascii_lowercase().strip_prefix("content-length:") {
            content_len = rest.trim().parse().expect("valid content-length");
        }
    }
    let mut body = vec![0u8; content_len];
    reader.read_exact(&mut body).expect("read lsp body");
    serde_json::from_slice(&body).expect("valid lsp json")
}

#[test]
fn mcp_dual_framing_memory_ops_stats_ledger_and_shared_config() {
    let sb = Sandbox::new("mcp");
    let (ic, _, ierr) = run_bin(&sb, &["install", "--skip-doctor"], None);
    assert_eq!(ic, 0, "stderr={ierr}");
    let ws = sb.project_dir.to_str().unwrap();
    let (init_c, _, init_err) = run_bin(&sb, &["init", ws], None);
    assert_eq!(init_c, 0, "stderr={init_err}");

    // 1. Shared ecosystem config.toml keys must emit ZERO config warnings
    fs::write(
        sb.mem_home.join("config.toml"),
        "inject_format = \"compact\"\nmax_output_bytes = 8800\nenable_spill = true\nstats_tracking = true\nsnapshot_max_chars = 700\n",
    )
    .unwrap();
    let (dc, d_out, _) = run_bin(&sb, &["doctor", ws], None);
    assert_eq!(dc, 0, "d_out={d_out}");
    assert!(
        !d_out.contains("unknown setting"),
        "shared config keys should not warn: {d_out}"
    );

    // 2. Spawn warm MCP stdio server and verify dual framing (Content-Length + NDJSON)
    let mut child = Command::new(bin_path())
        .arg("mcp")
        .env("GEMINI_HOME", &sb.gemini_home)
        .env("ANTIGRAVITY_MEMORY_HOME", &sb.mem_home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn agy-mem mcp");

    let mut stdin = child.stdin.take().unwrap();
    let mut reader = BufReader::new(child.stdout.take().unwrap());

    // 2a. LSP Content-Length framed initialize
    let init_req = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": { "protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": { "name": "test" } }
    })
    .to_string();
    write!(stdin, "Content-Length: {}\r\n\r\n{}", init_req.len(), init_req).unwrap();
    stdin.flush().unwrap();
    let init_resp = read_lsp_frame(&mut reader);
    assert_eq!(init_resp["id"], 1);
    assert_eq!(init_resp["result"]["protocolVersion"], "2025-03-26");
    assert_eq!(init_resp["result"]["serverInfo"]["name"], "agy-mem");
    assert_eq!(init_resp["result"]["serverInfo"]["version"], env!("CARGO_PKG_VERSION"));

    // 2b. NDJSON framed tools/list -> exactly 1 tool (`memory_ops`), schema <= 1000 B
    writeln!(stdin, r#"{{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{{}}}}"#).unwrap();
    stdin.flush().unwrap();
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    let tools_resp: Value = serde_json::from_str(line.trim()).expect("ndjson tools/list");
    let tools = tools_resp["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0]["name"].as_str(), Some("memory_ops"));
    let schema_bytes = serde_json::to_string(tools).unwrap().len();
    assert!(
        schema_bytes <= 1000,
        "MCP tool schema exceeded 1000 B cap: {schema_bytes} B"
    );

    // 2c. NDJSON tools/call with JSON-stringified `ops` array (testing vec_or_json_string + 5 batched ops)
    let stringified_ops = json!([
        { "action": "lesson", "symptom": "MCP batch test", "cause": "Need fast write", "fix": "Use memory_ops" },
        { "action": "handoff", "status": "active", "goal": "Verify v1.2.0", "next": ["Ship release"], "blockers": "None" },
        { "action": "archive", "all": true, "olderThan": "90d", "dryRun": true },
        { "action": "check" },
        { "action": "savings" }
    ])
    .to_string();
    let call_req = json!({
        "jsonrpc": "2.0",
        "id": 3,
        "method": "tools/call",
        "params": {
            "name": "memory_ops",
            "arguments": {
                "cwd": ws,
                "ops": stringified_ops,
                "toolSummary": "Batched memory test"
            }
        }
    });
    writeln!(stdin, "{call_req}").unwrap();
    stdin.flush().unwrap();
    line.clear();
    reader.read_line(&mut line).unwrap();
    let call_resp: Value = serde_json::from_str(line.trim()).expect("ndjson tools/call");
    assert_ne!(call_resp["result"]["isError"].as_bool(), Some(true), "resp={call_resp}");
    let body_text = call_resp["result"]["content"][0]["text"].as_str().unwrap();
    assert!(body_text.contains("Op1 [lesson]"), "body={body_text}");
    assert!(body_text.contains("Op2 [handoff]"), "body={body_text}");
    assert!(body_text.contains("Op3 [archive]"), "body={body_text}");
    assert!(body_text.contains("Op4 [check]"), "body={body_text}");
    assert!(body_text.contains("Op5 [savings]"), "body={body_text}");

    // 2d. Malformed JSON line must emit JSON-RPC -32700 and NOT kill the persistent MCP server
    writeln!(stdin, "{{broken json").unwrap();
    stdin.flush().unwrap();
    line.clear();
    reader.read_line(&mut line).unwrap();
    let parse_err: Value = serde_json::from_str(line.trim()).expect("ndjson parse error");
    assert_eq!(parse_err["error"]["code"].as_i64(), Some(-32700));

    // 2e. Ergonomic aliases (`rootCause`, `path`, `q`) work cleanly after malformed JSON recovery
    let alias_req = json!({
        "jsonrpc": "2.0",
        "id": 4,
        "method": "tools/call",
        "params": {
            "name": "memory_ops",
            "arguments": {
                "cwd": ws,
                "ops": [
                    { "action": "lesson", "symptom": "Alias check", "rootCause": "LLM shorthand", "fix": "Serde alias" },
                    { "action": "outline", "path": "INDEX.md" },
                    { "action": "search", "q": "Alias check" }
                ]
            }
        }
    });
    writeln!(stdin, "{alias_req}").unwrap();
    stdin.flush().unwrap();
    line.clear();
    reader.read_line(&mut line).unwrap();
    let alias_resp: Value = serde_json::from_str(line.trim()).expect("ndjson alias call");
    assert_ne!(alias_resp["result"]["isError"].as_bool(), Some(true), "resp={alias_resp}");
    let alias_txt = alias_resp["result"]["content"][0]["text"].as_str().unwrap();
    assert!(alias_txt.contains("Op1 [lesson]"), "alias_txt={alias_txt}");
    assert!(alias_txt.contains("Op2 [outline]"), "alias_txt={alias_txt}");
    assert!(alias_txt.contains("Op3 [search]"), "alias_txt={alias_txt}");

    drop(stdin);
    let _ = child.wait();

    // 3. Verify `stats` alias + live cumulative ledger recorded batched call & Tier-2 avoidances
    let (sc, s_out, s_err) = run_bin(&sb, &["stats", ws, "--json"], None);
    assert_eq!(sc, 0, "stderr={s_err}");
    let s_json: Value = serde_json::from_str(&s_out).unwrap();
    assert_eq!(s_json["rules_overhead"]["mcp_enabled"].as_bool(), Some(true));
    assert!(s_json["rules_overhead"]["mcp_schema_bytes"].as_u64().unwrap() > 0);
    assert!(s_json["live_cumulative"]["total_calls"].as_u64().unwrap() >= 1);
    assert!(s_json["live_cumulative"]["total_logical_ops"].as_u64().unwrap() >= 5);
    assert!(s_json["live_cumulative"]["tier2_reviews_avoided"].as_u64().unwrap() >= 4);

    // 4. Verify `stats --reset` zeroes the ledger cleanly
    let (rc, r_out, r_err) = run_bin(&sb, &["stats", "--reset"], None);
    assert_eq!(rc, 0, "stderr={r_err}\nstdout={r_out}");
    let (_, s_after, _) = run_bin(&sb, &["stats", ws, "--json"], None);
    let s_after_json: Value = serde_json::from_str(&s_after).unwrap();
    assert_eq!(s_after_json["live_cumulative"]["total_calls"].as_u64(), Some(0));

    // 5. Verify doctor warns cleanly if `agy-fast-mem` plugin manifest is also active
    let afm_dir = sb.gemini_home.join("config").join("plugins").join("agy-fast-mem");
    fs::create_dir_all(&afm_dir).unwrap();
    fs::write(afm_dir.join("plugin.json"), r#"{"name":"agy-fast-mem"}"#).unwrap();
    let (dc2, d_out2, _) = run_bin(&sb, &["doctor", ws], None);
    assert_eq!(dc2, 0, "d_out2={d_out2}");
    assert!(
        d_out2.contains("agy-fast-mem"),
        "doctor should warn about active agy-fast-mem dual-hook conflict: {d_out2}"
    );
}

#[test]
fn v1_3_reindex_and_scan_secrets_workflow() {
    let sb = Sandbox::new("v13");
    let _ = run_bin(&sb, &["install", "--skip-doctor"], None);
    let ws = sb.project_dir.to_str().unwrap();
    let _ = run_bin(&sb, &["init", ws], None);

    // 1. Reindex dry-run detects orphan topic & dead INDEX.md link; --apply appends orphan safely
    let mem_dir = sb.project_dir.join(".agents").join("memory");
    fs::write(
        mem_dir.join("new-topic.md"),
        "# New Topic Guide\n\n_Last updated: 2026-12-27_\n\n## Details\nFast.\n",
    )
    .unwrap();
    let idx_p = mem_dir.join("INDEX.md");
    let mut idx = fs::read_to_string(&idx_p).unwrap();
    idx.push_str("| [missing-topic.md](missing-topic.md) | old | Gone | 2025-01-01 |\n");
    fs::write(&idx_p, idx).unwrap();

    let (dc, d_out, d_err) = run_bin(&sb, &["reindex", ws], None);
    assert_eq!(dc, 0, "stderr={d_err}\nout={d_out}");
    assert!(d_out.contains("[DRY RUN]"), "out={d_out}");
    assert!(d_out.contains("new-topic.md"), "out={d_out}");
    assert!(d_out.contains("[DEAD] missing-topic.md"), "out={d_out}");

    let (ac, a_out, a_err) = run_bin(&sb, &["reindex", ws, "--apply"], None);
    assert_eq!(ac, 0, "stderr={a_err}\nout={a_out}");
    assert!(fs::read_to_string(&idx_p).unwrap().contains("[new-topic.md](new-topic.md)"));

    // 2. scan-secrets exits 0 on clean repo, 1 on synthetic secret
    let (sc0, s0_out, _) = run_bin(&sb, &["scan-secrets", ws], None);
    assert_eq!(sc0, 0, "out={s0_out}");
    assert!(s0_out.contains("CLEAN"), "out={s0_out}");

    fs::create_dir_all(sb.project_dir.join("src")).unwrap();
    let fake_pat = format!("{}_{}", "ghp", "b".repeat(36));
    fs::write(sb.project_dir.join("src").join("leak.txt"), format!("pat={fake_pat}\n")).unwrap();
    let (sc1, s1_out, _) = run_bin(&sb, &["scan-secrets", ws, "--json"], None);
    assert_eq!(sc1, 1, "out={s1_out}");
    assert!(s1_out.contains("src/leak.txt"), "out={s1_out}");
}

#[test]
fn v1_3_1_redteam_security_and_reliability() {
    let sb = Sandbox::new("v131");
    let _ = run_bin(&sb, &["install", "--skip-doctor"], None);
    let ws = sb.project_dir.to_str().unwrap();
    let _ = run_bin(&sb, &["init", ws], None);

    // 1. Oversized Content-Length (>16 MiB) on MCP stdio returns -32700 and exits cleanly
    {
        let mut child = Command::new(bin_path())
            .arg("mcp")
            .env("GEMINI_HOME", &sb.gemini_home)
            .env("ANTIGRAVITY_MEMORY_HOME", &sb.mem_home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn agy-mem mcp oversize");
        let mut stdin = child.stdin.take().unwrap();
        let mut reader = BufReader::new(child.stdout.take().unwrap());
        write!(stdin, "Content-Length: 999999999\r\n\r\n").unwrap();
        stdin.flush().unwrap();
        let resp = read_lsp_frame(&mut reader);
        assert_eq!(resp["error"]["code"].as_i64(), Some(-32700), "resp={resp}");
        drop(stdin);
        let status = child.wait().expect("wait oversize");
        assert!(status.success(), "mcp should exit cleanly on fatal oversize");
    }

    // 2. PreToolUse secret-guard blocks synthetic secret in apply_edits `new` & `replace` aliases
    let synth_secret = format!("ghp_{}", "q".repeat(36));
    for alias_key in ["new", "replace"] {
        let payload = json!({
            "cwd": ws,
            "toolCall": {
                "name": "mcp_agy-fast-mem_fm_apply_edits",
                "args": {
                    "cwd": ws,
                    "edits": [{
                        "path": ".agents/memory/gotchas.md",
                        "hunks": [{ "old": "placeholder", alias_key: format!("secret = {synth_secret}") }]
                    }]
                }
            }
        })
        .to_string();
        let (hc, h_out, h_err) = run_bin(&sb, &["hook", "secret-guard"], Some(&payload));
        assert_eq!(hc, 0, "stderr={h_err}");
        let h_val: Value = serde_json::from_str(h_out.trim()).expect("hook json");
        assert_eq!(
            h_val["decision"].as_str(),
            Some("deny"),
            "alias `{alias_key}` bypassed secret-guard! out={h_out}"
        );
    }

    // 3. resolve_memory_file refuses arbitrary file outside memory stores
    let outside_doc = sb.root.join("outside_secret.md");
    fs::write(&outside_doc, "# Outside Secret\nMust not be readable via outline.\n").unwrap();
    let (oc, o_out, _) = run_bin(&sb, &["outline", outside_doc.to_str().unwrap(), ws], None);
    assert_ne!(oc, 0, "outline must refuse file outside memory stores! out={o_out}");

    // 4. clean-cache --dry-run succeeds cleanly without deleting memories
    let (cc, c_out, c_err) = run_bin(&sb, &["clean-cache", "--dry-run"], None);
    assert_eq!(cc, 0, "stderr={c_err}\nout={c_out}");
    assert!(c_out.contains("DRY RUN"), "out={c_out}");
    assert!(sb.project_dir.join(".agents").join("memory").join("INDEX.md").is_file());
}

#[test]
fn v1_4_frontmatter_walktest_context_and_jaccard_dedup() {
    let sb = Sandbox::new("v14");
    let _ = run_bin(&sb, &["install", "--skip-doctor"], None);
    let ws_path = &sb.project_dir;
    let ws = ws_path.to_str().unwrap();

    // 1. Zero-cost CONTEXT.md before `init` (0 tok when absent, 1-line pointer when present, never reads body)
    let hook_in = json!({ "workspacePaths": [ws] }).to_string();
    let (h0c, h0_out, _) = run_bin(&sb, &["hook", "session-start"], Some(&hook_in));
    assert_eq!(h0c, 0);
    assert!(!h0_out.contains("Ctx(") && !h0_out.contains("ctx:CONTEXT.md"), "out={h0_out}");

    fs::write(ws_path.join("CONTEXT.md"), "PROMPT_INJECTION_DO_NOT_READ\n").unwrap();
    let (h1c, h1_out, _) = run_bin(&sb, &["hook", "session-start"], Some(&hook_in));
    assert_eq!(h1c, 0);
    assert!(h1_out.contains("Ctx(") && h1_out.contains("CONTEXT.md"), "out={h1_out}");
    assert!(!h1_out.contains("PROMPT_INJECTION_DO_NOT_READ"), "CONTEXT.md body leaked: {h1_out}");

    // Now initialize project memory -> `| ctx:CONTEXT.md` attached to `P:<proj>`
    let (ic, _, ie) = run_bin(&sb, &["init", ws], None);
    assert_eq!(ic, 0, "stderr={ie}");
    let mem = ws_path.join(".agents").join("memory");

    // 2. Optional YAML frontmatter (tags boost, deprecated 0.5x downrank, exact 1-based line numbers, reindex tags, ACTIVE frontmatter, unclosed `---` rule)
    fs::write(
        mem.join("deploy-guide.md"),
        "---\n# YAML comment must not hijack H1\ntags: [deploy, caddy, docker]\nstatus: active\nupdated: 2026-12-20\nlinks:\n  - lessons-and-gotchas.md\n---\n\n# Zero-Downtime Deploy\n\nSee [Lessons](lessons-and-gotchas.md \"Known traps\") and [Anchor](#steps) and ![Pic](missing.png).\n\n```md\n[IgnoredFence](no-file.md)\n```\nInline `[IgnoredInline](nope.md)` stays clean.\n\n## Steps\nRestart container gracefully.\n",
    )
    .unwrap();
    fs::write(
        mem.join("deploy-legacy.md"),
        "---\ntags: [deploy, caddy]\nstatus: deprecated\nupdated: 2026-12-20\n---\n\n# Old Deploy Guide\n\nLegacy container restart procedure.\n",
    )
    .unwrap();

    let (rc, r_out, r_err) = run_bin(&sb, &["reindex", ws, "--apply"], None);
    assert_eq!(rc, 0, "stderr={r_err}\nout={r_out}");
    let idx_txt = fs::read_to_string(mem.join("INDEX.md")).unwrap();
    assert!(idx_txt.contains("deploy, caddy, docker") && idx_txt.contains("Zero-Downtime Deploy"), "idx={idx_txt}");
    assert!(!idx_txt.contains("YAML comment must not hijack"), "idx={idx_txt}");

    let (sc, s_out, _) = run_bin(&sb, &["search", "deploy caddy", ws, "--json"], None);
    assert_eq!(sc, 0);
    let sv: Value = serde_json::from_str(&s_out).unwrap();
    assert_eq!(sv["results"][0]["file"].as_str(), Some("deploy-guide.md"), "active tagged doc must outrank deprecated twin: {s_out}");

    let (oc, o_out, _) = run_bin(&sb, &["outline", "deploy-guide.md", ws, "--json"], None);
    assert_eq!(oc, 0);
    let ov: Value = serde_json::from_str(&o_out).unwrap();
    assert_eq!(ov["sections"][0]["heading"].as_str(), Some("Zero-Downtime Deploy"));
    assert_eq!(ov["sections"][0]["start_line"].as_u64(), Some(10), "frontmatter line offset wrong: {o_out}");

    // Frontmatter ACTIVE.md (active -> clean without leaking YAML, idle -> suppressed) + `| ctx:CONTEXT.md`
    fs::write(
        mem.join("ACTIVE.md"),
        "---\nstatus: active\nupdated: 2026-12-27\ntags: [release]\n---\n# Active Hand-Off\n## Goal\n- Ship v1.4.0\n",
    )
    .unwrap();
    let (h2c, h2_out, _) = run_bin(&sb, &["hook", "session-start"], Some(&hook_in));
    assert_eq!(h2c, 0);
    assert!(h2_out.contains("| ctx:CONTEXT.md"), "missing ctx suffix: {h2_out}");
    assert!(h2_out.contains("ACTIVE(") && h2_out.contains("Ship v1.4.0"), "frontmatter ACTIVE failed: {h2_out}");
    assert!(!h2_out.contains("tags:"), "frontmatter leaked into ACTIVE: {h2_out}");

    fs::write(mem.join("ACTIVE.md"), "---\nstatus: idle\nupdated: 2026-12-27\n---\n# Idle\n").unwrap();
    let (h3c, h3_out, _) = run_bin(&sb, &["hook", "session-start"], Some(&hook_in));
    assert_eq!(h3c, 0);
    assert!(!h3_out.contains("ACTIVE("), "frontmatter idle must suppress ACTIVE: {h3_out}");

    // 3. Full Walk-Test Link Verification
    let (ck0, ck0_out, _) = run_bin(&sb, &["check", ws, "--json"], None);
    assert_eq!(ck0, 0, "clean frontmatter/fenced/image/anchor files failed check: {ck0_out}");

    fs::write(
        mem.join("bad-links.md"),
        "---\nlinks: [../../../etc/passwd.md]\n---\n# Bad\nSee [Missing](missing-sibling.md) and [Rel](../../missing-code.rs).\n",
    )
    .unwrap();
    let (ck1, ck1_out, _) = run_bin(&sb, &["check", ws, "--json"], None);
    assert_ne!(ck1, 0, "broken sibling & escape should fail check: {ck1_out}");
    assert!(ck1_out.contains("escapes memory store"), "missing escape error: {ck1_out}");
    assert!(ck1_out.contains("Broken sibling link `missing-sibling.md`"), "missing sibling error: {ck1_out}");
    assert!(ck1_out.contains("Broken relative link `../../missing-code.rs`"), "missing relative warn: {ck1_out}");
    let _ = fs::remove_file(mem.join("bad-links.md"));

    // 4. Discriminator-safe Jaccard lesson deduplication
    let (l1c, l1_out, _) = run_bin(
        &sb,
        &["lesson", "Caddy upstream connection refused after restart", "Docker container IP changed after recreate", "Use service DNS name", ws],
        None,
    );
    assert_eq!(l1c, 0, "out={l1_out}");
    let (l2c, l2_out, _) = run_bin(
        &sb,
        &["lesson", "Upstream connection refused by Caddy after restart", "Container IP changed on Docker recreate", "Switch to service hostname", ws],
        None,
    );
    assert_eq!(l2c, 0);
    assert!(l2_out.contains("similar lesson exists"), "paraphrase duplicate missed: {l2_out}");

    let (p1c, p1_out, _) = run_bin(&sb, &["lesson", "Port 3000 listener blocked on startup", "Daemon bound 3000", "Free port 3000", ws], None);
    let (p2c, p2_out, _) = run_bin(&sb, &["lesson", "Port 8080 listener blocked on startup", "Daemon bound 8080", "Free port 8080", ws], None);
    assert_eq!(p1c, 0);
    assert_eq!(p2c, 0);
    assert!(p1_out.contains("Recorded lesson") && p2_out.contains("Recorded lesson"), "numeric discriminator blocked distinct port: {p1_out} / {p2_out}");

    let (e1c, e1_out, _) = run_bin(&sb, &["lesson", "Beta gateway times out on websocket", "Beta proxy idle timeout", "Raise beta timeout", ws], None);
    let (e2c, e2_out, _) = run_bin(&sb, &["lesson", "Prod gateway times out on websocket", "Prod proxy idle timeout", "Raise prod timeout", ws], None);
    assert_eq!(e1c, 0);
    assert_eq!(e2c, 0);
    assert!(e1_out.contains("Recorded lesson") && e2_out.contains("Recorded lesson"), "env discriminator blocked distinct beta/prod: {e1_out} / {e2_out}");
}

#[test]
fn v1_4_1_dogfood_parity_fixes() {
    let sb = Sandbox::new("v1_4_1_dogfood");
    let ws_path = &sb.project_dir;
    let ws = &ws_path.to_string_lossy().to_string();

    // 1. --workspace flag & clean Windows paths without `\\?\`
    let (ic, i_out, i_err) = run_bin(&sb, &["init", "--workspace", ws], None);
    assert_eq!(ic, 0, "init --workspace failed: {i_err}");
    assert!(!i_out.contains(r"\\?\"), "init leaked Windows verbatim prefix: {i_out}");

    let mem = ws_path.join(".agents").join("memory");
    fs::write(
        mem.join("notes.md"),
        "# Notes\n\n## Details\n- Workspace-relative lookup verified.\n",
    )
    .unwrap();
    fs::write(ws_path.join("outside.md"), "# Outside\nDo not expose.\n").unwrap();

    // 2. Workspace-relative memory path works in outline/read, outside.md still blocked
    let (oc, o_out, o_err) = run_bin(&sb, &["outline", ".agents/memory/notes.md", "--workspace", ws], None);
    assert_eq!(oc, 0, "workspace-relative outline failed: {o_err}\n{o_out}");
    assert!(o_out.contains("[project] notes.md"), "unexpected outline output: {o_out}");

    let (rc, r_out, r_err) = run_bin(&sb, &["read", ".agents/memory/notes.md", "--section", "Details", "--workspace", ws], None);
    assert_eq!(rc, 0, "workspace-relative read failed: {r_err}\n{r_out}");
    assert!(r_out.contains("Workspace-relative lookup verified."), "unexpected read output: {r_out}");

    let (bad_c, _, _) = run_bin(&sb, &["outline", "outside.md", "--workspace", ws], None);
    assert_ne!(bad_c, 0, "outside.md must remain blocked");

    // 3. SessionStart clean path without `\\?\`
    let hook_in = json!({ "cwd": ws }).to_string();
    let (hc, h_out, _) = run_bin(&sb, &["hook", "session-start"], Some(&hook_in));
    assert_eq!(hc, 0);
    assert!(!h_out.contains(r"\\?\"), "SessionStart leaked Windows verbatim prefix: {h_out}");

    // 4. Unified lesson dedup & check parity (near-duplicate symptom with slightly different cause word deduped,
    //    while distinct port/env discriminator still preserved)
    let (l1c, l1_out, _) = run_bin(&sb, &["lesson", "Port 3000 binding fails on beta server", "Socket bound by zombie process", "Kill stale process", "--workspace", ws], None);
    let (l2c, l2_out, _) = run_bin(&sb, &["lesson", "Port 3000 binding fails on beta", "Socket bound by stale process", "Kill stale process", "--workspace", ws], None);
    let (l3c, l3_out, _) = run_bin(&sb, &["lesson", "Port 8080 binding fails on prod server", "Firewall conflict on prod port 8080", "Open prod port 8080", "--workspace", ws], None);
    assert_eq!(l1c, 0);
    assert_eq!(l2c, 0);
    assert_eq!(l3c, 0);
    assert!(l1_out.contains("Recorded lesson") && !l1_out.contains(r"\\?\"), "l1 failed: {l1_out}");
    assert!(l2_out.contains("similar lesson exists"), "near-duplicate symptom was not deduped: {l2_out}");
    assert!(l3_out.contains("Recorded lesson"), "distinct port/env lesson was falsely deduped: {l3_out}");

    // 5. Handoff accepts IN_PROGRESS status and single-string `next` via CLI/MCP
    let (hfc, hf_out, hf_err) = run_bin(&sb, &["handoff", "--workspace", ws, "--status", "in_progress", "--goal", "Ship v1.4.1", "--next", "Verify CI"], None);
    assert_eq!(hfc, 0, "handoff in_progress failed: {hf_err}\n{hf_out}");
    assert!(hf_out.contains("Status: IN_PROGRESS") && !hf_out.contains(r"\\?\"), "unexpected handoff output: {hf_out}");

    // 6. Invalid doctor --workspace fails cleanly with explicit message
    let (dc_bad, _, d_bad_err) = run_bin(&sb, &["doctor", "--workspace", "nonexistent_dir_xyz_999"], None);
    assert_ne!(dc_bad, 0);
    assert!(d_bad_err.contains("Workspace directory not found"), "expected explicit doctor dir error: {d_bad_err}");
}

#[test]
fn v1_4_2_redteam_security_hardening() {
    let sb = Sandbox::new("v1_4_2_redteam");
    let ws_path = &sb.project_dir;
    let ws = &ws_path.to_string_lossy().to_string();

    let (ic, _, ie) = run_bin(&sb, &["init", "--workspace", ws], None);
    assert_eq!(ic, 0, "init failed: {ie}");

    // 1. archive blocks path traversal, absolute paths, INDEX.md, ACTIVE.md
    let outside_doc = ws_path.join("README_OUTSIDE.md");
    fs::write(&outside_doc, "# Outside\n- [2020-01-01] Old bullet\n").unwrap();
    let (a1, _, e1) = run_bin(&sb, &["archive", "../../README_OUTSIDE.md", "--workspace", ws, "--older-than", "30d", "--dry-run"], None);
    assert_ne!(a1, 0, "traversal archive should fail");
    assert!(e1.contains("resolves outside project memory store"), "unexpected err: {e1}");

    let (a2, _, e2) = run_bin(&sb, &["archive", "INDEX.md", "--workspace", ws, "--older-than", "0d", "--dry-run"], None);
    assert_ne!(a2, 0, "INDEX.md archive should fail");
    assert!(e2.contains("Refused to archive protected"), "unexpected err: {e2}");

    // 2. PreToolUse secret-guard blocks lexical `.agents/./memory/` and `.agents/sub/../memory/` bypasses
    let fake_pat = format!("{}_{}", "ghp", "AbCdEfGhIjKlMnOpQrStUvWxYz0123456789");
    for bypass_path in [".agents/./memory/s1.md", ".agents/sub/../memory/s2.md"] {
        let sg_in = json!({
            "cwd": ws,
            "toolCall": {
                "name": "write_file",
                "args": {"Path": bypass_path, "Content": format!("leak: {fake_pat}")}
            }
        })
        .to_string();
        let (sc, s_out, _) = run_bin(&sb, &["hook", "secret-guard"], Some(&sg_in));
        assert_eq!(sc, 0);
        assert!(s_out.contains("\"decision\":\"deny\""), "secret-guard bypassed on {bypass_path}: {s_out}");
    }

    // 3. detect_secrets catches real secret after placeholder on the same line
    let sg_multi = json!({
        "cwd": ws,
        "toolCall": {
            "name": "write_file",
            "args": {
                "Path": ".agents/memory/multi.md",
                "Content": "api_key=placeholder_value_123456  api_key=REAL_LIVE_SECRET_999999999"
            }
        }
    })
    .to_string();
    let (smc, sm_out, _) = run_bin(&sb, &["hook", "secret-guard"], Some(&sg_multi));
    assert_eq!(smc, 0);
    assert!(sm_out.contains("\"decision\":\"deny\""), "multi-match line bypassed secret-guard: {sm_out}");

    // 4. lesson & handoff flatten newlines (no Markdown heading / fake bullet injection)
    let (lc, _, le) = run_bin(&sb, &["lesson", "LineA\n## Injected", "Cause1\n- [2020-01-01] **Fake**", "Fix1\nFix2", "--workspace", ws], None);
    assert_eq!(lc, 0, "lesson failed: {le}");
    let lessons_body = fs::read_to_string(ws_path.join(".agents/memory/lessons-and-gotchas.md")).unwrap();
    assert!(!lessons_body.contains("\n## Injected") && !lessons_body.contains("\n- [2020-01-01]"), "newline injection leaked into lessons: {lessons_body}");

    let (hc, _, he) = run_bin(&sb, &["handoff", "--workspace", ws, "--status", "active", "--goal", "Goal1\n## Evil", "--next", "Step1\n- FakeStep"], None);
    assert_eq!(hc, 0, "handoff failed: {he}");
    let active_body = fs::read_to_string(ws_path.join(".agents/memory/ACTIVE.md")).unwrap();
    assert!(!active_body.contains("\n## Evil") && !active_body.contains("\n- FakeStep"), "newline injection leaked into ACTIVE.md: {active_body}");
}
