pub const PLUGIN_JSON: &str = r#"{
  "name": "agy-mem",
  "version": "1.0.0",
  "description": "Fast, single-binary Rust local Markdown AI memory engine for Antigravity: ~3ms SessionStart recall, PreToolUse secret-leak guard, and BM25 + fuzzy search.",
  "author": {
    "name": "VRVirtuosos",
    "url": "https://github.com/VRVirtuosos"
  },
  "homepage": "https://github.com/VRVirtuosos/agy-mem",
  "repository": {
    "type": "git",
    "url": "https://github.com/VRVirtuosos/agy-mem"
  }
}
"#;

pub fn hooks_json() -> &'static str {
    #[cfg(windows)]
    {
        r#"{
  "agy-mem-session-start": {
    "enabled": true,
    "SessionStart": [
      {
        "type": "command",
        "command": ".\\bin\\agy-mem.exe hook session-start",
        "timeout": 5
      }
    ]
  },
  "agy-mem-secret-guard": {
    "enabled": true,
    "PreToolUse": [
      {
        "matcher": "^(write_file|write_to_file|edit_file|replace_file_content|multi_replace_file_content|call_mcp_tool|.*apply_edits)$",
        "hooks": [
          {
            "type": "command",
            "command": ".\\bin\\agy-mem.exe hook secret-guard",
            "timeout": 5
          }
        ]
      }
    ]
  }
}
"#
    }
    #[cfg(not(windows))]
    {
        r#"{
  "agy-mem-session-start": {
    "enabled": true,
    "SessionStart": [
      {
        "type": "command",
        "command": "./bin/agy-mem hook session-start",
        "timeout": 5
      }
    ]
  },
  "agy-mem-secret-guard": {
    "enabled": true,
    "PreToolUse": [
      {
        "matcher": "^(write_file|write_to_file|edit_file|replace_file_content|multi_replace_file_content|call_mcp_tool|.*apply_edits)$",
        "hooks": [
          {
            "type": "command",
            "command": "./bin/agy-mem hook secret-guard",
            "timeout": 5
          }
        ]
      }
    ]
  }
}
"#
    }
}

pub const RULES_AGENTS_MD: &str = r#"# Antigravity Local AI Memory Protocol (agy-mem)

This workspace uses **agy-mem** — a single-binary Rust local Markdown memory engine readable in milliseconds via built-in `read_file` (zero MCP latency, zero API keys, zero Node/Python dependency):

- **Global Memory (cross-project):** `~/.gemini/memory/INDEX.md` (or `$ANTIGRAVITY_MEMORY_HOME/INDEX.md`) + topic files (`preferences.md`, `projects-registry.md`).
- **Project Memory (per workspace):** `<workspace>/.agents/memory/INDEX.md`, `ACTIVE.md` (<= 40-line rolling in-flight hand-off), `lessons-and-gotchas.md` (1-line traps), topic files (<= 150 lines), and gitignored `local/` for private machine-only notes.
- **CLI Tool:** `<HOME>/.gemini/config/plugins/agy-mem/bin/agy-mem` (`search`, `context`, `check`, `status`, `init`, `doctor`).

## Rules
1. **Recall:** `SessionStart` auto-injects Global `INDEX.md`, Project `INDEX.md`, and active `ACTIVE.md` on every new session in ~3 ms. Right after `/compact`, read `<workspace>/.agents/memory/INDEX.md` via `read_file`. Open **only** the specific topic file(s) needed (or run `agy-mem search "<query>"` / `agy-mem context "<query>"`) — never dump every file blindly.
2. **Automatic Maintenance:** After shipping a feature, fixing a tricky bug, locking an architecture/UI decision, deploying, or learning a new user preference, update the relevant topic file (`lessons-and-gotchas.md` for recurring traps) and update/clear `ACTIVE.md` before closing the milestone.
3. **Stay Lean & Current:** Date entries (`YYYY-MM-DD`), keep `INDEX.md` <= 60 lines (with a `Keywords` column), `ACTIVE.md` <= 40 lines (`Status: IDLE` when done), and topics <= 150 lines. Replace or prune superseded facts rather than appending indefinitely.
4. **Auto-Bootstrap New Projects:** When completing meaningful work in a workspace without `.agents/memory/INDEX.md`, run `agy-mem init "<workspace>"` (or create it directly).
5. **No Secrets (Enforced by Hook):** Never write passwords, API keys, bearer tokens, JWTs, private keys, or database credentials into any memory file (`PreToolUse` secret-guard blocks violations automatically).
"#;

pub fn global_index_md(today: &str) -> String {
    format!(
        "# Global AI Memory Index (All Projects)\n\nFast plain-Markdown cross-project memory. Open only the topic file needed via `read_file`.\n\n| Topic File | Keywords | Scope | Last Updated |\n| :--- | :--- | :--- | :--- |\n| [preferences.md](preferences.md) | style, workflow, testing, deploy | Coding style, UI taste, and engineering habits | {today} |\n| [projects-registry.md](projects-registry.md) | workspaces, repos, tools, paths | Active projects and workstation tool locations | {today} |\n"
    )
}

pub fn global_preferences_md(today: &str) -> String {
    format!(
        "# User Preferences & Working Style\n\n_Last updated: {today}_\n\n## Engineering Habits\n- Keep edits focused, minimal, and backed by tests.\n- Prefer clean, maintainable architecture and clear error messages.\n- Add your personal coding, UI, testing, and deployment preferences here.\n"
    )
}

pub fn global_projects_md(today: &str) -> String {
    format!(
        "# Active Projects & Tool Registry\n\n_Last updated: {today}_\n\n## Workspaces\n| Project | Local Path | Stack | Project Memory |\n| :--- | :--- | :--- | :--- |\n| Example App | `~/projects/example-app` | Rust / TypeScript | `.agents/memory/INDEX.md` |\n"
    )
}

pub fn project_index_md(proj_name: &str, today: &str) -> String {
    format!(
        "# {proj_name} — Project Memory Index\n\nFast plain-Markdown project memory (~7 ms `read_file`). Open **only** the topic file(s) needed.\n\n| Topic File | Keywords | Covers | Last Updated |\n| :--- | :--- | :--- | :--- |\n| [lessons-and-gotchas.md](lessons-and-gotchas.md) | bugs, traps, fixes | Hard-won debugging landmines & permanent fixes | {today} |\n"
    )
}

pub fn project_active_md(proj_name: &str, today: &str) -> String {
    format!(
        "# Active Hand-Off ({proj_name})\nStatus: IDLE\nUpdated: {today}\n\n- No active mid-task checklist.\n"
    )
}

pub fn project_lessons_md(proj_name: &str, today: &str) -> String {
    format!(
        "# Lessons & Gotchas ({proj_name})\n\n_Last updated: {today}_\n\nFormat: `- [YYYY-MM-DD] **Symptom** -> Root Cause -> Permanent Fix`\n"
    )
}
