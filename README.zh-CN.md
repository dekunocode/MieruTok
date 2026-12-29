# MieruTok

[日本語](README.md) | [English](README.en.md) | **简体中文**

**纯本地透视 AI 编程代理的“隐形每轮 Token 固定成本”。**  
支持 **Antigravity / Orca**、**Codex**、**Claude Code** 的纯本地 Token 与固定成本诊断命令行工具（`mierutok`）＋ **Rust + GPUI 原生桌面应用（`mierutok-gui`）**。

![Platform](https://img.shields.io/badge/Platform-Windows%2010%2F11%20(x64)-0078D4?style=flat-square)
![Stack](https://img.shields.io/badge/Stack-Rust%20%2B%20GPUI%200.3.0-orange?style=flat-square)
![Version](https://img.shields.io/badge/Version-v0.2.0-2ea44f?style=flat-square)
![License](https://img.shields.io/badge/License-MIT-blue?style=flat-square)

---

![MieruTok 概览界面](docs/screenshots/overview-ja.png)

## 核心特性

- **双二进制・共享核心（`mierutok` CLI ＋ `mierutok-gui` 桌面应用）**
  - `mierutok.exe`: 支持终端摘要、JSON 输出、独立 HTML 报告、快照对比与安全预设切换的高速 CLI。
  - `mierutok-gui.exe`: 基于 **Rust + GPUI 0.3.0** 的 Windows 原生桌面应用，包含 4 个标签页（**概览** / **固定成本审计** / **会话分析** / **预设与对比**）、日英双语切换、深浅色主题、异步扫描与 HTML 导出。
- **每轮固定成本透视（Context Audit）**
  - 按代理与分类统计 Rules（`GEMINI.md` / `AGENTS.md` / `CLAUDE.md`）、Skills（`SKILL.md`）、Plugins 及 **Eager / Lazy MCP Schema** 的字符数与估算 Token 数。
  - 自动检测多目录重复注册的 **重复 Skill** 以及冗长的 **`description`（>120 tok）**。
- **真实会话日志分析（Session Profiler）**
  - 流式解析本地 JSONL 会话日志，统计未缓存输入、缓存命中读取、输出 Token、缓存命中率、**缓存过期重新计费事件** 以及输出膨胀的工具调用。
  - 提取各会话 **首轮（冷启动）实测 `input_tokens`**，统计中位数、平均值、最小值、最大值及每日冷启动趋势。
- **安全预设切换与 Before/After 对比**
  - 通过 `~/.config/mierutok/presets.toml` 管理可编辑预设（`minimal` / `dev` / `web` / `full`）。
  - 支持 `--dry-run` 预演差异、应用前自动备份（`backup-initial` ＋ 时间戳备份）、MCP 无损暂存（`mcp-stash.json`）以及一键还原。
  - 保存命名快照并生成 Before/After 差异报告（终端、GUI、独立 HTML），同时展示固定成本估算差异与按快照时间分界的 **首轮实测 Token 前后对比**。
- **隐私优先・默认路径脱敏**
  - 所有配置与日志分析均在本地完成，绝不上传任何本地文件或日志内容（仅在检查更新时访问 GitHub Releases API，且可在底部状态栏随时开关自动检查）。
  - 默认将本地路径中的用户名脱敏为 `~` / `<user>`，方便安全地分享截图与 HTML 报告。

## 界面截图

| 概览（深色主题） | 固定成本审计（Eager/Lazy・重复检测） |
|---|---|
| ![概览](docs/screenshots/overview-ja.png) | ![固定成本审计](docs/screenshots/audit-ja.png) |

| 会话分析（缓存命中率・工具膨胀） | 预设与对比（Dry-Run・Before/After） |
|---|---|
| ![会话分析](docs/screenshots/profiler-ja.png) | ![预设与对比](docs/screenshots/presets-compare-ja.png) |

## 下载与使用

前往 [GitHub Releases（最新版本）](https://github.com/dekunocode/MieruTok/releases/latest) 下载 `MieruTok-v0.2.0-windows-x64.zip` 并解压到任意文件夹。

- **桌面应用**: 双击运行 `mierutok-gui.exe`，启动后自动异步扫描本地配置与近期会话日志。
- **命令行**: 直接运行 `mierutok.exe` 或将其目录加入 `PATH`。
- **应用内更新检查**: 可在桌面应用底部状态栏点击手动检查更新，或切换每日一次的自动更新检查开关；发现新版本时会显示横幅并提供官方 GitHub Releases 下载入口。

## CLI 常用命令

```powershell
# 一屏摘要（固定成本 TOP5 + 近 14 天日志分析 + 瘦身建议）
mierutok

# 固定成本审计（Rules / Skills / Plugins / Eager & Lazy MCP）
mierutok audit

# 真实会话日志分析（近 14 天；--days 0 表示全部时间）
mierutok profile --days 14

# 综合诊断并导出独立 HTML 报告
mierutok report --days 14 --out ./mierutok-report.html --open

# 英文输出 / JSON 输出 / 关闭路径脱敏
mierutok --lang en
mierutok report --days 14 --json
mierutok audit --no-redact

# 快照与 Before/After 对比
mierutok snapshot --name before
mierutok snapshot --name after
mierutok compare before after --out ./mierutok-diff.html --open

# 安全预设切换（Antigravity）
mierutok preset init
mierutok preset list
mierutok preset show dev
mierutok preset apply minimal --dry-run
mierutok preset apply dev
mierutok preset restore
```

## 从源码构建

环境要求：Windows 10/11 (x64)、Rust 工具链 (edition 2024)、Visual Studio Build Tools (MSVC)。

```powershell
cargo test
cargo clippy --all-targets -- -D warnings
cargo build --release
# 构建产物:
#   target/release/mierutok.exe      — CLI
#   target/release/mierutok-gui.exe  — GPUI 桌面应用
```

## 许可证

[MIT License](LICENSE) — Copyright (c) 2026 dekunocode
