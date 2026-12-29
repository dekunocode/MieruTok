# Changelog

All notable changes to **MieruTok** will be documented in this file.

## [0.1.0] - 2026-12-29

### Added
- **Initial public release of MieruTok** (`mierutok.exe` CLI + `mierutok-gui.exe` Rust/GPUI 0.3.0 Windows desktop app).
- **Context Audit**: Per-turn fixed-cost X-ray across Antigravity / Orca, Codex, and Claude Code (Rules, Skills, Plugins, Eager vs. Lazy MCP schemas), duplicate skill detection, and verbose skill `description` (>120 tok) alerts.
- **Session Profiler**: Streaming local JSONL log analysis for uncached input, cache reads, cache hit rate, cache expiry re-billing events, and tool output bloat.
- **Diet Prescriptions & Self-Contained HTML Reports**: Actionable cost-reduction recommendations with offline, zero-external-asset HTML reports.
- **Safe Preset Switching & Before/After Comparison**: Editable `~/.config/mierutok/presets.toml` (`minimal` / `dev` / `web` / `full`), `--dry-run` preview, automatic backups, lossless `mcp-stash.json`, and named snapshot diffs.
- **Privacy-First Redaction**: Username path redaction (`~` / `<user>`) enabled by default across CLI, GUI, JSON, and HTML outputs.
- **In-App Update Checker**: Daily background GitHub Releases version check (toggleable ON/OFF) + manual "Check Updates" button in the GUI status bar, linking to official GitHub Releases without self-overwriting ZIP bundles.
- **Legacy Compatibility**: Safe read-only fallback for pre-rename `~/.config/tokenlens/` backups, snapshots, presets, and stashed MCP definitions.
