# MieruTok

**日本語** | [English](README.en.md) | [简体中文](README.zh-CN.md)

**AI コーディングエージェントの「見えないトークン固定費」を、ローカルだけでレントゲン可視化。**  
**Antigravity / Orca**・**Codex**・**Claude Code** に対応した、完全ローカル動作のトークン＆固定費診断 CLI（`mierutok`）＋ Rust / GPUI ネイティブデスクトップアプリ（`mierutok-gui`）です。

![Platform](https://img.shields.io/badge/Platform-Windows%2010%2F11%20(x64)-0078D4?style=flat-square)
![Stack](https://img.shields.io/badge/Stack-Rust%20%2B%20GPUI%200.3.0-orange?style=flat-square)
![Version](https://img.shields.io/badge/Version-v0.2.0-2ea44f?style=flat-square)
![License](https://img.shields.io/badge/License-MIT-blue?style=flat-square)

---

![MieruTok 概要画面（ダークテーマ・日本語 UI）](docs/screenshots/overview-ja.png)

## 主な特徴

- **2 バイナリ・共通コア（`mierutok` CLI ＋ `mierutok-gui` デスクトップアプリ）**
  - `mierutok.exe`: ターミナル要約・JSON・自己完結 HTML レポート出力・スナップショット比較・安全なプリセット切替に対応した高速 CLI。
  - `mierutok-gui.exe`: **Rust + GPUI 0.3.0** 製ネイティブ GUI。4 タブ（**概要** / **固定費監査** / **セッション分析** / **プリセット・比較**）、日本語／英語切替、ダーク／ライトテーマ、非同期スキャン、HTML 書き出しに対応。
- **毎ターン固定費のレントゲン診断（Context Audit）**
  - Rules（`GEMINI.md` / `AGENTS.md` / `CLAUDE.md`）、Skills（`SKILL.md`）、Plugins、および **Eager / Lazy MCP スキーマ** の文字数と推定トークン数をエージェント別・カテゴリ別に可視化。
  - **重複スキル検出**（`~/.gemini/config/skills/` とプラグイン配下の二重登録）や **長文 `description`（>120 tok）** を自動警告。
- **実測セッションログ解析（Session Profiler）**
  - ローカルの JSONL セッションログをストリーミング解析し、新規入力（非キャッシュ）・キャッシュ読込・出力トークン・キャッシュヒット率・**キャッシュ失効による再課金イベント**・出力が肥大化しているツールを集計。
  - 各セッションの **初回ターン（コールドスタート）実測 `input_tokens`** を抽出し、中央値・平均・最小・最大・日別推移を可視化。
- **安全なプロファイル切替 ＆ Before/After 比較**
  - `~/.config/mierutok/presets.toml` による編集可能プリセット（`minimal` / `dev` / `web` / `full`）。
  - `--dry-run` での事前差分プレビュー、適用前の自動バックアップ（`backup-initial`＋タイムスタンプ付き）、`mcp-stash.json` への可逆退避、1 クリック／1 コマンド復元に対応。
  - スナップショット保存と Before/After 比較（ターミナル・GUI・自己完結 HTML）で、固定費見積り差分に加えて **スナップショット作成時刻を境界にした初回ターン実測の Before/After 増減（中央値・平均・最小・%）** を自動検証。
- **プライバシー最優先 ＆ 匿名化 ON が既定**
  - すべての設定・ログ解析はローカル完結で、設定ファイルやログ内容を外部へ送信しません（更新確認時のみ GitHub Releases API へ接続。自動確認は画面下部からいつでも ON/OFF 可能）。
  - パス中のユーザー名は既定で `~` や `<user>` に自動短縮（匿名化）され、スクショや HTML レポートを安全に共有できます。

## スクリーンショット

| 概要（ダーク・日本語） | 固定費監査（Eager/Lazy・重複検出） |
|---|---|
| ![概要画面](docs/screenshots/overview-ja.png) | ![固定費監査画面](docs/screenshots/audit-ja.png) |

| セッション分析（キャッシュ率・ツール肥大） | プリセット・比較（Dry-Run・Before/After） |
|---|---|
| ![セッション分析画面](docs/screenshots/profiler-ja.png) | ![プリセット・比較画面](docs/screenshots/presets-compare-ja.png) |

| ライトテーマ（English UI） |
|---|
| ![ライトテーマ英語 UI](docs/screenshots/overview-light-en.png) |

## ダウンロードと使い方

[GitHub Releases（最新版）](https://github.com/dekunocode/MieruTok/releases/latest) から `MieruTok-v0.2.0-windows-x64.zip` をダウンロードし、任意のフォルダへ展開してください。

- **デスクトップアプリ**: `mierutok-gui.exe` をダブルクリックして起動します（起動時に自動でローカル設定とログを非同期スキャンします）。
- **CLI**: `mierutok.exe` を PATH の通ったフォルダに置くか、展開先から実行します。
- **アプリ内更新チェック**: GUI 下部のステータスバーから「更新を確認」で手動チェック、および「自動更新: ON/OFF」（既定 ON・1 日 1 回）を切り替えられます。新版がある場合は通知バナーから公式 GitHub Releases ページを開けます。

## CLI コマンド一覧

```powershell
# 1 画面サマリー（固定費 TOP5 + 直近 14 日プロファイル + 削減処方箋）
mierutok

# 固定費レントゲン監査（Rules / Skills / Plugins / Eager & Lazy MCP）
mierutok audit

# 実測セッションログ解析（直近 14 日 / --days 0 で全期間）
mierutok profile --days 14

# 統合診断 + 自己完結 HTML レポート出力（既定ブラウザで開く）
mierutok report --days 14 --out ./mierutok-report.html --open

# 英語出力 / JSON 出力 / 匿名化オフ
mierutok --lang en
mierutok report --days 14 --json
mierutok audit --no-redact

# スナップショット保存 & Before/After 比較
mierutok snapshot --name before
mierutok snapshot --name after
mierutok compare before after --out ./mierutok-diff.html --open

# 安全なプリセット切替（Antigravity 向け）
mierutok preset init
mierutok preset list
mierutok preset show dev
mierutok preset apply minimal --dry-run
mierutok preset apply dev
mierutok preset restore
```

### 主なグローバルオプション

| オプション | 説明 |
|---|---|
| `--lang <ja\|en>` | 出力言語（既定: `ja`） |
| `--json` | 構造化 JSON を出力 |
| `--no-redact` | パスのユーザー名匿名化（`~` / `<user>`）を無効化 |
| `--state-dir <DIR>` | 状態保存先ディレクトリを上書き（既定: `~/.config/mierutok`） |
| `--gemini-dir` / `--agents-dir` / `--orca-sessions-dir` / `--codex-dir` / `--claude-dir` | 各エージェントの読取対象ディレクトリを個別に上書き |

## 対応する読み取り対象

- **Antigravity / Orca**: `~/.gemini/GEMINI.md`, `~/.gemini/config/`（rules, skills, plugins, `config.json`, `mcp_config.json`）, `~/.agents/skills/`, `~/.gemini/antigravity/brain/*/.system_generated/logs/transcript.jsonl`, `%APPDATA%/orca/agy-sessions/*/brain/*/.system_generated/logs/transcript.jsonl`
- **Codex**: `~/.codex/AGENTS.md`, `~/.codex/skills/`, `~/.codex/config.toml`, `~/.codex/sessions/**/*.jsonl`
- **Claude Code**: `~/.claude/CLAUDE.md`, `~/.claude/rules/`, `~/.claude/skills/`, `~/.claude/settings.json`, `~/.claude/projects/**/*.jsonl`

## ソースからビルド

必要環境: Windows 10/11 (x64)、Rust toolchain (edition 2024)、Visual Studio Build Tools (MSVC)。

```powershell
cargo test
cargo clippy --all-targets -- -D warnings
cargo build --release
# 生成物:
#   target/release/mierutok.exe      — CLI
#   target/release/mierutok-gui.exe  — GPUI デスクトップアプリ
```

## ライセンス

[MIT License](LICENSE) — Copyright (c) 2026 dekunocode
