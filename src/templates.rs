use serde_json::json;
use std::path::Path;

pub const LOGO_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 128 128" width="128" height="128">
  <defs>
    <linearGradient id="g" x1="0" y1="0" x2="1" y2="1">
      <stop offset="0%" stop-color="#22C55E"/>
      <stop offset="100%" stop-color="#38BDF8"/>
    </linearGradient>
  </defs>
  <rect width="128" height="128" rx="28" fill="#0F172A"/>
  <rect x="28" y="24" width="72" height="80" rx="12" fill="none" stroke="url(#g)" stroke-width="10"/>
  <line x1="44" y1="48" x2="84" y2="48" stroke="#E2E8F0" stroke-width="8" stroke-linecap="round"/>
  <line x1="44" y1="68" x2="76" y2="68" stroke="#38BDF8" stroke-width="8" stroke-linecap="round"/>
  <line x1="44" y1="88" x2="64" y2="88" stroke="#22C55E" stroke-width="8" stroke-linecap="round"/>
</svg>
"##;

pub const PLUGIN_JSON: &str = r#"{
  "name": "agy-mem",
  "displayName": "agy-mem",
  "version": "1.3.0",
  "description": "Fast, single-binary Rust local Markdown AI memory engine for Antigravity: compact ~3ms SessionStart recall, RegexSet secret guard, optional warm memory_ops MCP tool, BM25 + fuzzy search, live stats ledger, and instant rollback.",
  "logo": "assets/logo.svg",
  "license": "MIT",
  "author": {
    "name": "VRVirtuosos",
    "url": "https://github.com/VRVirtuosos"
  },
  "homepage": "https://github.com/VRVirtuosos/agy-mem",
  "repository": {
    "type": "git",
    "url": "https://github.com/VRVirtuosos/agy-mem"
  },
  "keywords": [
    "memory",
    "markdown",
    "rust",
    "mcp",
    "token-savings",
    "bm25"
  ],
  "suggestedPrompts": [
    "Show my live agy-mem token savings and cumulative stats",
    "Save a lesson in project memory and update ACTIVE.md hand-off",
    "Search both active and archived project memories"
  ]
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

pub fn mcp_config_json(bin_path: &Path, lazy: bool) -> String {
    let cfg = json!({
        "mcpServers": {
            "mem": {
                "command": bin_path.to_string_lossy(),
                "args": ["mcp"],
                "tools": {
                    "memory_ops": {
                        "eager": !lazy
                    }
                }
            }
        }
    });
    serde_json::to_string_pretty(&cfg).unwrap_or_default()
}

/// Strictly <900 chars (~210 est. tokens) covering Tier-1 read_file hygiene, warm MCP memory_ops, CLI, and bundled skill.
pub const RULES_AGENTS_MD: &str = r#"# agy-mem Local AI Memory

Plain-Markdown memory (`~/.gemini/memory/` global + `<workspace>/.agents/memory/` project). CLI: `~/.gemini/config/plugins/agy-mem/bin/agy-mem` (`.exe` on Windows).

- **Recall (Tier-1):** Compact Global + Project indexes auto-inject at `SessionStart`. Keep single small memory reads (`INDEX.md`, short topics) on built-in `read_file` (6.7 ms). After `/compact`, read `.agents/memory/INDEX.md` via `read_file`.
- **Warm MCP (`memory_ops`) / CLI:** Batch `savings`/`stats`, `outline`, `read_section`, `search [--include-archive]`, `context`, `lesson`, `handoff`, `archive`, `check`, `init`, `rollback` (zero PowerShell when MCP enabled).
- **Hygiene:** Caps: `INDEX` <=60, `ACTIVE` <=40, topics <=150 lines; static `YYYY-MM-DD`; no secrets (`PreToolUse` blocks). Read bundled `agy-mem` skill for flags & `config.toml`.
"#;

pub const SKILL_AGY_MEM_MD: &str = r#"---
name: agy-mem
description: Operate the installed agy-mem Rust local Markdown AI memory engine. Use whenever the user asks for memory token savings or live stats, recording a lesson/gotcha, updating or clearing ACTIVE.md hand-offs, outlining or reading a specific memory section, searching active or archived memories, archiving old dated entries, linting or troubleshooting memory health (check/doctor), rolling back legacy plugins, initializing project memory, or configuring ~/.gemini/memory/config.toml.
metadata:
  version: "1.3.0"
---

# agy-mem Operator Skill (v1.3.0)

