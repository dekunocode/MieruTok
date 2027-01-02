# MieruTok

[日本語](README.md) | **English** | [简体中文](README.zh-CN.md)

**X-ray the hidden per-turn token fixed costs of your AI coding agents — 100% locally.**  
A local-only token & fixed-cost diagnostic CLI (`mierutok`) and native **Rust + GPUI desktop app (`mierutok-gui`)** for **Antigravity / Orca**, **Codex**, and **Claude Code**.

![Platform](https://img.shields.io/badge/Platform-Windows%2010%2F11%20(x64)-0078D4?style=flat-square)
![Stack](https://img.shields.io/badge/Stack-Rust%20%2B%20GPUI%200.3.0-orange?style=flat-square)
![Version](https://img.shields.io/badge/Version-v0.3.0-2ea44f?style=flat-square)
![License](https://img.shields.io/badge/License-MIT-blue?style=flat-square)

---

![MieruTok Overview (Light Theme, English UI)](docs/screenshots/overview-light-en.png)

## Key Features

- **Dual Binaries, Shared Core (`mierutok` CLI + `mierutok-gui` Desktop App)**
  - `mierutok.exe`: Fast CLI with terminal summaries, JSON output, self-contained HTML reports, snapshot comparison, and safe preset switching.
  - `mierutok-gui.exe`: Native Windows desktop dashboard built with **Rust + GPUI 0.3.0** featuring 5 tabs (**Overview**, **Audit**, **Diet Simulator**, **Profiler**, **Presets & Compare**), JA/EN toggle, Dark/Light themes, **2-stage streaming scan** (instant fixed-cost audit followed by async session log profiling), **Japanese IME-ready search & `Ctrl+K` Command Palette**, first-run **3-second onboarding guide**, and **config-change auto-detection banner**.
- **Fixed-Cost X-Ray Health Bar & Diagnostic Card Export (Overview)**
  - At-a-glance 200k context occupancy bar, health grade (S–D), category breakdown (Rules / Skills / Eager MCP / Lazy Catalog), immediate estimated savings, and monthly fixed-cost estimate.
  - One-click prescription actions jump straight to filtered Audit rows, Diet Simulator, or Presets.
  - Export redaction-aware **X-Ray Diagnostic Cards (PNG image / Markdown clipboard copy)** for safe sharing in docs, blogs, or team chats.
- **Per-Turn Fixed-Cost X-Ray (Context Audit)**
  - Measures character counts and estimated tokens across Rules (`GEMINI.md` / `AGENTS.md` / `CLAUDE.md`), Skills (`SKILL.md`), Plugins, and **Eager vs. Lazy MCP** schemas.
  - Automatically flags **duplicate skills** registered in multiple roots and **verbose skill descriptions (>120 tokens)**.
  - Supports **sortable columns**, smooth **virtualized list rendering**, and **expandable rows with direct file opening**.
- **Interactive Diet Simulator & 1-Click Undo (Diet Simulator)**
  - Toggle plugins, MCP servers, and duplicate/verbose skills hypothetically to preview real-time per-turn token savings, grade changes, and monthly cost impact before touching any config file.
  - Save the simulated setup as a custom preset or apply immediately with automatic backup and **1-click Undo**.
- **Real Session Log Profiler (Session Profiler)**
  - Streams local JSONL session logs to measure uncached input, cache reads, output tokens, cache hit rate, **cache expiry re-billing events**, and bloated tool outputs.
  - Supports **7d / 14d / 30d / All** ranges and visualizes daily **first-turn (cold-start) measured `input_tokens`** with a **fixed-cost baseline overlay**, **snapshot boundary markers**, and **bar hover details**.
- **Safe Preset Switching & Live Before/After Comparison (Presets & Compare)**
  - Editable presets (`minimal`, `dev`, `web`, `full`, plus custom presets) in `~/.config/mierutok/presets.toml`.
  - Supports `--dry-run` previews, automatic pre-apply backups (`backup-initial` + timestamped), lossless MCP stashing (`mcp-stash.json`), and **1-click Undo** / restore.
  - Compare any two snapshots — or compare a saved snapshot directly against your **current live state (`Live`)** — pairing fixed-cost estimate deltas with **real measured first-turn Before/After stats**.
- **Privacy-First & Redacted by Default**
  - All config and log analysis runs 100% locally — your files and logs are never uploaded (only an optional GitHub Releases version check is performed, which can be toggled ON/OFF in the status bar).
  - Usernames in local paths are redacted to `~` / `<user>` by default across the UI, diagnostic cards (PNG/MD), and HTML reports.

## Screenshots

| Overview (Fixed-Cost X-Ray Health Bar) | Context Audit (Expandable · Sortable · Virtualized) |
|---|---|
| ![Overview](docs/screenshots/overview-ja.png) | ![Context Audit](docs/screenshots/audit-ja.png) |

| Diet Simulator (Real-Time Preview · 1-Click Undo) | Session Profiler (Baseline · Snapshot Markers · All) |
|---|---|
| ![Diet Simulator](docs/screenshots/diet-simulator-ja.png) | ![Session Profiler](docs/screenshots/profiler-ja.png) |

| Presets & Compare (Dry-Run · Live Diff) | Light Theme (English UI) |
|---|---|
| ![Presets & Compare](docs/screenshots/presets-compare-ja.png) | ![Light Theme English UI](docs/screenshots/overview-light-en.png) |

## Download & Usage

Download `MieruTok-v0.3.0-windows-x64.zip` from [GitHub Releases (Latest)](https://github.com/dekunocode/MieruTok/releases/latest) and extract it to any folder.

- **Desktop App**: Launch `mierutok-gui.exe` to automatically run a 2-stage streaming scan of your local agent configs and session logs.
- **Keyboard Shortcuts**: `Ctrl+K` Command Palette · `Ctrl+1..5` Switch Tabs · `Ctrl+F` Focus Search · `Ctrl+R` Rescan · `Esc` Dismiss Overlays.
- **CLI**: Run `mierutok.exe` directly or add its folder to your `PATH`.
- **In-App Update Checker**: Use the bottom status bar in `mierutok-gui` to click **Check Updates** manually or toggle **Auto-check: ON/OFF** (default ON, once per day). When a newer release is available, a banner links directly to the official GitHub Releases page.

## CLI Subcommands

```powershell
# 1-screen summary (Top fixed costs + 14-day profile + diet prescriptions)
mierutok

# Fixed-cost X-ray audit (Rules / Skills / Plugins / Eager & Lazy MCP)
mierutok audit

# Real session log profiler (last 14 days; --days 0 for all time)
mierutok profile --days 14

# Combined report + self-contained HTML export
mierutok report --days 14 --out ./mierutok-report.html --open

# English output / JSON / disable path redaction
mierutok --lang en
mierutok report --days 14 --json
mierutok audit --no-redact

# Snapshots & Before/After comparison
mierutok snapshot --name before
mierutok snapshot --name after
mierutok compare before after --out ./mierutok-diff.html --open

# Safe preset switching (Antigravity)
mierutok preset init
mierutok preset list
mierutok preset show dev
mierutok preset apply minimal --dry-run
mierutok preset apply dev
mierutok preset restore
```

### Global Options

| Option | Description |
|---|---|
| `--lang <ja\|en>` | Output language (default: `ja`) |
| `--json` | Emit structured JSON output |
| `--no-redact` | Disable username path redaction (`~` / `<user>`) |
| `--state-dir <DIR>` | Override state directory (default: `~/.config/mierutok`) |
| `--gemini-dir` / `--agents-dir` / `--orca-sessions-dir` / `--codex-dir` / `--claude-dir` | Override individual agent scan directories |

## Supported Local Sources

- **Antigravity / Orca**: `~/.gemini/GEMINI.md`, `~/.gemini/config/` (rules, skills, plugins, `config.json`, `mcp_config.json`), `~/.agents/skills/`, `~/.gemini/antigravity/brain/*/.system_generated/logs/transcript.jsonl`, `%APPDATA%/orca/agy-sessions/*/brain/*/.system_generated/logs/transcript.jsonl`
- **Codex**: `~/.codex/AGENTS.md`, `~/.codex/skills/`, `~/.codex/config.toml`, `~/.codex/sessions/**/*.jsonl`
- **Claude Code**: `~/.claude/CLAUDE.md`, `~/.claude/rules/`, `~/.claude/skills/`, `~/.claude/settings.json`, `~/.claude/projects/**/*.jsonl`

## Build from Source

Requirements: Windows 10/11 (x64), Rust toolchain (edition 2024), Visual Studio Build Tools (MSVC).

```powershell
cargo test
cargo clippy --all-targets -- -D warnings
cargo build --release
# Outputs:
#   target/release/mierutok.exe      — CLI
#   target/release/mierutok-gui.exe  — GPUI Desktop App
```

## License

[MIT License](LICENSE) — Copyright (c) 2026 dekunocode
