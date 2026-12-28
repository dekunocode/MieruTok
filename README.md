# TokenLens

Local-only, read-only token & fixed-cost diagnostic CLI for AI coding agents (**Antigravity / Orca**, **Codex**, and **Claude Code**).

TokenLens X-rays your per-turn prompt fixed costs (Rules, Skills, Plugins, MCP schemas) and streams your local session logs to measure actual uncached input, cache read efficiency, cache expiry re-billing events, and bloated tool outputs—then generates actionable diet prescriptions.

## Features

- **100% Local & Read-Only**: Never modifies your agent configs or logs, makes zero network calls, and ships as a single Rust binary.
- **Multi-Agent Auto-Detection**:
  - **Antigravity / Orca**: `~/.gemini/GEMINI.md`, `~/.gemini/config/` (rules, skills, plugins, MCP), `~/.agents/skills/`, `~/.gemini/antigravity/brain/*/.system_generated/logs/transcript.jsonl`, `%APPDATA%/orca/agy-sessions/*/brain/*/.system_generated/logs/transcript.jsonl`
  - **Codex**: `~/.codex/AGENTS.md`, `~/.codex/config.toml`, `~/.codex/skills/`, `~/.codex/sessions/**/*.jsonl`
  - **Claude Code**: `~/.claude/CLAUDE.md`, `~/.claude/rules/`, `~/.claude/skills/`, `~/.claude/plugins/`, `~/.claude/settings.json`, `~/.claude/projects/**/*.jsonl`
- **Privacy First**: Automatically redacts local usernames in paths (`~/...`, `/home/<user>/...`) by default (`--no-redact` to disable). Prompt bodies and conversation text are never included in reports.
- **Zero-Dependency HTML Report**: Single self-contained HTML file with inline CSS, inline SVG charts, and automatic light/dark mode.
- **Fast & Resilient**: Streaming JSONL parser scans 150–250+ sessions in ~150–300 ms and safely skips malformed lines without panicking.

## Installation

```bash
cargo build --release
# Binary: target/release/tokenlens (or tokenlens.exe on Windows)
```

## Usage

```bash
# 1-screen executive summary (default: last 14 days, Japanese)
tokenlens

# Fixed-cost X-ray (Rules, Skills, Plugins, MCP)
tokenlens audit

# Actual usage profile (daily, model, cache hit rate, cache expiries, tool output size)
tokenlens profile --days 14

# Combined summary + self-contained HTML report
tokenlens report --days 14 --out ./tokenlens-report.html --open

# English output / JSON output / disable path redaction
tokenlens --lang en
tokenlens report --days 14 --json
tokenlens audit --no-redact
```

### Path Overrides

All agent directories can be overridden via CLI flags:

- `--gemini-dir <PATH>`
- `--agents-dir <PATH>`
- `--orca-sessions-dir <PATH>`
- `--codex-dir <PATH>`
- `--claude-dir <PATH>`

## Architecture

```text
src/
  core/        # Reusable analysis engine (audit, profile, prescribe, redact, tokenizer)
  render/      # Output renderers (terminal, JSON, self-contained HTML)
  lib.rs       # Library exports for future GUI frontends
  main.rs      # CLI entrypoint
tests/
  tokenlens_tests.rs
```

## License

MIT
