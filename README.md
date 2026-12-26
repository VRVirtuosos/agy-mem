# agy-mem

**Single-binary Rust local Markdown AI memory engine for Google Antigravity** (Windows, macOS, Linux).

Optional high-speed, zero-runtime-dependency companion to [`antigravity-memory-layer`](https://github.com/VRVirtuosos/antigravity-memory-layer) — uses the exact same `~/.gemini/memory/` and `<workspace>/.agents/memory/` plain-Markdown store format, with **~25× faster hooks (~3–6 ms)**, **true Okapi BM25 + fuzzy typo-tolerant search**, and **zero Node.js or Python required**.

---

## Why `agy-mem`?

| Feature | Node.js Edition (`antigravity-memory-layer`) | Rust Edition (`agy-mem`) |
| :--- | :--- | :--- |
| **Runtime Dependencies** | Node.js 20+ | **None** — single self-contained binary (~1.5 MB) |
| **`SessionStart` Hook Latency** | ~100–130 ms | **~3–10 ms** |
| **`PreToolUse` Secret Guard Latency** | ~60–90 ms | **~2–6 ms** |
| **Search Ranking** | Keyword + heading scorer | **Okapi BM25 + fuzzy typo matching** (`search` & `context`) |
| **Install** | `git clone` + `install.cmd` | **1-line PowerShell** (SHA-256 verified) or `agy-mem.exe install` |
| **Store Compatibility** | Plain Markdown (`~/.gemini/memory/` + `.agents/memory/`) | **100% identical format** — switch either direction anytime |

---

## Quick Install (Windows — No Git, No Node, No Rust Needed)

```powershell
irm https://raw.githubusercontent.com/VRVirtuosos/agy-mem/main/install.ps1 | iex
```

Or download `agy-mem-windows-x64.exe` from [**GitHub Releases**](https://github.com/VRVirtuosos/agy-mem/releases/latest) and run:

```powershell
.\agy-mem-windows-x64.exe install
```

### Migrating From `antigravity-memory-layer` (Node Edition)?
Pass `--replace-node` so `agy-mem` cleanly removes the Node plugin (preventing duplicate `SessionStart` hooks) while preserving 100% of your existing `~/.gemini/memory/*.md` files:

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

## CLI Reference

On Windows, the installer drops a convenient `%USERPROFILE%\.gemini\memory\agy-mem.cmd` wrapper:

```powershell
# Bootstrap .agents/memory/ (INDEX.md, ACTIVE.md, lessons-and-gotchas.md + .gitignore entry)
agy-mem init "C:\path\to\your-project"

# Okapi BM25 + fuzzy typo-tolerant search across global + project memory
agy-mem search "connection pooling" .
agy-mem search "conection poling" . --json --limit 5

# Search + expand the top matching section in full in one call
agy-mem context "deployment checklist" .

# Audit line budgets, broken INDEX.md links, orphan files, stale dates (>45d), and secrets
agy-mem check .

# Full live diagnostics (runs real cmd /c hooks, measures latency, checks for duplicate plugins)
agy-mem doctor .
```

### Environment Variables
- `GEMINI_HOME`: Override default `~/.gemini` directory.
- `ANTIGRAVITY_MEMORY_HOME`: Point global memory at a custom directory (e.g., OneDrive, Dropbox, or an Obsidian vault). Automatically protected by `secret-guard`.

---

## Security & Hygiene
- **Read-only `SessionStart` hook:** Hard `350 ms` stdin timeout, `<= 3.5 KB` cap, skips `Status: IDLE` `ACTIVE.md` files, flags `>7`-day stale hand-offs, and appends a 1 ms inline warning only when drift is detected.
- **UUID-safe `PreToolUse` secret guard:** Fast-exits `{}` on normal code files and blocks GitHub PATs, OpenAI/Anthropic `sk-` keys, Google `AIza` keys, AWS keys, Slack tokens, PEM private keys, JWTs, long `Bearer` tokens, DB URLs with passwords, and hardcoded secret assignments across `write_file`, `write_to_file`, `edit_file`, `replace_file_content`, `multi_replace_file_content`, and batched `apply_edits`.

---

## Pairing With `agy-fast` (Optional)

`agy-mem` works 100% standalone, and pairs cleanly with **`agy-fast`** when both plugins are installed in Antigravity:

- **Complementary responsibilities (zero overlap):** `agy-mem` handles **persistent cross-session memory** (decisions, deploy runbooks, gotchas, active hand-offs), while `agy-fast` accelerates **live codebase search, symbol outlines, and batched edits**.
- **Clean `SessionStart` merging:** Antigravity merges both plugins' `SessionStart` hooks automatically — giving you a live workspace/git snapshot from `agy-fast` alongside your Global + Project Memory Index and `ACTIVE.md` hand-off from `agy-mem` on turn 1.
- **Native `apply_edits` secret protection:** `agy-mem`'s `PreToolUse` secret-leak guard explicitly inspects `agy-fast`'s batched `apply_edits` payloads (both array and JSON-string `edits` modes, plus relative paths resolved against `cwd`), so batched memory updates stay protected against accidental credential leaks.
- **Shared latency hygiene:** Both plugins are designed around Antigravity's ~7 ms local `read_file` fast path — keeping startup injections compact and avoiding heavy MCP round-trips for reading small Markdown memory files.

---

## License

MIT — see [LICENSE](LICENSE).
