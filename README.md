# TokenLens

Local-only token & fixed-cost diagnostic CLI + native **Rust / GPUI desktop app (`tokenlens-gui`)** + safe profile switcher for AI coding agents (**Antigravity / Orca**, **Codex**, and **Claude Code**).

TokenLens X-rays your per-turn prompt fixed costs (Rules, Skills, Plugins, and **Eager vs. Lazy MCP** schemas), detects duplicate skills and verbose skill `description` frontmatter (>120 tok), streams local session logs to measure uncached input, cache hit rate, cache expiry re-billing, and bloated tool outputs, generates concrete diet prescriptions, and lets you safely switch Antigravity plugin/MCP presets with automatic backups and Before/After comparison.

## Features

- **Dual Binaries, Shared Core (`tokenlens` CLI + `tokenlens-gui` Desktop App)**:
  - `tokenlens` — fast terminal/JSON/HTML CLI for scripts and automation.
  - `tokenlens-gui` — native Windows desktop dashboard built with **Rust + GPUI 0.3.0** featuring 4 tabs (**Overview**, **Context Audit**, **Session Profiler**, **Presets & Compare**), JA/EN toggle, Dark/Light theme, asynchronous background scanning, `.occlude()` confirmation modals, and self-contained HTML export.
- **100% Local & Privacy-First**: Zero network calls. Redacts local usernames in paths (`~/...`, `/home/<user>/...`) by default in both CLI and GUI (`--no-redact` / GUI toggle available). Prompt bodies and conversation text are never included in reports.
- **Accurate MCP Eager / Lazy Classification & Stashed Cache Exclusion**:
  - Separates **per-turn guaranteed fixed cost** (Rules + Skill catalogs + Eager MCP schemas + Lazy MCP tool-name lists) from **on-demand Lazy expansion potential**.
  - Excludes MCP servers removed from `mcp_config.json` or stashed in `mcp-stash.json` even when historical `agy-sessions/*/mcp/` caches remain on disk, ensuring `--dry-run` projections match post-apply `audit` 100%.
- **Duplicate Skill & Long `description` Diagnostics**:
  - Automatically detects skills registered from multiple active sources (e.g., `~/.gemini/config/skills/` and `plugins/*/skills/`) and flags `SKILL.md` frontmatter `description` fields exceeding 120 estimated tokens (~70% reducible via a concise 1-line summary without editing skill bodies).
- **Multi-Agent Auto-Detection**:
  - **Antigravity / Orca**: `~/.gemini/GEMINI.md`, `~/.gemini/config/` (rules, skills, plugins, `config.json`, `mcp_config.json`), `~/.agents/skills/`, `~/.gemini/antigravity/brain/*/.system_generated/logs/transcript.jsonl`, `%APPDATA%/orca/agy-sessions/*/brain/*/.system_generated/logs/transcript.jsonl`
  - **Codex**: `~/.codex/AGENTS.md`, `~/.codex/config.toml`, `~/.codex/skills/`, `~/.codex/sessions/**/*.jsonl`
  - **Claude Code**: `~/.claude/CLAUDE.md`, `~/.claude/rules/`, `~/.claude/skills/`, `~/.claude/plugins/`, `~/.claude/settings.json`, `~/.claude/projects/**/*.jsonl`
- **Before / After Snapshots (`snapshot` & `compare`)**:
  - Save named snapshots and compare fixed cost, Lazy potential, uncached input, cache hit rate, and cache expiry deltas in terminal, JSON, or self-contained HTML.
- **Safe Profile Switcher (`preset`)**:
  - Built-in editable presets (`minimal`, `dev`, `web`, `full`) via `~/.config/tokenlens/presets.toml`.
  - Non-destructive `serde_json::Value` patching of `config.json` (preserves `installProvenance`, `installedFrom`, `userSettings`, etc.).
  - Lossless MCP stashing (`mcp-stash.json`) + atomic writes + automatic `backup-initial` and timestamped backups + 1-command `preset restore`.
