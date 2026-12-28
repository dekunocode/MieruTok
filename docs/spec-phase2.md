# TokenLens Phase 2 SPEC（計測精度 UP ＋ 安全なプロファイル切替 CLI）

## 1. 目的・対象ユーザー
- `TokenLens` MVP を実用的な「計測→改善→効果検証」ループへ進化させる。
- MCP の **Eager / Lazy 区分** により実態に即した固定費を算出し、**自動バックアップ＆即復元つきのプロファイル切替 CLI** と **Before/After 比較（`snapshot` / `compare`）** を実装する。

## 2. Phase 2 スコープ（やること）
- **① 計測精度 UP（MCP Eager / Lazy 区分＋改善案の具体化）**
  - MCP 定義を **Eager（毎ターン全スキーマ注入）** と **Lazy（ツール名一覧のみ常駐・呼び出し時ロード）** に区分して集計。
  - `audit` / `report` で「毎ターン確定固定費（Eager＋Rules＋Skill カタログ）」と「Lazy 展開ポテンシャル」を分離表示。
  - 実測ログのツール/スキル利用履歴と突き合わせ、未使用プラグイン・重い Rules・キャッシュ失効に対する **推定削減トークン付きの改善案** を算出。
- **② スナップショット＆Before/After 効果比較**
  - `tokenlens snapshot [--name <label>]`: 現在の `audit` + `profile` 指標を状態ディレクトリ（既定 `~/.config/tokenlens/snapshots/`、`--state-dir` 上書き可）へ保存。
  - `tokenlens compare <before> <after> [--out <diff.html>] [--json]`: 固定費の増減内訳・キャッシュヒット率・新規入力トークン・キャッシュ失効件数の Before/After 差分をターミナル／HTML／JSON 出力。
- **③ 安全なプロファイル切替 CLI（`tokenlens preset ...`）**
  - サブコマンド: `preset init` / `preset list` / `preset show <name>` / `preset apply <name> [--dry-run] [--yes]` / `preset restore [backup_name]`
  - **切替対象**:
    - Antigravity プラグイン ON/OFF: `~/.gemini/config/config.json` の `plugins.<name>.enabled`（`installProvenance` 等の既存フィールドは完全保持）。
    - MCP サーバー ON/OFF: `~/.gemini/config/mcp_config.json` の `mcpServers`（OFF にしたサーバー定義は状態ディレクトリの `mcp-stash.json` へ完全退避し、復元時に元通り戻す）。
  - **プリセット 4 種（`presets.toml` でカスタム編集可能）**:
    - `minimal`（常用最小: `fastsh`・`local-fast-ops`・`no-custom-agents-guard`・`quota-saver` 等のみ ON）
    - `dev`（通常開発: `minimal` ＋開発補助）
    - `web`（Web・ブログ・ブラウザ調査: `dev` ＋ `chrome-devtools-plugin` / `chrome-profile` / `cloudflare` 等）
    - `full`（全プラグイン・全退避 MCP を ON）
  - **安全ガード**:
    - 初回適用前に現在構成を `backup-initial` として自動保存＋毎回の `apply` 前にタイムスタンプ付きバックアップ作成。
    - `--dry-run` で変更内容・差分・推定削減トークンを事前プレビュー。書き換えは一時ファイル経由の atomic write。

## 3. Non-Goals（今回やらないこと）
- `~/.agents/skills` 配下のファイル移動・削除や Rules 本文の自動書き換え。
- GPUI デスクトップアプリ化（Phase 3 候補）。
- **Phase 2 実装タスク中での本番 `~/.gemini/config/` の実書き換え**（テストはすべてモック環境で行い、本番環境は `--dry-run` のみ。実適用と Before/After 実測はオーナー承認後の次ステップで実施）。

## 4. UI / UX・主要フロー
- `tokenlens report` の HTML・ターミナル出力に Eager/Lazy 区分と「おすすめプリセット切替案（例：`tokenlens preset apply dev --dry-run`）」を表示。
- `tokenlens compare before after` で見直し前後の削減効果を 1 画面および自己完結 HTML で可視化。

## 5. 技術方針・制約
- 既存 `src/core/` に `snapshot.rs`・`compare.rs`・`preset.rs` を追加し、CLI 層と分離（将来の GPUI 化でそのまま呼び出せる設計）。
- `toml` クレート等の最小限の依存追加のみ許可。設定 JSON の編集は未知フィールドを落とさない `serde_json::Value` ベースの非破壊パッチとする。
- 実環境の個人パス・ユーザー名・認証情報はコード・テスト・README に一切含めない。

## 6. 完了条件（Acceptance Criteria）
- `cargo test` 全合格（MCP Eager/Lazy 区分、`snapshot`/`compare`、モック `config.json`・`mcp_config.json` での `apply --dry-run` → `apply` → `restore` 完全一致ラウンドトリップテスト含む）。
- `cargo clippy --all-targets -- -D warnings` 警告ゼロ、`cargo build --release` 成功。
- 本番環境（読み取り専用）で `audit` / `report` / `preset apply minimal --dry-run` / `preset apply dev --dry-run` を実行し、正確な固定費と具体的な削減見込レポートを出力確認（本番設定ファイル未変更を確認）。
- `docs/spec-phase2.md` と `README.md` を更新し、ローカル `main` にコミット完了（`git push` は行わない）。
