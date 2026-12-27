use serde_json::{json, Value};
use std::fs;
use std::io::Write;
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
fn install_upgrade_skill_replace_node_doctor_and_uninstall() {
    let sb = Sandbox::new("install");
    let old_node_dir = sb
        .gemini_home
        .join("config")
        .join("plugins")
        .join("antigravity-memory-layer");
    fs::create_dir_all(&old_node_dir).unwrap();
    fs::write(old_node_dir.join("plugin.json"), "{}").unwrap();

    let (code, stdout, stderr) = run_bin(&sb, &["install", "--replace-node"], None);
    assert_eq!(code, 0, "stderr={stderr}\nstdout={stdout}");
    assert!(stdout.contains("STATUS: READY"), "stdout={stdout}");
    assert!(stdout.contains("[PASS] Bundled skill"), "stdout={stdout}");
    assert!(!old_node_dir.exists(), "old Node plugin should be removed");

    let plugin_dir = sb.gemini_home.join("config").join("plugins").join("agy-mem");
    assert!(plugin_dir.join("plugin.json").is_file());
    assert!(plugin_dir.join("hooks.json").is_file());
    assert!(plugin_dir.join("rules").join("AGENTS.md").is_file());
    let skill_path = plugin_dir.join("skills").join("agy-mem").join("SKILL.md");
    assert!(skill_path.is_file());
    let skill_text = fs::read_to_string(&skill_path).unwrap();
    assert!(skill_text.contains("name: agy-mem"));
    assert!(skill_text.contains("agy-mem savings"));

    // Rules file must remain compact (< 900 chars)
    let rules_text = fs::read_to_string(plugin_dir.join("rules").join("AGENTS.md")).unwrap();
    assert!(rules_text.chars().count() < 900, "rules too big: {}", rules_text.chars().count());

    // Customize preferences.md and re-install -> must preserve user edits
    let pref = sb.mem_home.join("preferences.md");
    fs::write(&pref, "# My Prefs\n_Last updated: 2026-12-27_\nPreserve me!\n").unwrap();
    let (code2, _, stderr2) = run_bin(&sb, &["install"], None);
    assert_eq!(code2, 0, "stderr={stderr2}");
    assert!(fs::read_to_string(&pref).unwrap().contains("Preserve me!"));

    // Uninstall removes plugin (including skill) but preserves user memories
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
