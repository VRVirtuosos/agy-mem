# Changelog

All notable updates to **`agy-mem`** are documented in this file using clear, plain-English explanations so you can immediately understand what changed, why it matters, and how to use it.

---

## v1.4.2 — Red-Team Security & Integrity Hardening

**Summary:** Backports all applicable security and integrity fixes from **`agy-fast-mem v1.3.2`** into standalone **`agy-mem`**, keeping **1 MCP tool (`<= 1 KB` schema)** and **zero new dependencies**.

### Security & Integrity Fixes
- **Strict Containment Guard in `archive` (`src/write.rs`):** Closed a path-traversal vulnerability where `archive` joined `file` directly onto `.agents/memory/`, allowing `../../...` or absolute paths to target external `.md` files or protected `INDEX.md` / `ACTIVE.md` / `local/` files. Targets are now canonicalized, strictly verified with `path_is_inside`, restricted to top-level topic `.md` files, and reported via clean `display_path()`.
- **Canonicalized `PreToolUse` Secret-Guard Path Detection (`src/secrets.rs`):** `is_memory_path()` now resolves paths (and `ANTIGRAVITY_MEMORY_HOME`) through `canonicalize_nearest()`, closing lexical `.agents/./memory/` / `sub/../memory/` and symlink bypasses against Antigravity's `PreToolUse` secret guard.
- **Multi-Match Line Scanning in `detect_secrets()` (`src/secrets.rs`):** Replaced single `.find(line)` with `.find_iter(line)` so an earlier placeholder or UUID on the same line can never hide a real secret later on that line.
- **Single-Line Sanitization for `lesson` & `handoff` (`src/write.rs`):** Collapsed `\r`/`\n` whitespace inside `lesson` (`symptom`, `cause`, `fix`) and `handoff` (`goal`, `next`, `blockers`) to prevent Markdown heading or fake bullet injection.

---

## v1.4.1 — Dogfood Parity Polish: Workspace-Relative Memory Paths, Clean Windows Paths & Consistent Lesson Deduplication

**Summary:** Backports all applicable real-world dogfood fixes from **`agy-fast-mem v1.3.1`** into standalone **`agy-mem`** while preserving **1 MCP tool (`<= 1 KB` schema)** and **zero new dependencies**.

### Fixes & Ergonomics
- **Workspace-Relative Memory Paths (`src/paths.rs`):** `resolve_memory_file` now resolves workspace-relative paths such as `.agents/memory/<topic>.md` against the target `workspace` (in addition to bare filenames and absolute paths) while maintaining strict canonical `path_is_inside` containment checks and accurate `local/` / `archive/` scopes.
- **Clean Windows Display Paths Without `\\?\` Prefix (`src/paths.rs`, `src/hooks.rs`, `src/install.rs`, `src/write.rs`):** Added `display_path()` and applied `strip_win_verbatim()` in `find_project_memory_dir` and `cmd_init_msg` so `SessionStart`, `init`, `lesson`, `handoff`, `reindex`, and `archive` emit clean Windows paths (`D:\...`) instead of raw `\\?\D:\...` prefixes, and fixed `find_project_memory_dir`'s home-directory boundary comparison on Windows.
- **Unified `lesson` Deduplication & `check` Parity (`src/write.rs`):** `find_similar_lesson` now checks both symptom Jaccard (`>= 0.80`) and combined `symptom + cause` Jaccard (`>= 0.75`) — guarded by full combined discriminator checks (numeric tokens + env/platform pairs) — so `lesson` never appends a near-duplicate that `check` would immediately warn on.
- **Forgiving CLI & MCP Inputs (`src/main.rs`, `src/mcp.rs`, `src/write.rs`, `src/install.rs`):** Added `--workspace` / `-w` / `--cwd` flag support across CLI subcommands plus explicit directory validation in `doctor`; allowed `memory_ops.handoff.next` to accept either a single string or an array of strings; expanded `handoff --status` to accept `in_progress` / `wip` / `open` / `done` alongside `active` / `idle`; and switched Windows `run_shell_hook` to `cmd /S /C` via `raw_arg` for clean quoting.

---

## v1.4.0 — Optional YAML Frontmatter, Full ICM "Walk Test" Link Verification, Zero-Cost `CONTEXT.md` Awareness & Discriminator-Safe Lesson Deduplication

**Summary:** Brings all 4 applicable memory-intelligence upgrades from **`agy-fast-mem v1.3.0`** into standalone **`agy-mem`** — adding optional YAML frontmatter (`tags`, `status`, `updated`, `links`/`consumes`/`produces`), zero-regex full walk-test link verification across all memory files, symlink-safe zero-cost `CONTEXT.md` awareness in `SessionStart`, and discriminator-safe Jaccard lesson deduplication — while keeping **1 MCP tool (`<= 1 KB` schema)**, **zero new third-party crates**, and **0 extra tokens** when optional features aren't used.

### What's New
- **Optional YAML Frontmatter (`src/paths.rs`, `src/search.rs`, `src/write.rs`, `src/hooks.rs`):** Added a zero-regex, zero-crate `parse_frontmatter` parser (triggers strictly when line 1 is `---`, closing `---`/`...` appears within lines `2..=35`, and at least one valid `key: value` line exists — immune to horizontal rules and YAML `# comments`). Supports:
  - `tags` / `keywords` (flow `[a, b]` or block `- item`): adds a `+4.0` BM25 search score boost and feeds `reindex` `Keywords` automatically.
  - `status`: downranks `deprecated` / `superseded` topics by `0.5×` in search, and drives `ACTIVE.md` `IDLE`/`ACTIVE` detection cleanly without leaking YAML keys into compact `ACTIVE(...)`.
  - `updated` / `last_updated` / `verified`: unified frontmatter-aware `extract_verified_date` shared across `SessionStart`, `check`, and `reindex`.
  - `links` / `consumes` / `produces`: merged seamlessly into `extract_links_header`.
