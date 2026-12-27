# agy-mem

**Single-binary Rust local Markdown AI memory engine for Google Antigravity** (Windows, macOS, Linux).

Fast, zero-runtime-dependency persistent memory using plain Markdown files (`~/.gemini/memory/` + `<workspace>/.agents/memory/`): **~3–10 ms hooks**, **compact wire `SessionStart` recall (~70% fewer startup tokens)**, **live token-savings reporting (`agy-mem savings`)**, **Okapi BM25 + fuzzy search**, **targeted section outlines & reads**, **1-command structured writers (`lesson`, `handoff`, `archive`)**, **single-pass `RegexSet` secret-leak guard**, and a **bundled on-demand Antigravity skill** so you can trigger every feature in plain English.

Optional high-speed Rust companion to [`antigravity-memory-layer`](https://github.com/VRVirtuosos/antigravity-memory-layer) (100% identical Markdown store format — switch either direction anytime). See [CHANGELOG.md](CHANGELOG.md) for detailed release notes.

---

## Why `agy-mem`?

| Feature | Node.js Edition (`antigravity-memory-layer`) | Rust Edition (`agy-mem v1.1+`) |
| :--- | :--- | :--- |
| **Runtime Dependencies** | Node.js 20+ | **None** — single self-contained binary (~1.1–1.2 MB) |
| **`SessionStart` Hook Latency** | ~100–130 ms | **~3–10 ms** (zero-regex cold path) |
| **`SessionStart` Token Footprint** | Raw Markdown tables (~700 est. tok) | **Compact Wire Format (~210 est. tok, −70%)** |
| **`PreToolUse` Secret Guard** | Per-rule JS regex loop (~60–90 ms) | **Single-pass Rust `RegexSet` (~2–6 ms)** |
| **Search & Targeted Reads** | Keyword scorer | **Okapi BM25 + fuzzy search**, `outline`, `read --section`, bounded `context` |
| **Maintenance & Rotation** | Manual Markdown edits | **1-command `lesson`, `handoff`, `archive --older-than 90d`** |
| **Token Savings Visibility** | — | **Built-in `agy-mem savings` + inline `doctor`/`read`/`context` stats** |
| **Plain-English AI Discovery** | Rules only | **Lean `rules/AGENTS.md` (~195 tok) + bundled on-demand `agy-mem` skill** |

---

## Quick Install (Windows — No Git, No Node, No Rust Needed)

```powershell
irm https://raw.githubusercontent.com/VRVirtuosos/agy-mem/main/install.ps1 | iex
```

Or download the binary for your OS from [**GitHub Releases**](https://github.com/VRVirtuosos/agy-mem/releases/latest) and run:

```powershell
.\agy-mem-windows-x64.exe install
```

### Upgrading From `v1.0.0` or Migrating From `antigravity-memory-layer`
- **Upgrading `v1.0.0` -> `v1.1.0`:** Re-run `install.ps1` or `.\agy-mem-windows-x64.exe install`. It updates the binary, `rules/AGENTS.md`, and installs the bundled `skills/agy-mem/SKILL.md` while **preserving 100% of your existing Markdown memories**.
- **Migrating from the Node edition:** Pass `--replace-node` to cleanly remove the Node plugin (preventing duplicate `SessionStart` hooks) while preserving all existing `~/.gemini/memory/*.md` files:

```powershell
.\agy-mem-windows-x64.exe install --replace-node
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

`agy-mem install` automatically registers a lean `rules/AGENTS.md` (~195 est. tokens) and an on-demand bundled skill (`skills/agy-mem/SKILL.md`, 0 always-on tokens). That means you can simply ask Antigravity:

- *"Show me my memory token savings"* -> runs `agy-mem savings` and displays your live breakdown
- *"Save a lesson about the port 3000 conflict"* -> runs `agy-mem lesson` (deduplicated + secret-checked)
- *"Update my hand-off with what we're doing next"* / *"Mark memory idle"* -> runs `agy-mem handoff`
- *"Outline my infra memory file"* / *"Read the Deploy Commands section from infra.md"* -> runs `agy-mem outline` / `agy-mem read --section`
- *"Preview archiving old memory entries"* -> runs `agy-mem archive --all --older-than 90d --dry-run`
- *"Search archived memory for legacy Redis"* -> runs `agy-mem search --include-archive`
- *"Run memory doctor"* / *"Check memory health"* -> runs `agy-mem doctor` / `agy-mem check`

---

## Live Token-Savings Measurement (`agy-mem savings`)

Run `agy-mem savings .` (or ask Antigravity for your token savings) to inspect real, deterministic savings on your actual memory files (read-only, `<2 ms`, zero state files):

```text
agy-mem v1.1.0 — Live Token Savings Report
Workspace: C:\projects\my-app  (estimator: ~4 chars/token (est. tokens))

1. Startup Recall (per new session & subagent):
   Full Memory Dump (10 files):   18420 chars | ~ 4605 est. tokens
   Raw Markdown Index (v1.0):      2831 chars | ~  708 est. tokens
   Compact Wire Format (v1.1):      890 chars | ~  223 est. tokens
   -> Saved vs. Full Dump:       ~4382 est. tokens (95.2%)
   -> Saved vs. v1.0 Markdown:   ~485 est. tokens (68.5%)

2. Targeted Section Reads (`outline` + `read --section` / `context`):
   Avg. full topic file (7 files): ~610 est. tokens
   Avg. single section read:       ~112 est. tokens
   -> Saved per lookup:            ~498 est. tokens (81.6%)

3. Always-Loaded Plugin Rules Overhead (per session & subagent):
   v1.0 rules/AGENTS.md:         ~390 est. tokens
   v1.1 rules/AGENTS.md:         ~195 est. tokens (780 chars; -195 tokens / -50.0%)
   Bundled agy-mem skill:         0 always-on tokens (loads only on demand)

4. Projected Cumulative Savings (assuming 2 targeted section lookups/session):
    10 sessions:  ~  53780 est. tokens saved vs. Full Dump  |  ~ 16760 est. tokens saved vs. v1.0
    50 sessions:  ~ 268900 est. tokens saved vs. Full Dump  |  ~ 83800 est. tokens saved vs. v1.0
   100 sessions:  ~ 537800 est. tokens saved vs. Full Dump  |  ~167600 est. tokens saved vs. v1.0
```

Pass `--json` for machine-readable output.

---

## Full CLI Reference

On Windows, the installer drops a convenient `%USERPROFILE%\.gemini\memory\agy-mem.cmd` wrapper:

```powershell
# 1. Setup & Diagnostics
agy-mem init "C:\path\to\your-project"      # Bootstrap .agents/memory/ + .gitignore entry
agy-mem savings . [--json]                  # Measure live startup + section-read token savings
agy-mem check . [--json]                    # Lint line budgets, INDEX/Links targets, staleness & secrets
agy-mem doctor .                            # Live cmd /c hook test, latency, skill, config & savings check

# 2. Fast Targeted Recall (Low-Token Reads)
agy-mem outline infra.md . [--json]         # List section headings with Lstart-Lend line ranges & est. tokens
agy-mem read infra.md --section "Deploy" .  # Extract only one section + show exact token savings
agy-mem search "conection poling" .         # Okapi BM25 + fuzzy typo-tolerant search
agy-mem search "legacy redis" . --include-archive
agy-mem context "deployment" . --max-chars 1200  # Ranked matches + bounded top section + Related: links

# 3. Structured 1-Command Maintenance (Secret-Guarded)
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
```

Unknown keys or typos never break `SessionStart` — run `agy-mem doctor` or `agy-mem check` to inspect config warnings.

### Environment Variables
- `GEMINI_HOME`: Override default `~/.gemini` directory.
- `ANTIGRAVITY_MEMORY_HOME`: Point global memory at a custom directory (e.g., OneDrive, Dropbox, or an Obsidian vault). Automatically protected by `secret-guard`.

---

## Security & Hygiene
- **Read-only, zero-regex `SessionStart` hook:** Hard `350 ms` stdin timeout, configurable `max_inject_chars` cap, skips `Status: IDLE` `ACTIVE.md` files, preserves static `YYYY-MM-DD` dates for KV prompt-cache stability, and flags stale hand-offs / drift inline.
- **Single-pass `RegexSet` `PreToolUse` secret guard:** Fast-exits `{}` on normal code files and blocks GitHub PATs, OpenAI/Anthropic `sk-` keys, Google `AIza` keys, AWS keys, Slack tokens, PEM private keys, JWTs, long `Bearer` tokens, DB URLs with passwords, and hardcoded secret assignments across built-in file tools, `apply_edits`, `agy-mem lesson`, and `agy-mem handoff` — while staying UUID- and placeholder-safe.
- **Fenced code-block safe:** `# comments` inside ```` ``` ```` or `~~~` code blocks never break section outlines or search indexing.

---

## Pairing With `agy-fast` (Optional)

`agy-mem` works 100% standalone, and pairs cleanly with **`agy-fast`** when both plugins are installed in Antigravity:

- **Complementary responsibilities (zero overlap):** `agy-mem` handles **persistent cross-session memory** (decisions, deploy runbooks, gotchas, active hand-offs), while `agy-fast` accelerates **live codebase search, symbol outlines, and batched edits**.
- **Clean `SessionStart` merging:** Antigravity merges both plugins' `SessionStart` hooks automatically — giving you a live workspace/git snapshot from `agy-fast` alongside your compact Global + Project Memory Index from `agy-mem` on turn 1.
- **Native `apply_edits` secret protection:** `agy-mem`'s `PreToolUse` secret-leak guard explicitly inspects `agy-fast`'s batched `apply_edits` payloads (both array and JSON-string `edits` modes, plus relative paths resolved against `cwd`).
- **Shared latency hygiene:** Both plugins lean on Antigravity's ~7 ms local `read_file` fast path — keeping startup context compact and avoiding heavy MCP round-trips.

---

## Using `agy-mem` With Other Hook-Compatible AI Hosts
Because `agy-mem` speaks clean JSON over stdin/stdout, you can wire it into any editor or agent harness that supports command hooks:

```json
{
  "SessionStart": [{ "type": "command", "command": "/path/to/agy-mem hook session-start" }],
  "PreToolUse":   [{ "type": "command", "command": "/path/to/agy-mem hook secret-guard" }]
}
```

---

## License

MIT — see [LICENSE](LICENSE).
