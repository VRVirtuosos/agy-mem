# Changelog

All notable updates to **`agy-mem`** are documented in this file using clear, plain-English explanations so you can immediately understand what changed, why it matters, and how to use it.

---

## v1.1.0 — Token Savings, Speed, Structured Workflows & Bundled AI Skill

**Summary:** Version `1.1.0` focuses on **cutting AI token consumption by 50–70%**, giving you a **live command to measure your exact token savings**, making `SessionStart` and secret scanning even faster, adding **one-command memory writers and archive rotation**, and bundling an **on-demand Antigravity skill** so you can trigger every feature simply by asking in plain English.

This release is **100% backward-compatible** with existing `~/.gemini/memory/` and `<workspace>/.agents/memory/` Markdown files and keeps the binary compact (~1.1–1.2 MB) with zero external runtime dependencies.

### What's New

#### 1. Live Token-Savings Reporting (`agy-mem savings`)
- **What it does:** Adds `agy-mem savings [workspace] [--json]`, a read-only command that inspects your actual Global and Project Markdown memory files and calculates exact character and estimated token counts (`~4 chars/token`, clearly labeled).
- **What it compares:**
  1. **Startup Recall (every new session & subagent):** Compares loading all memory files upfront (*Full Dump*) vs. `v1.0` Raw Markdown `INDEX.md` vs. `v1.1` Compact Wire Format.
  2. **Targeted Section Reads:** Compares your average full topic file size against your average single-section size when using `outline` + `read --section` or `context`.
  3. **Always-Loaded Rules Overhead:** Compares `v1.0` `rules/AGENTS.md` (~390 est. tokens) against `v1.1` (~195 est. tokens), noting that the new bundled `agy-mem` skill uses `0` always-on tokens until invoked.
  4. **Projected Cumulative Savings:** Shows estimated total tokens saved across **10, 50, and 100 sessions** (assuming 2 section lookups per session).
- **Inline savings stats:** `agy-mem doctor` now shows live `SessionStart` token savings directly on its `[PASS] SessionStart hook` line, and both `agy-mem read --section` and `agy-mem context` report exact per-read savings in text and `--json` output.

#### 2. Compact `SessionStart` Wire Format (Default — ~70% Fewer Startup Tokens)
- **What changed:** Your Markdown files on disk remain clean, human-readable Markdown tables, but `SessionStart` now compresses `INDEX.md` rows into dense 1-line entries and condenses active `ACTIVE.md` hand-offs into 1–2 compact lines.
- **Why it matters:** Cuts startup context overhead dramatically on every new conversation and subagent spawn while preserving static `YYYY-MM-DD` dates (avoiding relative "3 days ago" strings so LLM KV prompt caches stay intact).
- **Flexible parsing:** Automatically handles 4-column Markdown tables, 3-column tables, 2-column tables, bullet lists, and plain-text fallbacks. Prefer the original Markdown table injection? Set `inject_format = "markdown"` in `~/.gemini/memory/config.toml`.

#### 3. Full Plain-English AI Discovery (Lean `rules/AGENTS.md` + Bundled On-Demand `agy-mem` Skill)
- **What changed:** `rules/AGENTS.md` was tightened from ~390 to **~195 est. tokens (−50%)** while retaining a crisp 1-line map of every `v1.1` command. At the same time, `agy-mem install` now automatically installs a bundled Antigravity skill at `~/.gemini/config/plugins/agy-mem/skills/agy-mem/SKILL.md` (verified by `agy-mem doctor`).
- **Why it matters:** You do not need to memorize CLI flags — simply ask Antigravity in plain English (*"Show me my memory token savings"*, *"Save a lesson about ..."*, *"Update my hand-off"*, *"Preview archiving old memory entries"*, *"Read the deploy section from infra memory"*) and Antigravity knows the exact command, flags, and workspace paths with zero extra always-on token cost.

#### 4. Targeted Section Outlines & Direct Section Reading (`outline` & `read --section`)
- **`agy-mem outline <file> [workspace] [--json]`:** Lists every Markdown heading with exact line ranges (`L12-L34 ## Section (23 lines, ~95 tok)`) and cross-topic `Links:` so the AI can jump straight to the lines it needs.
- **`agy-mem read <file> --section "<heading>" [workspace] [--json]`:** Extracts only the matching section (supporting exact, substring, and fuzzy heading matches plus short filenames like `infra.md`) and prints exact token savings vs. reading the full file.
- **Bounded `context` expansion:** `agy-mem context` now supports `--max-chars <N>` (default `1200`, configurable via `config.toml`) so oversized sections never flood the conversation window.