Use this skill whenever the user asks to inspect, query, measure, update, archive, roll back, or configure local AI memory via **`agy-mem`**.

## Preferred Execution Path
- **Single small memory reads (`INDEX.md`, short topics):** Always use built-in **`read_file`** (Tier-1 local allowlist, 6.7 ms, zero cloud check).
- **Warm batched mutations, search, stats & archive (zero PowerShell):** Use MCP **`mcp_agy-mem_mem_memory_ops`** when mounted (or fall back to the CLI binary below if installed with `--no-mcp` or inside `/swarm` workers).

## Binary Path (CLI / `--no-mcp` / Swarm Workers)
- **Windows (PowerShell):** `& "$env:USERPROFILE\.gemini\config\plugins\agy-mem\bin\agy-mem.exe"` (or `%USERPROFILE%\.gemini\memory\agy-mem.cmd`)
- **macOS / Linux:** `"$HOME/.gemini/config/plugins/agy-mem/bin/agy-mem"`

## Plain-English Request -> MCP Action or CLI Command

| User Request | MCP `memory_ops` Action / CLI Command |
| :--- | :--- |
| "Show my memory token savings / live stats" | MCP `ops:[{action:"savings"}]` or `agy-mem stats "<ws>"` (`--reset` clears ledger) |
| "Outline `<file>` in memory" | MCP `ops:[{action:"outline", file:"<file>"}]` or `agy-mem outline "<file>" "<ws>"` |
| "Read the `<heading>` section from `<file>`" | MCP `ops:[{action:"read_section", file:"<file>", section:"<heading>"}]` or `agy-mem read "<file>" --section "<heading>" "<ws>"` |
| "Search memory for `<query>`" | MCP `ops:[{action:"search", query:"<q>", includeArchive:false}]` or `agy-mem search "<q>" "<ws>" [--include-archive]` |
| "Pull memory context for `<query>`" | MCP `ops:[{action:"context", query:"<q>", maxChars:1200}]` or `agy-mem context "<q>" "<ws>" --max-chars 1200` |
| "Save / record a lesson about ..." | MCP `ops:[{action:"lesson", symptom:"...", cause:"...", fix:"..."}]` or `agy-mem lesson "..." "..." "..." "<ws>"` |
| "Update hand-off / mark memory idle" | MCP `ops:[{action:"handoff", status:"active|idle", goal:"...", next:[...], blockers:"..."}]` |
| "Preview archiving old memory entries" | MCP `ops:[{action:"archive", all:true, olderThan:"90d", dryRun:true}]` |
| "Sync / reindex INDEX.md with topic files" | MCP `ops:[{action:"reindex", dryRun:true}]` or `agy-mem reindex "<ws>" [--apply]` |
| "Scan workspace or staged git diff for secrets" | `agy-mem scan-secrets "<ws>" [--staged] [--exclude-tests]` |
| "Check for or install agy-mem updates" | `agy-mem update [--check]` |
| "Check memory health / lint" | MCP `ops:[{action:"check"}]` or `agy-mem check "<ws>"` |
| "Run full diagnostics / verify hooks & MCP" | `agy-mem doctor "<ws>"` |
| "Switch to hooks-only or lazy MCP" | `agy-mem install --no-mcp` or `agy-mem install --lazy` |
| "Restore backed-up legacy plugin" | `agy-mem rollback` |

## Optional Configuration (`~/.gemini/memory/config.toml`)
```toml
inject_format = "compact"        # "compact" (default, ~70% fewer tokens) or "markdown"
max_inject_chars = 3500          # Hard SessionStart char budget (500..16000)
inject_active = true             # Include non-IDLE ACTIVE.md at SessionStart
stale_topic_days = 45            # Age in days before topic files trigger stale warnings
stale_active_days = 7            # Age in days before ACTIVE.md flags [STALE HAND-OFF]
default_context_max_chars = 1200 # Default char cap for `context` expanded match
max_output_bytes = 8800          # Inline UTF-8 byte cap before spilling to cache
enable_spill = true              # Auto-spill >8.8 KB MCP outputs (24h lazy cleanup)
stats_tracking = true            # Append live deltas to ~/.gemini/cache/agy-mem/stats.jsonl
```

## Safety & Presentation Rules
- **Never store secrets** — blocked automatically by `PreToolUse`, `lesson`, and `handoff` (and counted in `stats`).
- Always preview `archive` with `dryRun: true` first unless the user explicitly asked to archive immediately.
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
