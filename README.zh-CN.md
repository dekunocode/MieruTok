# MieruTok

[日本語](README.md) | [English](README.en.md) | **简体中文**

**纯本地透视 AI 编程代理的“隐形每轮 Token 固定成本”。**  
支持 **Antigravity / Orca**、**Codex**、**Claude Code** 的纯本地 Token 与固定成本诊断命令行工具（`mierutok`）＋ **Rust + GPUI 原生桌面应用（`mierutok-gui`）**。

![Platform](https://img.shields.io/badge/Platform-Windows%2010%2F11%20(x64)-0078D4?style=flat-square)
![Stack](https://img.shields.io/badge/Stack-Rust%20%2B%20GPUI%200.3.0-orange?style=flat-square)
![Version](https://img.shields.io/badge/Version-v0.3.0-2ea44f?style=flat-square)
![License](https://img.shields.io/badge/License-MIT-blue?style=flat-square)

---

![MieruTok 概览界面](docs/screenshots/overview-ja.png)

## 核心特性

- **双二进制・共享核心（`mierutok` CLI ＋ `mierutok-gui` 桌面应用）**
  - `mierutok.exe`: 支持终端摘要、JSON 输出、独立 HTML 报告、快照对比与安全预设切换的高速 CLI。
  - `mierutok-gui.exe`: 基于 **Rust + GPUI 0.3.0** 的 Windows 原生桌面应用，包含 5 个标签页（**概览** / **固定成本审计** / **瘦身模拟器** / **会话分析** / **预设与对比**）、日英双语切换、深浅色主题、**两阶段流式扫描**（先秒开固定成本审计、后台跟进会话日志解析）、**支持中文/日文 IME 的搜索与 `Ctrl+K` 命令面板**、首次启动 **3 秒引导** 以及配置文件外部变更自动检测横幅。
- **固定成本透视健康条与诊断卡片导出（Overview）**
  - 一屏直观展示 200k 上下文占用率、健康等级（S–D）、分类占比（Rules / Skills / Eager MCP / Lazy 目录）、立即可节省空间及月度固定成本估算。
  - 瘦身处方一键跳转至对应审计项、瘦身模拟器或预设切换；支持与脱敏开关同步的 **X-Ray 诊断卡片导出（PNG 图片 / Markdown 复制）**。
- **每轮固定成本审计（Context Audit）**
  - 按代理与分类统计 Rules（`GEMINI.md` / `AGENTS.md` / `CLAUDE.md`）、Skills（`SKILL.md`）、Plugins 及 **Eager / Lazy MCP Schema** 的字符数与估算 Token 数。
  - 自动检测多目录重复注册的 **重复 Skill** 以及冗长的 **`description`（>120 tok）**；支持 **表头列排序**、**虚拟化列表流畅滚动** 以及 **点击展开详情并直接打开源文件**。
- **交互式瘦身模拟器与一键撤销（Diet Simulator）**
  - 通过勾选框对插件、MCP、重复/冗长 Skill 进行模拟开关，实时预览每轮节省 Token、健康等级与月度成本变化。
  - 可将试算配置保存为自定义预设，或附带自动备份与 **一键 Undo** 直接应用。
- **真实会话日志分析（Session Profiler）**
  - 流式解析本地 JSONL 会话日志，统计未缓存输入、缓存命中读取、输出 Token、缓存命中率、**缓存过期重新计费事件** 以及输出膨胀的工具调用。
  - 支持 **7 天 / 14 天 / 30 天 / 全部时间（All）** 范围，并在 **首轮（冷启动）实测 `input_tokens`** 每日趋势图中叠加 **固定成本基准线**、**快照时间分界线** 与 **柱状图悬停详情**。
- **安全预设切换与实时状态对比（Presets & Compare）**
  - 通过 `~/.config/mierutok/presets.toml` 管理可编辑预设（`minimal` / `dev` / `web` / `full` 及自定义预设）。
  - 支持 `--dry-run` 预演差异、应用前自动备份（`backup-initial` ＋ 时间戳备份）、MCP 无损暂存（`mcp-stash.json`）以及 **一键 Undo** / 还原。
  - 除任意两个历史快照对比外，还支持将快照与 **当前实时状态（Live）** 即时对比，同时展示固定成本估算差异与 **首轮实测 Token 前后变化**。
- **隐私优先・默认路径脱敏**
  - 所有配置与日志分析均在本地完成，绝不上传任何本地文件或日志内容（仅在检查更新时访问 GitHub Releases API，且可在底部状态栏随时开关自动检查）。
  - 默认将本地路径中的用户名脱敏为 `~` / `<user>`，方便安全地分享截图、诊断卡片 PNG/MD 与 HTML 报告。

## 界面截图

| 概览（固定成本健康条） | 固定成本审计（行展开・列排序・虚拟化） |
|---|---|
| ![概览](docs/screenshots/overview-ja.png) | ![固定成本审计](docs/screenshots/audit-ja.png) |

| 瘦身模拟器（实时试算・一键 Undo） | 会话分析（基准线・快照分界・All） |
|---|---|
| ![瘦身模拟器](docs/screenshots/diet-simulator-ja.png) | ![会话分析](docs/screenshots/profiler-ja.png) |

| 预设与对比（Dry-Run・实时对比） | 浅色主题（English UI） |
|---|---|
| ![预设与对比](docs/screenshots/presets-compare-ja.png) | ![浅色主题 English UI](docs/screenshots/overview-light-en.png) |

## 下载与使用

前往 [GitHub Releases（最新版本）](https://github.com/dekunocode/MieruTok/releases/latest) 下载 `MieruTok-v0.3.0-windows-x64.zip` 并解压到任意文件夹。

- **桌面应用**: 双击运行 `mierutok-gui.exe`，启动后自动执行两阶段流式扫描。
- **常用快捷键**: `Ctrl+K` 命令面板 · `Ctrl+1..5` 切换标签页 · `Ctrl+F` 聚焦搜索 · `Ctrl+R` 重新扫描 · `Esc` 关闭浮层。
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
