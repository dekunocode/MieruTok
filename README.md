# TokenLens

Local-only token & fixed-cost diagnostic CLI + safe profile switcher for AI coding agents (**Antigravity / Orca**, **Codex**, and **Claude Code**).

TokenLens X-rays your per-turn prompt fixed costs (Rules, Skills, Plugins, and **Eager vs. Lazy MCP** schemas), streams local session logs to measure uncached input, cache hit rate, cache expiry re-billing, and bloated tool outputs, generates concrete diet prescriptions, and lets you safely switch Antigravity plugin/MCP presets with automatic backups and Before/After comparison.

## Features

- **100% Local & Privacy-First**: Zero network calls, single Rust binary. Redacts local usernames in paths (`~/...`, `/home/<user>/...`) by default (`--no-redact` to disable). Prompt bodies and conversation text are never included in reports.
- **Accurate MCP Eager / Lazy Classification**:
  - Separates **per-turn guaranteed fixed cost** (Rules + Skill catalogs + Eager MCP schemas + Lazy MCP tool-name lists) from **on-demand Lazy expansion potential** and excludes stale/inactive MCP cache directories.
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
# Binary: target/release/tokenlens (or tokenlens.exe on Windows)
```

## Usage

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
  lib.rs       # Library exports for future GUI frontends
  main.rs      # CLI entrypoint
docs/
  spec-phase2.md
tests/
  tokenlens_tests.rs
```

## License

MIT
