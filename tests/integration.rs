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
fn install_upgrade_replace_node_doctor_and_uninstall() {
    let sb = Sandbox::new("install");
    // Simulate an existing Node plugin to test --replace-node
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
    assert!(!old_node_dir.exists(), "old Node plugin should be removed");

    let plugin_dir = sb.gemini_home.join("config").join("plugins").join("agy-mem");
    assert!(plugin_dir.join("plugin.json").is_file());
    assert!(plugin_dir.join("hooks.json").is_file());
    assert!(plugin_dir.join("rules").join("AGENTS.md").is_file());

    // Customize preferences.md and re-install -> must preserve user edits
    let pref = sb.mem_home.join("preferences.md");
    fs::write(&pref, "# My Prefs\n_Last updated: 2026-12-27_\nPreserve me!\n").unwrap();
    let (code2, _, stderr2) = run_bin(&sb, &["install"], None);
    assert_eq!(code2, 0, "stderr={stderr2}");
    assert!(fs::read_to_string(&pref).unwrap().contains("Preserve me!"));

    // Uninstall removes plugin but preserves user memories
    let (code3, _, stderr3) = run_bin(&sb, &["uninstall"], None);
    assert_eq!(code3, 0, "stderr={stderr3}");
    assert!(!plugin_dir.exists());
    assert!(pref.is_file());
}

#[test]
fn session_start_via_shell_handles_idle_and_stale_active() {
    let sb = Sandbox::new("session");
    let (code, _, stderr) = run_bin(&sb, &["install", "--skip-doctor"], None);
    assert_eq!(code, 0, "stderr={stderr}");
    let plugin_dir = sb.gemini_home.join("config").join("plugins").join("agy-mem");

    let (ic, _, istderr) = run_bin(&sb, &["init", sb.project_dir.to_str().unwrap()], None);
    assert_eq!(ic, 0, "stderr={istderr}");

    // 1. Default ACTIVE.md is IDLE -> omitted from injection
    let out_idle = run_installed_hook(
        &sb,
        &plugin_dir,
        "session-start",
        &json!({
            "conversationId": "c1",
            "workspacePaths": [sb.project_dir.to_string_lossy()],
            "cwd": sb.project_dir.to_string_lossy(),
            "hookEventName": "SessionStart"
        }),
    );
    let msg_idle = out_idle["injectSteps"][0]["systemMessage"]["systemMessage"]
        .as_str()
        .expect("systemMessage string");
    assert!(msg_idle.contains("Global Memory Index"));
    assert!(msg_idle.contains("Project Memory Index: sample-project"));
    assert!(!msg_idle.contains("Active Hand-Off"));

    // 2. Old ACTIVE.md -> injected with STALE HAND-OFF warning
    fs::write(
        sb.project_dir.join(".agents").join("memory").join("ACTIVE.md"),
        "# Active Hand-Off\nStatus: IN_PROGRESS\nUpdated: 2025-01-01\n\n- Continue migration\n",
    )
    .unwrap();
    let out_stale = run_installed_hook(
        &sb,
        &plugin_dir,
        "session-start",
        &json!({
            "conversationId": "c2",
            "workspacePaths": [sb.project_dir.to_string_lossy()],
            "cwd": sb.project_dir.to_string_lossy(),
            "hookEventName": "SessionStart"
        }),
    );
    let msg_stale = out_stale["injectSteps"][0]["systemMessage"]["systemMessage"]
        .as_str()
        .unwrap();
    assert!(msg_stale.contains("STALE HAND-OFF"));
    assert!(msg_stale.chars().count() <= 3500);
}