- **Zero-Dependency HTML Reports**: Single self-contained HTML file with inline CSS, inline SVG charts, and automatic light/dark mode.

## Installation

```bash
cargo build --release
# Binaries:
#   target/release/tokenlens      (or tokenlens.exe)      — CLI
#   target/release/tokenlens-gui  (or tokenlens-gui.exe)  — GPUI Desktop App
```

## Usage

### Desktop App (`tokenlens-gui`)

Launch `tokenlens-gui.exe` to scan local configs and recent session logs asynchronously (~200ms) and explore:
- **Overview**: KPI cards, per-agent & per-category horizontal bar charts, and Top Diet Prescriptions.
- **Context Audit**: Live search, agent/category/issue filters, Eager/Lazy MCP tags, and `DUP` / `DESC >120t` warning badges.
- **Session Profiler**: 7 / 14 / 30-day window switching, daily cache efficiency stacked chart, per-model breakdown, worst sessions, and cache expiry events.
- **Presets & Compare**: 1-click Dry-Run previews (`minimal` / `dev` / `web` / `full`), confirmation-modal Apply & backup Restore, Snapshot saving, 2-point Before/After comparison, and self-contained HTML export.

### 1. Measure & Diagnose (Read-Only)

```bash
# 1-screen executive summary (default: last 14 days, Japanese)
tokenlens

# Fixed-cost X-ray with Eager/Lazy MCP split
tokenlens audit

# Actual usage profile (daily, model, cache hit rate, cache expiries, tool output size)
tokenlens profile --days 14

# Combined summary + self-contained HTML report
tokenlens report --days 14 --out ./tokenlens-report.html --open

# English / JSON / unredacted paths
tokenlens --lang en
tokenlens report --days 14 --json
tokenlens audit --no-redact
```

### 2. Snapshot & Before/After Compare

```bash
# Save baseline snapshot
tokenlens snapshot --name before

# ...adjust plugins/MCPs or switch preset...

# Save follow-up snapshot and compare
tokenlens snapshot --name after
tokenlens compare before after --out ./tokenlens-diff.html --open
```

### 3. Safe Profile Switching (Antigravity Plugins & MCP)

```bash
# Initialize editable presets.toml (~/.config/tokenlens/presets.toml)
tokenlens preset init

# List or inspect presets
tokenlens preset list
tokenlens preset show dev

# Preview exact changes and estimated token savings (zero files modified)
tokenlens preset apply minimal --dry-run
tokenlens preset apply dev --dry-run

# Apply with automatic backup (creates backup-initial on first run + timestamped backup)
tokenlens preset apply dev

# Restore previous or initial configuration byte-for-byte
tokenlens preset restore
tokenlens preset restore backup-initial
```

### Global Path Overrides

- `--state-dir <PATH>` (snapshots, `presets.toml`, `mcp-stash.json`, backups)
- `--gemini-dir <PATH>`
- `--agents-dir <PATH>`
- `--orca-sessions-dir <PATH>`
- `--codex-dir <PATH>`
- `--claude-dir <PATH>`

## Architecture

```text
src/
  core/        # Reusable engine (audit, profile, prescribe, snapshot, compare, preset, redact, tokenizer)
  render/      # Output renderers (terminal, JSON, self-contained HTML)
  gui/         # GPUI 0.3.0 desktop dashboard (theme, search_input, view, tabs)
  lib.rs       # Library exports shared by CLI and GUI
  main.rs      # CLI entrypoint (tokenlens)
  gui_main.rs  # Desktop GUI entrypoint (tokenlens-gui)
resources/
  app.rc       # UTF-8 Windows VERSIONINFO + embedded icon
  tokenlens.ico
docs/
  spec-phase2.md
  spec-phase3.md
tests/
  tokenlens_tests.rs
```

## License

MIT
