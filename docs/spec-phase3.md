# TokenLens Phase 3 SPEC（診断強化 ＋ Rust / GPUI デスクトップアプリ化）

## 1. 目的・対象ユーザー
- `TokenLens` の共通コア（`src/core/`）へ実運用ドッグフーディングで見つかった 3 つの診断強化を組み込み、既存の自作 Windows アプリ群と同じ **Rust + GPUI 0.3.0 ネイティブ GUI（`tokenlens-gui.exe`）** を提供する。
- CLI（自動化・スクリプト向け `tokenlens.exe`）と GUI（視覚分析・ワンクリック切替・Before/After 比較向け `tokenlens-gui.exe`）の 2 バイナリを単一リポジトリ・共通コアで提供する。

## 2. Phase 3 スコープ（やること）
### A. `src/core/` 診断エンジン強化（CLI / HTML / GUI 共通）
1. **退避済み MCP キャッシュ除外修正**: `mcp_config.json` に存在しない／`mcp-stash.json` に退避済みのサーバーを `agy-sessions/*/mcp/` の残存キャッシュから除外し、`--dry-run` 予測と適用後 `audit` を 100% 一致させる。
2. **重複スキル自動検出**: 同一スキル名が複数ソース（例：`~/.gemini/config/skills/` と `plugins/*/skills/`）に二重登録されている場合に自動検出し、処方箋として提示。
3. **長いスキル `description` 警告**: `SKILL.md` の frontmatter `description` が閾値（推定 120 tok 超）のスキルを検出し、「本文無変更のまま 1 行短縮で約 70% 削減可能」と具体的に提示。

### B. Rust + GPUI 0.3.0 デスクトップアプリ（`tokenlens-gui`）
- **4 タブ構成ダッシュボード**:
  1. **Overview**: KPI カード（確定固定費・Lazy ポテンシャル・直近14日キャッシュヒット率・キャッシュ失効再課金）、エージェント別／カテゴリ別横棒グラフ、ダイエット処方箋 TOP リスト、非同期再スキャンボタン。
  2. **Context Audit**: 検索＋エージェント／カテゴリフィルタ付き一覧（Eager/Lazy 区分、重複スキル・長文 `description` バッジ表示）。
  3. **Session Profiler**: 期間切替（7 / 14 / 30 日）、日別キャッシュ効率チャート、モデル別集計、ワーストセッション＆キャッシュ失効イベント一覧。
  4. **Presets & Compare**: `minimal` / `dev` / `web` / `full` の 1 クリック `--dry-run` プレビュー → 確認モーダル付き `Apply` → バックアップ選択 `Restore`、スナップショット保存＆2 点選択 **Before/After 差分ビュー**、自己完結 HTML エクスポート＆ブラウザ表示。
- **UX・品質**: 日本語/英語切替、ダーク/ライト切替、非同期ロード（UI フリーズゼロ）、`gpui-windows-dev` 準拠（`RefCell` 再入防止、`.occlude()` モーダル、`build.rs` + `.rc` UTF-8 バージョン情報埋め込み）。

## 3. Non-Goals（今回やらないこと）
- GUI からの `SKILL.md` や Rules ファイル本体の自動編集・自動削除（処方箋と対象パス表示のみとし、誤改変リスクをゼロに保つ）。
- 外部通信・テレメトリ送信・オンライン自動更新機能。

## 4. UI / UX・主要フロー
- 起動直後にバックグラウンドでローカル設定・直近 14 日ログを高速スキャン（~200ms）し、Overview タブを即表示。
- Presets タブでは必ず先に Dry-Run 差分と推定削減トークンを表示し、確認ダイアログ経由でのみ適用する（初回 `backup-initial` 自動作成＋1 クリック復元）。

## 5. 技術方針・制約
- 既存 `Program/TokenLens` の `Cargo.toml` に `gpui = "0.3.0"` / `gpui_platform` 等の依存と `[[bin]] name = "tokenlens-gui"`（Windows サブシステム）を追加（既存 CLI `tokenlens` はそのまま維持）。参考構成は `Program/SlimRec`・`Program/BoardDesk` 等の既存 GPUI 0.3.0 アプリおよび `gpui-windows-dev` スキルに従う。
- 実ユーザー名・ローカル固有パス・秘密情報はコード・テスト・スクショ・README に一切含めない（GUI 画面も既定でパス匿名化 ON、切替可）。

## 6. 完了条件（Acceptance Criteria）
- `cargo test` 全合格（退避済み MCP 除外・重複スキル検出・長文 `description` 警告テスト＋既存テスト）。
- `cargo clippy --all-targets -- -D warnings` 警告ゼロ、`cargo build --release` で `tokenlens.exe` / `tokenlens-gui.exe` 両方成功。
- **`windows-app-qa` 実機検証**: `FileVersionInfo` UTF-8 文字化けゼロ確認、`tokenlens-gui.exe` を実機起動して全 4 タブ表示・Dry-Run プレビュー・Before/After 比較描画（`before-dev` vs `after-env-slim`）を Cua (`cua-driver`) で操作・スクショ目視確認（本番設定は変更しない）。
- `ponytail-review` 観点でセルフレビュー、`docs/spec-phase3.md`・`README.md` 更新のうえローカル `main` にコミット完了（`git push` は行わない）。