#### 5. One-Command Structured Writers (`lesson` & `handoff`)
- **`agy-mem lesson "<symptom>" "<root cause>" "<fix>" [workspace]`:** Appends a formatted, auto-dated `- [YYYY-MM-DD] **Symptom** -> Root Cause -> Fix` entry to `.agents/memory/lessons-and-gotchas.md`, automatically skips duplicate symptoms, refreshes `_Last updated:_`, and runs the secret-leak guard before touching disk.
- **`agy-mem handoff [workspace] --status active|idle [--goal "..."] [--next "..."] [--blockers "..."]`:** Atomically writes a clean, concise `ACTIVE.md` (supports multiple `--next` flags) and runs the secret guard before writing.

#### 6. Archive Rotation & On-Demand Archive Search (`archive` & `--include-archive`)
- **`agy-mem archive <file|--all> [workspace] [--older-than 90d] [--dry-run]`:** Moves dated `- [YYYY-MM-DD]` bullets (and their indented continuation lines) older than the threshold into `.agents/memory/archive/<file>` so active topic files stay under their 150-line budget without losing history. Supports `--dry-run` previews and duration units (`30d`, `4w`, `3m`, `1y`).
- **Searchable archive:** Active `search`, `context`, and `check` stay fast and clean by skipping `archive/` by default; pass `--include-archive` to `search` or `context` whenever you want to recall archived history.

#### 7. Cross-Topic `Links:` Support
- Add `Links: file-a.md, file-b.md` near the top of any topic file. `agy-mem context` and `agy-mem read --section` surface those files as a 1-line `Related:` hint, and `agy-mem check` flags any broken `Links:` target as an error.

#### 8. Optional Zero-Dependency Configuration (`~/.gemini/memory/config.toml`)
- Customize `inject_format`, `max_inject_chars`, `inject_active`, `stale_topic_days`, `stale_active_days`, and `default_context_max_chars` without recompiling or adding external crates. Unknown keys or invalid values safely fall back to defaults and surface clear warnings in `agy-mem doctor` and `agy-mem check`.

### Performance & Bug Fixes
- **Zero-regex `SessionStart` hook:** Removed all regex compilation from `SessionStart` in favor of pure UTF-8-safe byte/string scanning for even faster cold startup.
- **Single-pass `RegexSet` secret guard:** Upgraded `src/secrets.rs` to scan lines in a single `RegexSet` DFA pass, invoking per-rule matchers only on candidate lines while keeping UUID and placeholder exemptions intact.
- **Fixed fenced code-block heading bug:** `# comments` inside fenced ```` ``` ```` or `~~~` code blocks are no longer misclassified as Markdown headings by `search`, `context`, `outline`, or `read`.

### How to Upgrade
- **Windows (1-line PowerShell):** `irm https://raw.githubusercontent.com/VRVirtuosos/agy-mem/main/install.ps1 | iex`
- **From downloaded release binary:** `.\agy-mem-windows-x64.exe install` (preserves 100% of your existing Markdown memory files, updates the plugin binary + rules + bundled skill, and runs `doctor`).

---

## v1.0.0 — Initial Rust Single-Binary Release

- Self-contained single-binary Rust local Markdown AI memory engine for Windows (`x64`), macOS (`arm64`), and Linux (`x64`) with zero runtime dependencies.
- Fast read-only `SessionStart` hook (~3–10 ms) injecting Global + Project `INDEX.md` and non-IDLE `ACTIVE.md` hand-offs.
- UUID-safe `PreToolUse` secret-leak guard protecting built-in file tools and batched `apply_edits` (`agy-fast` compatible).
- Okapi BM25 + Damerau-Levenshtein fuzzy search (`search` & `context`), linter (`check` / `status`), project scaffolder (`init`), live `cmd /c` / `sh -c` diagnostics (`doctor`), and `--replace-node` migration from `antigravity-memory-layer`.
