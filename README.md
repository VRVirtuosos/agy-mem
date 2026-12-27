# agy-mem

**Single-binary Rust local Markdown AI memory engine for Google Antigravity** (Windows, macOS, Linux).

Fast, zero-runtime-dependency persistent memory using plain Markdown files (`~/.gemini/memory/` + `<workspace>/.agents/memory/`): **~3–10 ms hooks**, **compact wire `SessionStart` recall (~70% fewer startup tokens)**, **optional warm single-tool MCP server (`memory_ops`, `<= 1 KB` schema, zero PowerShell)**, **live cumulative token & time savings ledger (`agy-mem stats` / `savings`)**, **Okapi BM25 + fuzzy search**, **targeted section outlines & reads**, **1-command structured writers (`lesson`, `handoff`, `archive`)**, **single-pass `RegexSet` secret-leak guard**, **lock-safe Windows upgrades + 2-second `rollback`**, and **zero-hint `agy plugin validate --strict` compliance**.

> **Want fast codebase search, symbol outlines, atomic edits, AND local memory in one plugin?** Check out our unified Rust sister plugin [**`VRVirtuosos/agy-fast-mem`**](https://github.com/VRVirtuosos/agy-fast-mem), which combines `agy-mem` with an in-process Rust `ripgrep` code acceleration engine in a single binary. Keep **`agy-mem`** if you want lightweight standalone memory only.

Optional high-speed Rust companion to [`antigravity-memory-layer`](https://github.com/VRVirtuosos/antigravity-memory-layer) (100% identical Markdown store format — switch either direction anytime). See [CHANGELOG.md](CHANGELOG.md) for detailed release notes.

> [!IMPORTANT]
> **Platform Testing Note (Linux & macOS Feedback Welcome!):** **Windows x64 has been thoroughly tested live inside Google Antigravity**, and Linux (`x86_64`) and macOS (`arm64`) binaries are compiled and tested automatically via GitHub Actions — **however, the Linux and macOS builds have NOT yet been hands-on tested on live Linux/macOS Antigravity workstations.** If you run `agy-mem` on Linux or macOS, **please let us know whether everything works as expected or report any issues/bugs via [GitHub Issues](https://github.com/VRVirtuosos/agy-mem/issues)!**

---

## Why `agy-mem`?

| Feature | Node.js Edition (`antigravity-memory-layer`) | Rust Edition (`agy-mem v1.2+`) |
| :--- | :--- | :--- |
| **Runtime Dependencies** | Node.js 20+ | **None** — single self-contained binary (~1.25 MB) |
| **`SessionStart` Hook Latency** | ~100–130 ms | **~3–10 ms** (zero-regex, 100% read-only) |
| **`SessionStart` Token Footprint** | Raw Markdown tables (~700 est. tok) | **Compact Wire Format (~210 est. tok, −70%)** |
| **Warm Batch Execution** | Shell / PowerShell spawns | **Optional warm `memory_ops` MCP tool** (1–10 ops/call, zero PowerShell, or `--no-mcp` for 0 B schema) |
| **`PreToolUse` Secret Guard** | Per-rule JS regex loop (~60–90 ms) | **Single-pass Rust `RegexSet` (~2–6 ms)** |
| **Search & Targeted Reads** | Keyword scorer | **Okapi BM25 + fuzzy search** (with optional YAML frontmatter `tags` boost & `deprecated` downrank), `outline`, `read --section`, bounded `context` |
| **Maintenance & Safety** | Manual Markdown edits | **1-command `lesson` (Jaccard paraphrase dedup), `handoff`, `archive`, `reindex`**, full zero-regex walk-test link verification, zero-cost `CONTEXT.md` awareness, lock-safe Windows upgrades & **2-second `rollback`** |
| **Token & Time Visibility** | — | **Live `agy-mem stats` / `savings` + cumulative `stats.jsonl` ledger** |
| **Strict Plugin Validation** | Basic manifest | **Zero-hint `agy plugin validate --strict`** (embedded SVG logo + full metadata) |

---

## Quick Install (No Git, No Node, No Rust Needed)

### Windows (1-Line PowerShell — SHA-256 Verified)
```powershell
# Default: Hooks + warm `memory_ops` MCP tool (~140 est. tokens schema, zero PowerShell)
irm https://raw.githubusercontent.com/VRVirtuosos/agy-mem/main/install.ps1 | iex
```

Prefer **hooks-only mode (`0 B` MCP schema)** or **lazy MCP loading**?

```powershell
# Hooks-only mode (no MCP server registered, 0 B schema overhead)
& ([scriptblock]::Create((irm https://raw.githubusercontent.com/VRVirtuosos/agy-mem/main/install.ps1))) -NoMcp

# Lazy MCP mode (`memory_ops` registered with eager: false)
& ([scriptblock]::Create((irm https://raw.githubusercontent.com/VRVirtuosos/agy-mem/main/install.ps1))) -Lazy
```

### macOS & Linux (1-Line POSIX `sh` — SHA-256 Verified)
```sh
curl -fsSL https://raw.githubusercontent.com/VRVirtuosos/agy-mem/main/install.sh | sh
# Hooks-only (0 B MCP schema) or migrating from Node edition:
curl -fsSL https://raw.githubusercontent.com/VRVirtuosos/agy-mem/main/install.sh | sh -s -- --no-mcp
curl -fsSL https://raw.githubusercontent.com/VRVirtuosos/agy-mem/main/install.sh | sh -s -- --replace-node
```

### Self-Update & Cache Hygiene Anytime
```powershell
agy-mem update --check       # Check for a newer GitHub Release without modifying files
agy-mem update               # Pure-Rust SHA-256 verified update (preserves --no-mcp / --lazy)
agy-mem clean-cache --dry-run # Preview pruning temporary spill & .old files (keeps memories & stats)
```

Or download the binary for your OS from [**GitHub Releases**](https://github.com/VRVirtuosos/agy-mem/releases/latest) and run:

```powershell
.\agy-mem-windows-x64.exe install                # Default (hooks + warm MCP)
.\agy-mem-windows-x64.exe install --no-mcp       # Hooks-only (removes any prior mcp_config.json)
.\agy-mem-windows-x64.exe install --lazy         # Warm MCP with eager: false
```

### Upgrading, Migrating & Instant Rollback
- **Upgrading `v1.0` / `v1.1` -> `v1.2.0`:** Re-run `install.ps1` or `.\agy-mem-windows-x64.exe install`. Binary updates are **Windows lock-safe** (live `.exe` is rotated to `.exe.old` before copying), and **100% of your existing Markdown memories are preserved**.
- **Migrating from the Node edition (`antigravity-memory-layer`):** Pass `--replace-node` (or `-ReplaceNode` in `install.ps1`). Instead of deleting the Node plugin, `agy-mem` safely backs it up to `~/.gemini/cache/agy-mem/rollback/antigravity-memory-layer/` so you can revert anytime:

```powershell
.\agy-mem-windows-x64.exe install --replace-node
```

- **2-Second Rollback:** Restores the backed-up legacy plugin and removes `agy-mem` while leaving all Markdown memories untouched:

```powershell
& "$env:USERPROFILE\.gemini\config\plugins\agy-mem\bin\agy-mem.exe" rollback
```

### Build From Source (Any OS with Rust 1.80+)
```powershell
git clone https://github.com/VRVirtuosos/agy-mem.git
cd agy-mem
cargo build --release
.\target\release\agy-mem.exe install
```

### Uninstall
```powershell
& "$env:USERPROFILE\.gemini\config\plugins\agy-mem\bin\agy-mem.exe" uninstall
```
Removes only the plugin folder — **all of your Markdown memories remain untouched**.

---

## Just Ask Antigravity in Plain English

`agy-mem install` automatically registers a lean `rules/AGENTS.md` (<900 chars, ~210 est. tokens), an optional warm `memory_ops` MCP tool, and an on-demand bundled skill (`skills/agy-mem/SKILL.md`, 0 always-on tokens). Simply ask Antigravity:

- *"Show me my memory token savings and live stats"* -> runs `memory_ops(savings)` or `agy-mem stats`
- *"Reset my live memory stats"* -> runs `agy-mem stats --reset`
- *"Save a lesson about the port 3000 conflict"* -> runs `lesson` (deduplicated + secret-checked)
- *"Update my hand-off with what we're doing next"* / *"Mark memory idle"* -> runs `handoff`
- *"Outline my infra memory file"* / *"Read the Deploy Commands section from infra.md"* -> runs `outline` / `read_section`
- *"Preview archiving old memory entries"* -> runs `archive --all --older-than 90d --dry-run`
- *"Search archived memory for legacy Redis"* -> runs `search --include-archive`
- *"Run memory doctor"* / *"Check memory health"* -> runs `agy-mem doctor` / `check`

---

## Live Token-Savings & Cumulative Stats (`agy-mem stats` / `savings`)

Run `agy-mem stats .` (or `agy-mem savings .`) to inspect both static savings on your actual Markdown files **and** live cumulative savings recorded in `~/.gemini/cache/agy-mem/stats.jsonl`:

```text
agy-mem v1.2.0 — Live Token Savings & Stats Report
Workspace: C:\projects\my-app  (estimator: ~4 chars/token (est. tokens))

1. Startup Recall (per new session & subagent):
   Full Memory Dump (10 files):   18420 chars | ~ 4605 est. tokens
   Raw Markdown Index (v1.0):      2831 chars | ~  708 est. tokens
   Compact Wire Format (v1.2):      890 chars | ~  223 est. tokens
   -> Saved vs. Full Dump:       ~4382 est. tokens (95.2%)
   -> Saved vs. v1.0 Markdown:   ~485 est. tokens (68.5%)

2. Targeted Section Reads (`outline` + `read --section` / `context`):
   Avg. full topic file (7 files): ~610 est. tokens
   Avg. single section read:       ~112 est. tokens
   -> Saved per lookup:            ~498 est. tokens (81.6%)

3. Always-Loaded Plugin Prompt Overhead:
   v1.0 rules/AGENTS.md:         ~390 est. tokens
   v1.2 rules/AGENTS.md:         ~209 est. tokens (836 chars; -181 tokens / -46.4%)
   Warm MCP tool (`memory_ops`): ~114 est. tokens (456 B schema; pass `--no-mcp` for 0 B)
   Bundled agy-mem skill:         0 always-on tokens (loads only on demand)

4. Live Cumulative Ledger (~/.gemini/cache/agy-mem/stats.jsonl):
   Calls / ops packed:           12 calls / 34 ops -> 22 Tier-2 cloud check(s) avoided
   Measured read savings:        ~6420 est. tokens (25680 B)  |  Spill offloaded: ~1100 tok
   PowerShell starts avoided:    12  |  Est. time saved: 5.4 s  |  Secrets blocked: 1

5. Projected Cumulative Savings (assuming 2 targeted section lookups/session):
    10 sessions:  ~  53780 est. tokens saved vs. Full Dump  |  ~ 16620 est. tokens saved vs. v1.0
    50 sessions:  ~ 268900 est. tokens saved vs. Full Dump  |  ~ 83100 est. tokens saved vs. v1.0
   100 sessions:  ~ 537800 est. tokens saved vs. Full Dump  |  ~166200 est. tokens saved vs. v1.0
```

Pass `--json` for machine-readable output, or `--reset` to clear the live cumulative ledger.

---

## Full CLI Reference

On Windows, the installer drops a convenient `%USERPROFILE%\.gemini\memory\agy-mem.cmd` wrapper:

```powershell
# 1. Setup, Diagnostics & Lifecycle
agy-mem install [--replace-node] [--no-mcp] [--lazy] [--skip-doctor]
agy-mem init "C:\path\to\your-project"      # Bootstrap .agents/memory/ + .gitignore entry
agy-mem stats . [--json] [--reset]          # Live token savings + cumulative ledger (alias: savings)
agy-mem check . [--json]                    # Lint line budgets, INDEX/Links targets, staleness & secrets
agy-mem doctor .                            # Live hooks, MCP smoke test, strict validation, conflicts & savings
agy-mem rollback                            # Restore backed-up legacy plugin & remove agy-mem (keeps memories)
agy-mem mcp                                 # Run dual-framing (Content-Length + NDJSON) MCP stdio server

# 2. Fast Targeted Recall (Low-Token Reads)
agy-mem outline infra.md . [--json]         # List section headings with Lstart-Lend line ranges & est. tokens
agy-mem read infra.md --section "Deploy" .  # Extract only one section + show exact token savings
agy-mem search "conection poling" .         # Okapi BM25 + fuzzy typo-tolerant search
agy-mem search "legacy redis" . --include-archive
agy-mem context "deployment" . --max-chars 1200  # Ranked matches + bounded top section + Related: links

# 3. Structured 1-Command Maintenance (Secret-Guarded, Atomic)
agy-mem lesson "Port 3000 conflict" "Stale dev process" "Kill old PID before restart" .
agy-mem handoff . --status active --goal "Ship v2" --next "Run tests" --next "Deploy beta" --blockers "None"
agy-mem handoff . --status idle
agy-mem archive --all . --older-than 90d --dry-run  # Preview moving old dated bullets to archive/
agy-mem archive lessons-and-gotchas.md . --older-than 90d
```

### Cross-Topic `Links:` Header
Declare related memory files near the top (first 15 lines) of any topic file:

```markdown
Links: infra-beta-prod.md, lessons-and-gotchas.md
```

- `agy-mem context` and `agy-mem read --section` surface these as a 1-line `Related:` hint.
- `agy-mem check` validates every `Links:` target and flags broken links as errors.

### Optional Configuration (`~/.gemini/memory/config.toml`)
Create `~/.gemini/memory/config.toml` (or `$ANTIGRAVITY_MEMORY_HOME/config.toml`) to customize defaults with zero extra dependencies:

```toml
inject_format = "compact"        # "compact" (default, ~70% fewer tokens) or "markdown" (v1.0 tables)
max_inject_chars = 3500          # SessionStart character cap (500..16000)
inject_active = true             # Include non-IDLE ACTIVE.md at SessionStart
stale_topic_days = 45            # Days before topic files show stale warnings
stale_active_days = 7            # Days before ACTIVE.md flags [STALE HAND-OFF]
default_context_max_chars = 1200 # Default char cap for `agy-mem context` expanded match
max_output_bytes = 8800          # Inline MCP `memory_ops` byte cap before spill-to-disk
enable_spill = true              # Spill oversized MCP outputs to ~/.gemini/cache/agy-mem/spills/
stats_tracking = true            # Record live cumulative usage in ~/.gemini/cache/agy-mem/stats.jsonl
```

Shared `agy-fast-mem` keys (like `snapshot_max_chars`) are accepted silently with zero warnings so one `config.toml` works across both plugins. Unknown keys or typos never break `SessionStart` — run `agy-mem doctor` or `agy-mem check` to inspect warnings.

### Environment Variables
- `GEMINI_HOME`: Override default `~/.gemini` directory.
- `ANTIGRAVITY_MEMORY_HOME`: Point global memory at a custom directory (e.g., OneDrive, Dropbox, or an Obsidian vault). Automatically protected by `secret-guard`.

---

## Security & Hygiene
- **Read-only, zero-regex `SessionStart` hook:** Hard `350 ms` stdin timeout, configurable `max_inject_chars` cap, skips `Status: IDLE` `ACTIVE.md` files, preserves static `YYYY-MM-DD` dates for KV prompt-cache stability, never writes `stats.jsonl`, and flags stale hand-offs / drift inline.
- **Single-pass `RegexSet` `PreToolUse` secret guard:** Fast-exits `{}` on normal code files and blocks GitHub PATs, OpenAI/Anthropic `sk-` keys, Google `AIza` keys, AWS keys, Slack tokens, PEM private keys, JWTs, long `Bearer` tokens, DB URLs with passwords, and hardcoded secret assignments across built-in file tools, `apply_edits`, `agy-mem lesson`, `agy-mem handoff`, and `memory_ops` — while staying UUID- and placeholder-safe.
- **Race-free atomic writes:** All writes use nanosecond-suffixed temp files before atomic rename so concurrent subagents never collide.
- **Fenced code-block safe:** `# comments` inside ```` ``` ```` or `~~~` code blocks never break section outlines or search indexing.

---

## Pairing With `agy-fast` or Upgrading to `agy-fast-mem`

- **Standalone `agy-mem` + upstream `agy-fast`:** Both plugins pair cleanly — Antigravity merges their `SessionStart` hooks automatically, and `agy-mem`'s `PreToolUse` secret guard inspects `apply_edits` payloads natively.
- **Unified All-in-One Rust (`VRVirtuosos/agy-fast-mem`):** If you want in-process Rust `ripgrep` code search, 18-language symbol outlining (including Second Life LSL/SLua, JS/TS, Rust, Python, SQL, HTML/CSS), atomic multi-file edits, concurrent checks, **and** all of `agy-mem` in a single Rust binary, install [**`agy-fast-mem`**](https://github.com/VRVirtuosos/agy-fast-mem) instead (avoid keeping both `agy-mem` and `agy-fast-mem` active at the same time — `agy-mem doctor` checks for active manifests and warns automatically).

---

## Using `agy-mem` With Other Hook-Compatible AI Hosts
Because `agy-mem` speaks clean JSON over stdin/stdout (and standard MCP over stdio via `agy-mem mcp`), you can wire it into any editor or agent harness that supports command hooks or MCP:

```json
{
  "SessionStart": [{ "type": "command", "command": "/path/to/agy-mem hook session-start" }],
  "PreToolUse":   [{ "type": "command", "command": "/path/to/agy-mem hook secret-guard" }]
}
```

---

## License

MIT — see [LICENSE](LICENSE).
