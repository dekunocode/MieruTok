# MieruTok

**日本語** | [English](README.en.md) | [简体中文](README.zh-CN.md)

**AI コーディングエージェントの「見えないトークン固定費」を、ローカルだけでレントゲン可視化。**  
**Antigravity / Orca**・**Codex**・**Claude Code** に対応した、完全ローカル動作のトークン＆固定費診断 CLI（`mierutok`）＋ Rust / GPUI ネイティブデスクトップアプリ（`mierutok-gui`）です。

![Platform](https://img.shields.io/badge/Platform-Windows%2010%2F11%20(x64)-0078D4?style=flat-square)
![Stack](https://img.shields.io/badge/Stack-Rust%20%2B%20GPUI%200.3.0-orange?style=flat-square)
![Version](https://img.shields.io/badge/Version-v0.3.0-2ea44f?style=flat-square)
![License](https://img.shields.io/badge/License-MIT-blue?style=flat-square)

---

![MieruTok 概要画面（ダークテーマ・日本語 UI）](docs/screenshots/overview-ja.png)

## 主な特徴

- **2 バイナリ・共通コア（`mierutok` CLI ＋ `mierutok-gui` デスクトップアプリ）**
  - `mierutok.exe`: ターミナル要約・JSON・自己完結 HTML レポート出力・スナップショット比較・安全なプリセット切替に対応した高速 CLI。
  - `mierutok-gui.exe`: **Rust + GPUI 0.3.0** 製ネイティブ GUI。5 タブ（**概要** / **固定費監査** / **ダイエット試算** / **セッション分析** / **プリセット・比較**）、日本語／英語切替、ダーク／ライトテーマ、**2 段階ストリーミングスキャン**（固定費監査を先行表示→ログ解析をバックグラウンド追従）、**日本語 IME 対応検索 & `Ctrl+K` コマンドパレット**、初回 **3 秒ガイド（オンボーディング）**、設定ファイルの外部変更を検知する **自動再スキャン提案バナー** に対応。
- **固定費レントゲン・ヘルスバー ＆ 診断カード出力（Overview）**
  - 200k コンテキスト枠の占有率・健全度グレード（S〜D）・カテゴリ構成比（Rules / Skills / Eager MCP / Lazy カタログ）・今すぐ削れる推定余地と月間固定費コスト目安を一目で把握。
  - 処方箋リストから対象の Audit 絞り込み・ダイエット試算・プリセット切替へワンクリック直結。
  - 匿名化設定に連動した **レントゲン診断カード（PNG 保存 / Markdown コピー）** で、SNS やブログ・チーム共有用のサマリーを即座に作成可能。
- **毎ターン固定費のレントゲン監査（Context Audit）**
  - Rules（`GEMINI.md` / `AGENTS.md` / `CLAUDE.md`）、Skills（`SKILL.md`）、Plugins、および **Eager / Lazy MCP スキーマ** の文字数と推定トークン数をエージェント別・カテゴリ別に可視化。
  - **重複スキル検出**（複数ルートへの二重登録）や **長文 `description`（>120 tok）** を自動警告。
  - **列ヘッダークリックでのソート**・大量項目でも軽快な **仮想化リスト表示**・**行クリック詳細展開＆対象ファイル即開き** に対応。
- **インタラクティブ・ダイエットシミュレーター ＆ 1 クリック Undo（Diet Simulator）**
  - プラグイン・MCP・重複／長文スキルをチェックボックスで仮 ON/OFF し、毎ターン削減トークン・健全度グレード・月間コスト目安の変化をリアルタイム試算。
  - 試算結果をそのままカスタムプリセット保存、または自動バックアップ＋**1 クリック Undo** 付きで即適用可能。
- **実測セッションログ解析（Session Profiler）**
  - ローカルの JSONL セッションログをストリーミング解析し、新規入力（非キャッシュ）・キャッシュ読込・出力トークン・キャッシュヒット率・**キャッシュ失効による再課金イベント**・出力が肥大化しているツールを集計。
  - 期間切替（7日 / 14日 / 30日 / **全期間 All**）、各セッションの **初回ターン（コールドスタート）実測 `input_tokens`** の日別推移チャートに **固定費ベースライン基準線**・**スナップショット境界線**・バー **ホバー詳細** を表示。
- **安全なプリセット切替 ＆ 現在値ライブ比較（Presets & Compare）**
  - `~/.config/mierutok/presets.toml` による編集可能プリセット（`minimal` / `dev` / `web` / `full`＋カスタム）。
  - `--dry-run` での事前差分プレビュー、適用前の自動バックアップ（`backup-initial`＋タイムスタンプ付き）、`mcp-stash.json` への可逆退避、**1 クリック Undo**／復元に対応。
  - 任意スナップショット同士の比較に加え、スナップショットと **現在のライブ状態（● 現在 Live）** を即座に比較でき、固定費見積り差分と **初回ターン実測の Before/After 増減（中央値・平均・最小・%）** を自動検証。
- **プライバシー最優先 ＆ 匿名化 ON が既定**
  - すべての設定・ログ解析はローカル完結で、設定ファイルやログ内容を外部へ送信しません（更新確認時のみ GitHub Releases API へ接続。自動確認は画面下部からいつでも ON/OFF 可能）。
  - パス中のユーザー名は既定で `~` や `<user>` に自動短縮（匿名化）され、スクショ・診断カード PNG/MD・HTML レポートを安全に共有できます。

## スクリーンショット

| 概要（固定費レントゲン・ヘルスバー） | 固定費監査（行展開・列ソート・仮想化） |
|---|---|
| ![概要画面](docs/screenshots/overview-ja.png) | ![固定費監査画面](docs/screenshots/audit-ja.png) |

| ダイエット試算（リアルタイム仮 ON/OFF・Undo） | セッション分析（基準線・スナップショット境界・All） |
|---|---|
| ![ダイエット試算画面](docs/screenshots/diet-simulator-ja.png) | ![セッション分析画面](docs/screenshots/profiler-ja.png) |

| プリセット・比較（Dry-Run・現在値ライブ比較） | ライトテーマ（English UI） |
|---|---|
| ![プリセット・比較画面](docs/screenshots/presets-compare-ja.png) | ![ライトテーマ英語 UI](docs/screenshots/overview-light-en.png) |

## ダウンロードと使い方

[GitHub Releases（最新版）](https://github.com/dekunocode/MieruTok/releases/latest) から `MieruTok-v0.3.0-windows-x64.zip` をダウンロードし、任意のフォルダへ展開してください。

- **デスクトップアプリ**: `mierutok-gui.exe` をダブルクリックして起動します（起動時に自動で 2 段階ストリーミングスキャンを実行します）。
- **主なショートカット**: `Ctrl+K` コマンドパレット / `Ctrl+1..5` タブ切替 / `Ctrl+F` 検索フォーカス / `Ctrl+R` 再スキャン / `Esc` オーバーレイ閉じる。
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