- **Full ICM "Walk Test" Link Verification (`src/paths.rs`, `src/check.rs`):** Replaced regex link checks with a single-pass `O(n)` zero-regex `extract_md_links` scanner that skips frontmatter, fenced code blocks, inline backticks, images (`![...]`), external URIs, and `#anchors`, strips titles/fragments/queries, and validates every sibling `.md` (`error`) and relative path (`warn`) across `INDEX.md`, topic files, and `ACTIVE.md` with canonical `path_is_inside` containment checks. Also warns when `ACTIVE.md` lacks a recognized `Status:`.
- **Zero-Cost `CONTEXT.md` Awareness (`src/hooks.rs`):** `SessionStart` checks for a regular (non-symlink) `<workspace>/CONTEXT.md` file and appends ` | ctx:CONTEXT.md` to `P:<proj>(...)` (or emits a 1-line `Ctx(<proj>): CONTEXT.md` when project memory isn't initialized yet). Adds **0 tokens** when absent and never reads file contents (100% prompt-injection-safe).
- **Discriminator-Safe Jaccard Lesson Deduplication (`src/write.rs`, `src/check.rs`):** `agy-mem lesson` now catches paraphrased duplicate lessons (`>= 0.75` Jaccard + `>= 3` shared non-stopword tokens across symptom + cause) while strictly guarding against false merges on differing numeric tokens (`3000` vs `8080`, `502` vs `504`) or conflicting env/platform discriminators (`beta`/`prod`, `windows`/`linux`/`macos`, `primary`/`replica`, `client`/`server`, `lsl`/`slua`). `agy-mem check` also warns on near-duplicate lesson pairs (`>= 0.80`).

---

## v1.3.1 — Security Hardening, Lock-Free Stats Compaction, Bounded MCP Framing & `clean-cache`

**Summary:** Backports all 8 applicable red-team security and reliability upgrades from `agy-fast-mem v1.2.0` into standalone **`agy-mem`** while preserving its single-tool `<= 1 KB` MCP footprint and zero extra crates.

### Security Hardening
- **Bounded 16 MiB MCP Framing & Anti-Desync (`src/mcp.rs`):** Added strict `16 MiB` bounded line and `Content-Length` reads (`read_bounded_line`), returning JSON-RPC `-32700` and cleanly closing the connection on fatal framing oversize to eliminate OOM and frame desync risks.
- **Closed `PreToolUse` Secret-Guard Alias Bypass (`src/hooks.rs`):** Updated `extract_memory_writes` on batched `apply_edits` hunks to inspect `"replacement"`, `"new"`, and `"replace"` aliases.
- **Canonical Memory-Path Containment (`src/paths.rs`):** Tightened `resolve_memory_file` so direct path arguments must have a `.md` extension and resolve canonically inside `~/.gemini/memory/` or `<workspace>/.agents/memory/` (refusing arbitrary files outside memory stores).
- **Symlink-Safe Install/Rollback & Hardened SHA-256 Verification (`src/install.rs`, `install.ps1`, `install.sh`):** Made recursive directory copy/delete symlink-safe, enforced `--proto =https --tlsv1.2` on `curl` downloads, and switched `SHA256SUMS.txt` matching to exact 64-hex whitespace-token filename validation across Rust, PowerShell, and POSIX installers.

### Reliability & Maintenance
- **Lock-Free Atomic Stats Compaction & Zero Extra Config Reads (`src/stats.rs`, `src/mcp.rs`):** Compaction now atomically renames `stats.jsonl` to a unique `.compact.<pid>.<ts>.jsonl` file before merging into `stats-base.json` so concurrent subagents never drop events; `record_event_if` avoids re-reading `config.toml` on every `memory_ops` call.
- **Back-to-Back Live Windows Upgrade Rotation (`src/install.rs`):** `install_binary_lock_safe` cleans unlocked `*.old` binaries and falls back to timestamped `agy-mem.<ts>.exe.old` when an older `.exe.old` is still held open.
- **Exact `reindex` Link Parsing & Quoted Staged-Diff Paths (`src/write.rs`, `src/secrets.rs`):** Fixed `cmd_reindex` to parse exact `](target.md)` links and escape `|` -> `/` in derived table cells, and fixed `scan-secrets --staged` for quoted git diff paths.
- **Safe Cache Cleanup (`agy-mem clean-cache [--dry-run]`):** Prunes temporary spill files and stale `.old` binaries without touching Markdown memories, rollback backups, or live stats.

---

## v1.3.0 — POSIX `install.sh`, Pure-Rust SHA-256 Self-Updater, Non-Destructive `reindex` & Standalone `scan-secrets`

**Summary:** Backports the applicable distribution, security, and memory-maintenance upgrades from `agy-fast-mem v1.1.0` while keeping **`agy-mem`** ultra-lightweight (~1.3 MB, zero extra crates).

### What's New
- **POSIX 1-Line Installer (`install.sh` + `.gitattributes` LF enforcement):** SHA-256 verified `curl` / `wget` installer for macOS (`arm64`) and Linux (`x86_64`) supporting `--no-mcp`, `--lazy`, `--replace-node`, macOS quarantine cleanup, and clean source-build fallback on other architectures.
- **Built-In Pure-Rust SHA-256 Self-Updater (`agy-mem update [--check] [--force]`):** Zero-dependency FIPS 180-4 SHA-256 (`src/sha256.rs`) checksum verification, strict semver tag & downgrade protection, live `--version` smoke test, Windows lock-safe binary rotation, and automatic preservation of existing `--no-mcp` / `--lazy` preferences.
- **Non-Destructive Memory `reindex` (`memory_ops(action:"reindex")` / `agy-mem reindex [ws] [--apply]`):** Refreshes stale `Last Updated` dates in `INDEX.md`, appends rows for orphaned `.md` topic files (never overwriting existing `Keywords`/`Covers`), and flags dead links — defaulting safely to dry-run preview.
- **Standalone Secret Scanner (`agy-mem scan-secrets [path] [--staged] [--exclude-tests] [--json]`):** Exposes our compiled single-pass `RegexSet` secret detector over any workspace folder or staged git diff (`--staged`), exiting `0` clean / `1` on findings for Git pre-commit or CI checks.
- **Node 24 Native GitHub Actions (`.github/workflows/`):** Upgraded CI and Release workflows to `actions/checkout@v7`, `actions/upload-artifact@v7`, and `actions/download-artifact@v8` with `fail-fast: false`.

---

## v1.2.1 — Self-Documenting `memory_ops` Schema, Ergonomic Field Aliases & MCP Parse-Error Resilience

**Summary:** A focused polish and resilience update matching `agy-fast-mem v1.0.3` for the optional warm `memory_ops` MCP server.

### Improved
- **Self-Documenting Compact `memory_ops` Description (`src/mcp.rs`):** Added a concise inline key map (`ops:[{action,file?,section?,query?,symptom?,cause?,fix?,status?,goal?,next?,blockers?,olderThan?,dryRun?,all?,reset?}]`) directly into the `memory_ops` tool description so AI agents see every exact parameter name on their first call while keeping the entire MCP tool schema well below the `1,000 B` cap (~560 B / ~140 est. tokens).
- **Ergonomic Serde Field Aliases (`src/mcp.rs`):** Added forgiving deserialization aliases on `MemoryOp` (`path` -> `file`, `q` -> `query`, `rootCause` / `root_cause` -> `cause`) so common LLM shorthand parameter names work seamlessly without a retry.

### Fixed
- **Persistent MCP Stdio Parse-Error Resilience (`src/mcp.rs`):** If a stray malformed JSON line arrives on `stdin`, `run_mcp_server()` now replies with a standard JSON-RPC `-32700` parse error and continues serving subsequent requests instead of exiting the stdio server loop.

---

## v1.2.0 — Warm MCP Mode, Lock-Safe Upgrades, Instant Rollback, Live Cumulative Stats & Strict Validation

**Summary:** Version `1.2.0` brings six production-hardening upgrades and an optional **warm single-tool MCP server (`memory_ops`)** backported directly from building our unified Rust sister plugin ([`VRVirtuosos/agy-fast-mem`](https://github.com/VRVirtuosos/agy-fast-mem)). Upgrades on Windows are now safe even while a live Antigravity session holds file locks, every migration is backed up for **2-second rollback**, plugin manifests pass **`agy plugin validate --strict` with zero errors, zero warnings, and zero hints**, and `agy-mem stats` now tracks **real cumulative calls, avoided PowerShell spawns, avoided Tier-2 cloud checks, measured read savings, and blocked secrets** over time.

This release is **100% backward-compatible** with all existing `~/.gemini/memory/` and `<workspace>/.agents/memory/` Markdown files and still requires zero external runtime dependencies.

### What's New

#### 1. Warm Single-Tool MCP Server (`agy-mem mcp` -> `memory_ops`) With `--no-mcp` & `--lazy` Modes
- **What it does:** `agy-mem install` now registers a lightweight, zero-PowerShell MCP stdio server (`mem`) exposing a single batched tool: **`memory_ops`**. In one tool call, Antigravity can pack up to 10 actions (`savings`/`stats`, `outline`, `read_section`, `context`, `search`, `lesson`, `handoff`, `archive`, `check`, `init`) with **zero PowerShell cold-start overhead** (~300–500 ms saved per command on Windows) and an automatic **8.8 KB inline output cap** with spill-to-disk recovery (`~/.gemini/cache/agy-mem/spills/`).
- **Antigravity protocol hardened:** Automatically detects and mirrors both **LSP `Content-Length`** and **NDJSON** framing per request, negotiates MCP `protocolVersion`, accepts both JSON arrays and stringified-JSON `ops` payloads (`vec_or_json_string`), supports `toolSummary`, and keeps the entire tool schema at just **456 bytes (~114 est. tokens)** (`<= 1,000 B` cap).
- **Tier-1 speed preserved:** Single small memory reads (`INDEX.md`, short topic files) stay on Antigravity's built-in `read_file` (~6.7 ms, zero cloud review).
- **Opt-out & lazy modes:**
  - Prefer pure zero-MCP hooks-only mode (`0 B` schema overhead)? Run `agy-mem install --no-mcp` (or `install.ps1 -NoMcp`) — it explicitly removes any stale `mcp_config.json` from prior installs.
  - Want `memory_ops` registered as lazy-loaded? Run `agy-mem install --lazy` (or `install.ps1 -Lazy`), which writes `"eager": false`.

#### 2. Live Cumulative Stats Ledger (`stats.jsonl` + `agy-mem stats` Alias + `--reset`)
- **What changed:** Every `memory_ops` MCP call, CLI `read --section` / `context` lookup, and `secret-guard` / writer block appends a compact JSONL record to `~/.gemini/cache/agy-mem/stats.jsonl` (lazily compacted into `stats-base.json` once it reaches 256 KB). `SessionStart` remains **100% read-only** so startup latency never increases.
- **What it reports:** `agy-mem stats` (new alias for `agy-mem savings`) now displays a live **Section 4 — Cumulative Ledger** tracking total calls, logical ops packed, Tier-2 cloud checks avoided by batching, measured bytes/tokens saved, spill tokens offloaded, PowerShell cold starts avoided, estimated wall-clock seconds saved, and secrets blocked — plus **honest live MCP schema byte accounting** (`0 B` when `--no-mcp`).
- **Clean reset:** Run `agy-mem stats --reset` (or `memory_ops` with `{"action":"stats","reset":true}`) anytime to zero the ledger.

#### 3. Windows Lock-Safe In-Place Upgrades & 2-Second `agy-mem rollback`
- **Lock-safe binary swaps:** On Windows, a running MCP server locks `agy-mem.exe` against direct overwriting (`OS Error 32`). `agy-mem install` now renames the live binary to `agy-mem.exe.old` before copying the new binary and cleans up stale `.old` files on the next run.
- **Non-destructive `--replace-node` backups & instant rollback:** Instead of permanently deleting `antigravity-memory-layer`, `install --replace-node` backs it up into `~/.gemini/cache/agy-mem/rollback/antigravity-memory-layer/` (stripping manifests safely if Windows holds a CWD lock on the old folder). Need to revert? Run `agy-mem rollback` to restore the backed-up legacy plugin and remove `agy-mem` in ~2 seconds while preserving 100% of your Markdown memories.

#### 4. Zero-Hint `agy plugin validate --strict` Compliance & Reliable Windows Validation
- **Complete plugin metadata:** `agy-mem install` now embeds a crisp vector icon (`assets/logo.svg`) and populates full `plugin.json` metadata (`displayName`, `logo`, `license`, `homepage`, `repository`, `keywords`, `suggestedPrompts`) so `agy plugin validate --strict` passes with **0 errors, 0 warnings, and 0 hints** in both default MCP and `--no-mcp` modes.
- **Reliable `doctor` checks:** `agy-mem doctor` now invokes `cmd /c agy plugin validate --strict` on Windows (and `agy` on Unix), runs a live stdio `initialize` + `tools/list` smoke test against `agy-mem mcp`, and detects active dual-hook conflicts against both `antigravity-memory-layer` and unified `agy-fast-mem` using active manifest detection.

#### 5. Shared `config.toml` Ecosystem Parity & Race-Free Atomic Writes
- **New `config.toml` keys:** Supports `max_output_bytes` (default `8800`), `enable_spill` (default `true`), and `stats_tracking` (default `true`), and silently accepts shared `agy-fast-mem` key `snapshot_max_chars` with zero warnings so users switching between standalone `agy-mem` and unified `agy-fast-mem` can share one `config.toml`.
- **Race-free atomic writes:** All file writes (`lesson`, `handoff`, `archive`, `stats` compaction) now use nanosecond-suffixed temp files (`.<name>.<nanos>.tmp`) before atomic rename to eliminate collisions under concurrent subagents.

### How to Upgrade
- **Windows (1-line PowerShell — default warm MCP mode):**
  ```powershell
  irm https://raw.githubusercontent.com/VRVirtuosos/agy-mem/main/install.ps1 | iex
  ```
- **Windows (hooks-only / zero MCP schema):**
  ```powershell
  & ([scriptblock]::Create((irm https://raw.githubusercontent.com/VRVirtuosos/agy-mem/main/install.ps1))) -NoMcp
  ```
- **From downloaded release binary:** `.\agy-mem-windows-x64.exe install` (add `--no-mcp`, `--lazy`, or `--replace-node` as desired; run `agy-mem rollback` anytime to restore a replaced legacy plugin).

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
