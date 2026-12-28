# TokenLens SPEC

## 1. 目的・対象ユーザー
- AI コーディングエージェント（Antigravity / Orca・Codex・Claude Code）利用者が、**毎ターンの固定費（スキル・プラグイン・Rules・MCP）** と **実測ログのトークン消費・キャッシュ失効・ツール出力肥大** をローカル完結で計測・診断するための OSS Rust CLI ツール。
- 推測ではなく実測に基づき「どこを削れば一番効くか」を具体的な処方箋として提示する。GitHub 公開前提（完全オフライン・単一実行ファイル・匿名化対応）。

## 2. MVP スコープ（やること）
- **完全読み取り専用**（設定ファイル・ログは一切書き換えない）。
- **対象エージェント（自動検出＋パス上書き可）**:
  - **Antigravity（Orca 含む）**: `~/.gemini/config/`・`~/.agents/skills/`・`~/.gemini/antigravity/brain/*/.system_generated/logs/transcript.jsonl`・`%APPDATA%/orca/agy-sessions/*/brain/*/.system_generated/logs/transcript.jsonl`・MCP スキーマ
  - **Codex**: `~/.codex/`（`config.toml`, `AGENTS.md`, `skills/`）・`~/.codex/sessions/**/*.jsonl`
  - **Claude Code**: `~/.claude/`（`settings.json`, `rules/`, `skills/`, `plugins/`）・`~/.claude/projects/**/*.jsonl`
- **サブコマンド**:
  - `tokenlens audit`: 固定費レントゲン。エージェント別・プラグイン別・スキル別・Rules 別・MCP 別の文字数と推定トークン数をランキング表示。
  - `tokenlens profile [--days 14]`: 実測ログ解析。日別・モデル別・セッション別の新規入力（uncached）／キャッシュ読込／出力トークン、キャッシュヒット率、キャッシュ失効イベント（アイドル後の `cache_read=0` 再課金）、ツール種別ごとの呼び出し回数・出力サイズ肥大を集計。
  - `tokenlens report [--days 14] [--out <path>] [--open] [--json]`: `audit` + `profile` を統合し、**ダイエット処方箋（未使用スキル/プラグイン検出・重い Rules・キャッシュ失効ワースト・出力肥大ツール）** を含むターミナル要約と自己完結 HTML レポートを出力。
- **プライバシー保護（公開・共有前提）**:
  - 既定でパス内のユーザー名を匿名化（`--no-redact` で生パス表示可）。プロンプト本文・会話内容・認証情報はレポートに一切出力しない。

## 3. Non-Goals（今回やらないこと）
- プラグイン・スキル・設定ファイルの自動変更やプロファイル自動切替（Phase 2 候補）。
- デスクトップ GUI（GPUI）化（Phase 2 で載せやすいようコア解析モジュールと CLI/HTML 出力を分離するのみ）。
- 外部通信・テレメトリ送信・外部 CDN 依存・厳密な課金請求額の再現。

## 4. UI / UX・主要フロー
- 引数なしの `tokenlens` 実行で `report` 相当の簡潔な 1 画面ターミナル要約を表示（固定費 TOP5・直近期間のトークン内訳とキャッシュ率・削減処方箋 TOP5）。
- HTML レポートは外部依存ゼロ（インライン CSS＋インライン SVG グラフ）の単一ファイルで、ダーク/ライト自動対応。サマリーカード・固定費内訳バー・日別キャッシュ効率グラフ・処方箋リスト・セッション別ワースト表を備える。
- `--lang ja|en`（既定 `ja`）と `--json`（他ツール連携用）をサポート。

## 5. 技術方針・制約
- Rust（単一 exe・依存最小化：`clap`, `serde`, `serde_json`, `walkdir`, `chrono` 等。外部プロセス・ランタイム不要）。
- 構成は `src/core/`（スキャナ・パーサ・集計・処方箋エンジン）、`src/render/`（ターミナル・JSON・自己完結 HTML）、`src/main.rs` とし、将来の GPUI 化にそのまま再利用可能にする。
- 固定費のトークン推定はオフライン文字種重み計算（ASCII/日本語混在対応）、実測ログはログ記録の実トークン値をそのまま使用。
- 破損 JSONL 行や未知スキーマはパニックせず安全にスキップし、警告件数として記録する。250+ セッションを 2 秒以内で走査できるストリーミング実装。
- リポジトリ配置：`<workspace>/TokenLens`（直下に本 `SPEC.md` を配置し、ローカル Git 初期化）。

## 6. 完了条件（Acceptance Criteria）
- `cargo test` 全合格（Antigravity / Codex / Claude Code のモック設定＆ログ解析、キャッシュ失効検出、匿名化、破損行耐性のテストを含む）。
- `cargo clippy -- -D warnings` 警告ゼロ、`cargo build --release` 成功。
- 実機環境（ローカルの実設定＆実ログ）に対して `audit` / `profile` / `report --out ...` を実行し、高速完走と HTML レポートの正常出力・表示を確認。
- ローカルコミット完了＋`ponytail-review` 相当のセルフレビュー実施（GitHub リポジトリ作成・`git push` はオーナー承認後）。
