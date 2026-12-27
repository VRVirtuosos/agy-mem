pub const PLUGIN_JSON: &str = r#"{
  "name": "agy-mem",
  "version": "1.1.0",
  "description": "Fast, single-binary Rust local Markdown AI memory engine for Antigravity: compact ~3ms SessionStart recall, RegexSet secret guard, BM25 + fuzzy search, section outline/read, structured writers, archive rotation, live token savings, and bundled agy-mem skill.",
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

pub const RULES_AGENTS_MD: &str = r#"# agy-mem Local AI Memory

Plain-Markdown memory (`~/.gemini/memory/` global + `<workspace>/.agents/memory/` project). CLI: `~/.gemini/config/plugins/agy-mem/bin/agy-mem` (`.exe` on Windows).

- **Recall:** Compact Global + Project indexes auto-inject at `SessionStart`. After `/compact`, read `.agents/memory/INDEX.md` via `read_file`. Read only needed sections (`outline`, `read --section`, `search`, `context`) — never dump all files.
- **CLI:** `savings`, `outline`, `read --section`, `search [--include-archive]`, `context`, `lesson`, `handoff`, `archive`, `check`, `doctor`, `init`.
- **Hygiene:** Caps: `INDEX` <=60, `ACTIVE` <=40, topics <=150 lines; date `YYYY-MM-DD`; no secrets (`PreToolUse` blocks). Read bundled `agy-mem` skill for full flags & `config.toml`.
"#;

pub const SKILL_AGY_MEM_MD: &str = r#"---
name: agy-mem
description: Operate the installed agy-mem Rust local Markdown AI memory engine. Use whenever the user asks for memory token savings, recording a lesson/gotcha, updating or clearing ACTIVE.md hand-offs, outlining or reading a specific memory section, searching active or archived memories, archiving old dated entries, linting or troubleshooting memory health (check/doctor), initializing project memory, or configuring ~/.gemini/memory/config.toml.
metadata:
  version: "1.1.0"
---

# agy-mem Operator Skill (v1.1.0)

Use this skill whenever the user asks to inspect, query, measure, update, archive, or configure local AI memory via **`agy-mem`**.

## Binary Path
- **Windows (PowerShell):** `& "$env:USERPROFILE\.gemini\config\plugins\agy-mem\bin\agy-mem.exe"` (or `%USERPROFILE%\.gemini\memory\agy-mem.cmd`)
- **macOS / Linux:** `"$HOME/.gemini/config/plugins/agy-mem/bin/agy-mem"`

Always pass the active workspace path (quoted if it contains spaces) as `[workspace]` so project memory resolves accurately even when the shell starts elsewhere.

## Plain-English Request -> Exact Command

| User Request | Command to Run |
| :--- | :--- |
| "Show my memory token savings" / "How many tokens is agy-mem saving?" | `agy-mem savings "<workspace>"` (add `--json` for raw metrics) |
| "Outline `<file>` in memory" / "What sections are in `<file>`?" | `agy-mem outline "<file>" "<workspace>"` |
| "Read the `<heading>` section from `<file>`" | `agy-mem read "<file>" --section "<heading>" "<workspace>"` |
| "Search memory for `<query>`" | `agy-mem search "<query>" "<workspace>"` (add `--include-archive` to include archived notes) |
| "Pull memory context for `<query>`" | `agy-mem context "<query>" "<workspace>" --max-chars 1200` |
| "Save / record a lesson about ..." | `agy-mem lesson "<symptom>" "<root cause>" "<permanent fix>" "<workspace>"` |
| "Update my hand-off / save where we left off" | `agy-mem handoff "<workspace>" --status active --goal "<goal>" --next "<step 1>" --next "<step 2>" --blockers "<none or detail>"` |
| "Mark hand-off idle / clear ACTIVE.md" | `agy-mem handoff "<workspace>" --status idle` |
| "Preview archiving old memory entries" | `agy-mem archive --all "<workspace>" --older-than 90d --dry-run` |
| "Archive old entries from `<file>` / all memory files" | `agy-mem archive "<file>" "<workspace>" --older-than 90d` (or `--all`; always confirm or run `--dry-run` first) |
| "Check memory health / lint / find broken links or stale notes" | `agy-mem check "<workspace>"` |
| "Run memory diagnostics / verify hooks" | `agy-mem doctor "<workspace>"` |
| "Initialize memory for this project" | `agy-mem init "<workspace>"` |

## Cross-Topic `Links:` Header
Topic files may declare related files near the top (within the first 15 lines):

```markdown
Links: infra-beta-prod.md, lessons-and-gotchas.md
```

- `agy-mem context` surfaces these as a 1-line `Related:` hint so follow-up reads stay targeted.
- `agy-mem check` validates every `Links:` target and flags broken links as errors.

## Optional Configuration (`~/.gemini/memory/config.toml`)
Create or edit `~/.gemini/memory/config.toml` (or `$ANTIGRAVITY_MEMORY_HOME/config.toml`) to customize behavior without rebuilding:

```toml
inject_format = "compact"       # "compact" (default, ~70% fewer tokens) or "markdown" (v1.0 tables)
max_inject_chars = 3500         # Hard SessionStart char budget (500..16000)
inject_active = true            # Include non-IDLE ACTIVE.md at SessionStart
stale_topic_days = 45           # Age in days before topic files trigger stale warnings
stale_active_days = 7           # Age in days before ACTIVE.md flags [STALE HAND-OFF]
default_context_max_chars = 1200 # Default char cap for `agy-mem context` expanded match
```

Unknown keys or invalid values never break `SessionStart`; run `agy-mem doctor` or `agy-mem check` to inspect config warnings.

## Safety & Presentation Rules
- **Never store secrets** (API keys, passwords, JWTs, PEM keys, DB URLs with passwords) — `lesson`, `handoff`, and the `PreToolUse` hook automatically block secret writes.
- When running `agy-mem archive`, preview with `--dry-run` first unless the user explicitly asked to archive immediately.
- When reporting `agy-mem savings`, present the live numbers directly (Full Dump vs. v1.0 Markdown vs. v1.1 Compact, per-lookup savings, and 10/50/100-session projections) clearly labeled as estimated tokens (`~4 chars/token`).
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