#[test]
fn secret_guard_via_shell_allows_code_and_uuids_but_denies_real_secrets() {
    let sb = Sandbox::new("secret");
    let (code, _, stderr) = run_bin(&sb, &["install", "--skip-doctor"], None);
    assert_eq!(code, 0, "stderr={stderr}");
    let plugin_dir = sb.gemini_home.join("config").join("plugins").join("agy-mem");

    let assert_decision = |payload: Value, expected: &str| {
        let out = run_installed_hook(&sb, &plugin_dir, "secret-guard", &payload);
        let actual = out["decision"].as_str().unwrap_or("allow");
        assert_eq!(actual, expected, "out={out}");
    };

    // Normal code file -> allow
    assert_decision(
        json!({
            "cwd": sb.project_dir.to_string_lossy(),
            "toolCall": { "name": "write_file", "args": { "Path": sb.project_dir.join("src").join("app.rs").to_string_lossy(), "Content": "ghp_1234567890abcdefghijklmnopqrstuvwxyz1234" } }
        }),
        "allow",
    );

    // Memory file with UUID & commit hash -> allow (no false positive)
    assert_decision(
        json!({
            "cwd": sb.project_dir.to_string_lossy(),
            "toolCall": { "name": "write_file", "args": { "Path": sb.project_dir.join(".agents").join("memory").join("ids.md").to_string_lossy(), "Content": "ID: 11111111-2222-4333-8444-555555555555\nSHA: 80ac7bb\n" } }
        }),
        "allow",
    );

    // GitHub PAT in memory -> deny
    assert_decision(
        json!({
            "cwd": sb.project_dir.to_string_lossy(),
            "toolCall": { "name": "write_file", "args": { "Path": sb.project_dir.join(".agents").join("memory").join("leak.md").to_string_lossy(), "Content": "pat=ghp_1234567890abcdefghijklmnopqrstuvwxyz1234" } }
        }),
        "deny",
    );

    // PEM Private Key in custom ANTIGRAVITY_MEMORY_HOME -> deny
    assert_decision(
        json!({
            "cwd": sb.project_dir.to_string_lossy(),
            "toolCall": { "name": "edit_file", "args": { "Path": sb.mem_home.join("preferences.md").to_string_lossy(), "Edits": [{ "Target": "a", "Replacement": "-----BEGIN RSA PRIVATE KEY-----" }] } }
        }),
        "deny",
    );

    // JWT leak -> deny
    assert_decision(
        json!({
            "cwd": sb.project_dir.to_string_lossy(),
            "toolCall": { "name": "write_file", "args": { "Path": sb.project_dir.join(".agents").join("memory").join("jwt.md").to_string_lossy(), "Content": "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.SflKxwRJSMeKKF2QT4fwpMeJf36POk6yJV_adQssw5c" } }
        }),
        "deny",
    );

    // Batched apply_edits JSON string + relative path + DB URL password -> deny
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
fn bm25_fuzzy_search_context_and_check_work() {
    let sb = Sandbox::new("search");
    let _ = run_bin(&sb, &["install", "--skip-doctor"], None);
    let _ = run_bin(&sb, &["init", sb.project_dir.to_str().unwrap()], None);

    fs::write(
        sb.project_dir.join(".agents").join("memory").join("lessons-and-gotchas.md"),
        "# Lessons & Gotchas\n\n_Last updated: 2026-12-27_\n\n## Connection Pooling\n- [2026-12-27] **Database connection exhaustion** -> Missing singleton pool -> Reuse shared pool client.\n",
    )
    .unwrap();

    // Fuzzy typo query ("exhuastion" -> "exhaustion", "databse" -> "database")
    let (sc, s_out, _) = run_bin(
        &sb,
        &["search", "databse exhuastion", sb.project_dir.to_str().unwrap(), "--json"],
        None,
    );
    assert_eq!(sc, 0);
    let parsed: Value = serde_json::from_str(&s_out).unwrap();
    let results = parsed["results"].as_array().unwrap();
    assert!(!results.is_empty(), "fuzzy BM25 should find Connection Pooling");
    assert_eq!(results[0]["file"].as_str(), Some("lessons-and-gotchas.md"));

    // Context expands top section
    let (cc, c_out, _) = run_bin(
        &sb,
        &["context", "connection pooling", sb.project_dir.to_str().unwrap()],
        None,
    );
    assert_eq!(cc, 0);
    assert!(c_out.contains("--- Top Match (lessons-and-gotchas.md) ---"));

    // Check passes cleanly, then catches broken INDEX.md target link
    let (chk_ok, chk_out, _) = run_bin(&sb, &["check", sb.project_dir.to_str().unwrap(), "--json"], None);
    assert_eq!(chk_ok, 0, "chk_out={chk_out}");
    let mut idx = fs::read_to_string(sb.project_dir.join(".agents").join("memory").join("INDEX.md")).unwrap();
    idx.push_str("| [Missing Doc](missing-doc.md) | broken | Missing | 2026-12-27 |\n");
    fs::write(sb.project_dir.join(".agents").join("memory").join("INDEX.md"), idx).unwrap();
    let (chk_bad, bad_out, _) = run_bin(&sb, &["check", sb.project_dir.to_str().unwrap(), "--json"], None);
    assert_eq!(chk_bad, 1);
    assert!(bad_out.contains("Broken INDEX.md link: missing-doc.md"));
}
