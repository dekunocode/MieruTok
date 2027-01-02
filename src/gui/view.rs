use crate::gui::search_input::{SearchInput, SearchInputEvent};
use crate::gui::tabs;
use crate::gui::theme::{Theme, ThemeMode};
use chrono::{DateTime, Utc};
use gpui::{
    App, ClipboardItem, Context, Entity, FocusHandle, Focusable, FontWeight, KeyBinding,
    MouseButton, SharedString, UniformListScrollHandle, Window, actions, div, prelude::*, px,
};
use mierutok::core::audit::{AuditSortColumn, AuditSortDir, sort_audit_indices};
use mierutok::core::compare::{
    LIVE_AFTER_KEY, compare_snapshot_with_live, compare_snapshots_with_sessions,
};
use mierutok::core::models::{
    AgentKind, CombinedReport, CompareReport, CostCategory, Lang, PresetPlan, ProfileReport,
};
use mierutok::core::prescribe::generate_prescriptions;
use mierutok::core::preset::{
    PresetsFile, apply_custom_selection, apply_preset, list_backups, load_presets,
    ordered_preset_names, plan_preset, restore_backup, save_custom_preset,
};
use mierutok::core::profile::{
    ProfileProgress, collect_session_first_turns, run_profile_with_progress,
};
use mierutok::core::redact::redact_path;
use mierutok::core::settings::{
    GuiSettings, SavedTab, SavedTheme, load_gui_settings, save_gui_settings,
};
use mierutok::core::simulator::{DietSimulatorState, ScanPhase, SimFilter, evaluate_simulation};
use mierutok::core::snapshot::{SnapshotMeta, list_snapshots, load_snapshot, save_snapshot};
use mierutok::core::watcher::ConfigFingerprint;
use mierutok::core::{
    ScanConfig, build_audit_only_report, default_state_dir, merge_profile_into_report,
    project_report,
};
use mierutok::render::{card, html};
use mierutok::updater::{
    self, CURRENT_VERSION, CheckOutcome, UpdateError, UpdateInfo, current_epoch_secs,
    should_auto_check,
};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

actions!(
    mierutok_root,
    [
        TogglePalette,
        SwitchTab1,
        SwitchTab2,
        SwitchTab3,
        SwitchTab4,
        SwitchTab5,
        TriggerRescan,
        FocusAuditSearch,
        DismissOverlay,
    ]
);

pub fn register_key_bindings(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-k", TogglePalette, Some("MieruTokRoot")),
        KeyBinding::new("ctrl-1", SwitchTab1, Some("MieruTokRoot")),
        KeyBinding::new("ctrl-2", SwitchTab2, Some("MieruTokRoot")),
        KeyBinding::new("ctrl-3", SwitchTab3, Some("MieruTokRoot")),
        KeyBinding::new("ctrl-4", SwitchTab4, Some("MieruTokRoot")),
        KeyBinding::new("ctrl-5", SwitchTab5, Some("MieruTokRoot")),
        KeyBinding::new("ctrl-r", TriggerRescan, Some("MieruTokRoot")),
        KeyBinding::new("f5", TriggerRescan, Some("MieruTokRoot")),
        KeyBinding::new("ctrl-f", FocusAuditSearch, Some("MieruTokRoot")),
        KeyBinding::new("escape", DismissOverlay, Some("MieruTokRoot")),
    ]);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveTab {
    Overview,
    Audit,
    DietSimulator,
    Profiler,
    PresetsCompare,
}

impl From<SavedTab> for ActiveTab {
    fn from(value: SavedTab) -> Self {
        match value {
            SavedTab::Overview => Self::Overview,
            SavedTab::Audit => Self::Audit,
            SavedTab::DietSimulator => Self::DietSimulator,
            SavedTab::Profiler => Self::Profiler,
            SavedTab::PresetsCompare => Self::PresetsCompare,
        }
    }
}

impl From<ActiveTab> for SavedTab {
    fn from(value: ActiveTab) -> Self {
        match value {
            ActiveTab::Overview => Self::Overview,
            ActiveTab::Audit => Self::Audit,
            ActiveTab::DietSimulator => Self::DietSimulator,
            ActiveTab::Profiler => Self::Profiler,
            ActiveTab::PresetsCompare => Self::PresetsCompare,
        }
    }
}

impl From<SavedTheme> for ThemeMode {
    fn from(value: SavedTheme) -> Self {
        match value {
            SavedTheme::Dark => Self::Dark,
            SavedTheme::Light => Self::Light,
        }
    }
}

impl From<ThemeMode> for SavedTheme {
    fn from(value: ThemeMode) -> Self {
        match value {
            ThemeMode::Dark => Self::Dark,
            ThemeMode::Light => Self::Light,
        }
    }
}

#[derive(Debug, Clone)]
pub enum ConfirmAction {
    ApplyPreset {
        preset_name: String,
        changes_count: usize,
        fixed_delta: i64,
        lazy_delta: i64,
    },
    ApplySimulatedDiet {
        plugins: Vec<String>,
        mcps: Vec<String>,
        applicable_changes: usize,
        what_if_only_changes: usize,
        fixed_delta: i64,
        lazy_delta: i64,
    },
    RestoreBackup {
        backup_name: String,
    },
}

#[derive(Debug, Clone)]
pub struct ToastUndoAction {
    pub label: String,
    pub backup_name: String,
}

#[derive(Debug, Clone)]
pub struct ToastMessage {
    pub text: String,
    pub is_error: bool,
    pub undo: Option<ToastUndoAction>,
}

#[derive(Debug, Clone)]
enum PaletteAction {
    SwitchTab(ActiveTab),
    Rescan,
    FocusSearch,
    ToggleRedact,
    ToggleLang,
    ToggleTheme,
    ResetSimulator,
    SimMinimal,
    SaveCardPng,
    CopyCardMarkdown,
    CompareWithLive,
    ShowOnboarding,
    ExportHtml,
    PresetDryRun(String),
}

#[derive(Debug, Clone)]
struct PaletteCommand {
    id: String,
    title: String,
    subtitle: String,
    shortcut: &'static str,
    keywords: String,
    action: PaletteAction,
}

struct ConfirmedActionOutcome {
    message: String,
    undo_backup: Option<String>,
}

struct AuditStagePayload {
    raw_report: CombinedReport,
    config_fingerprint: ConfigFingerprint,
    presets: PresetsFile,
    snapshots: Vec<SnapshotMeta>,
    backups: Vec<String>,
    preset_plan: Option<PresetPlan>,
    before_label: Option<String>,
    after_label: Option<String>,
}

struct ProfileStagePayload {
    profile: ProfileReport,
    total_elapsed_ms: u64,
    session_first_turns: Vec<(DateTime<Utc>, u64)>,
    compare: Option<CompareReport>,
    before_label: Option<String>,
    after_label: Option<String>,
}

enum ScanEvent {
    AuditReady(AuditStagePayload),
    ProfileProgress(ProfileProgress),
    ProfileReady(ProfileStagePayload),
}

pub struct MieruTokView {
    focus_handle: FocusHandle,
    pub tab: ActiveTab,
    pub lang: Lang,
    pub theme_mode: ThemeMode,
    pub theme: Theme,
    pub redact: bool,
    pub days: u32,
    pub home_dir: Option<PathBuf>,
    pub state_dir: PathBuf,
    pub settings: GuiSettings,

    // Async state flags & 2-stage streaming scan state
    pub scan_phase: ScanPhase,
    scan_seq: u64,
    pub is_busy_action: bool,
    pub is_dialog_open: bool,
    pub is_checking_updates: bool,

    // Update checker state
    pub available_update: Option<UpdateInfo>,
    pub update_status: Option<String>,

    // Loaded domain data
    raw_report: Option<CombinedReport>,
    pub report: Option<CombinedReport>,
    pub presets: PresetsFile,
    pub selected_preset: String,
    pub preset_plan: Option<PresetPlan>,
    pub backups: Vec<String>,
    pub selected_backup: Option<String>,
    pub snapshots: Vec<SnapshotMeta>,
    pub before_snapshot: Option<String>,
    pub after_snapshot: Option<String>,
    pub session_first_turns: Vec<(DateTime<Utc>, u64)>,
    pub compare_report: Option<CompareReport>,
    pub last_exported_html: Option<PathBuf>,

    // Diet Simulator state
    pub diet_sim: DietSimulatorState,
    pub sim_filter: SimFilter,
    pub preset_name_input: Entity<SearchInput>,

    // Audit & Overview UI state
    pub search_input: Entity<SearchInput>,
    pub snapshot_name_input: Entity<SearchInput>,
    pub filter_agent: Option<AgentKind>,
    pub filter_category: Option<CostCategory>,
    pub show_disabled: bool,
    pub issues_only: bool,
    pub show_all_warnings: bool,
    pub audit_sort_col: AuditSortColumn,
    pub audit_sort_dir: AuditSortDir,
    pub audit_scroll_handle: UniformListScrollHandle,
    pub selected_audit_index: Option<usize>,

    // Profiler hover/pin inspector state
    pub hovered_profiler_day: Option<String>,
    pub pinned_profiler_day: Option<String>,

    // Config change auto-detection state
    config_fingerprint: Option<ConfigFingerprint>,
    pending_fingerprint: Option<ConfigFingerprint>,
    pub config_change_detected: bool,
    pub changed_config_files: Vec<String>,

    // Command Palette (Ctrl+K) state
    pub palette_open: bool,
    pub palette_input: Entity<SearchInput>,
    pub palette_selected: usize,

    // Overlays / feedback
    pub confirm_modal: Option<ConfirmAction>,
    pub toast: Option<ToastMessage>,
    toast_seq: u64,
}

impl Focusable for MieruTokView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl MieruTokView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus_handle = cx.focus_handle();
        let home_dir = dirs::home_dir();
        let state_dir = std::env::var_os("MIERUTOK_STATE_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(default_state_dir);
        let settings = load_gui_settings(&state_dir);
        let theme_mode: ThemeMode = settings.theme.into();
        let theme = Theme::for_mode(theme_mode);
        let lang = settings.lang;
        let redact = settings.redact;
        let tab: ActiveTab = settings.active_tab.into();
        let days = normalize_days(settings.days);

        let (search_ph, snap_ph, preset_ph, palette_ph) = input_placeholders(lang);

        let search_input =
            cx.new(|cx| SearchInput::new("audit-search-input", search_ph, theme, cx));
        cx.subscribe_in(&search_input, window, |this, _, ev: &SearchInputEvent, window, cx| {
            match ev {
                SearchInputEvent::Changed => {
                    cx.notify();
                }
                SearchInputEvent::Submitted => cx.notify(),
                SearchInputEvent::Escape => {
                    if !this.search_input.read(cx).text().is_empty() {
                        this.search_input.update(cx, |i, cx| i.clear(cx));
                    } else {
                        window.focus(&this.focus_handle, cx);
                    }
                    cx.notify();
                }
                SearchInputEvent::ArrowUp | SearchInputEvent::ArrowDown => {}
            }
        })
        .detach();

        let snapshot_name_input =
            cx.new(|cx| SearchInput::new("snapshot-name-input", snap_ph, theme, cx));
        cx.subscribe_in(
            &snapshot_name_input,
            window,
            |this, _, ev: &SearchInputEvent, window, cx| match ev {
                SearchInputEvent::Submitted => this.save_current_snapshot(cx),
                SearchInputEvent::Escape => {
                    window.focus(&this.focus_handle, cx);
                    cx.notify();
                }
                _ => cx.notify(),
            },
        )
        .detach();

        let preset_name_input =
            cx.new(|cx| SearchInput::new("preset-name-input", preset_ph, theme, cx));
        cx.subscribe_in(
            &preset_name_input,
            window,
            |this, _, ev: &SearchInputEvent, window, cx| match ev {
                SearchInputEvent::Submitted => this.save_sim_as_custom_preset(cx),
                SearchInputEvent::Escape => {
                    window.focus(&this.focus_handle, cx);
                    cx.notify();
                }
                _ => cx.notify(),
            },
        )
        .detach();

        let palette_input =
            cx.new(|cx| SearchInput::new("command-palette-input", palette_ph, theme, cx));
        cx.subscribe_in(
            &palette_input,
            window,
            |this, _, ev: &SearchInputEvent, window, cx| match ev {
                SearchInputEvent::Changed => {
                    this.palette_selected = 0;
                    cx.notify();
                }
                SearchInputEvent::ArrowUp => {
                    let count = this.filtered_palette_commands(cx).len();
                    if count > 0 {
                        this.palette_selected = if this.palette_selected == 0 {
                            count - 1
                        } else {
                            this.palette_selected - 1
                        };
                        cx.notify();
                    }
                }
                SearchInputEvent::ArrowDown => {
                    let count = this.filtered_palette_commands(cx).len();
                    if count > 0 {
                        this.palette_selected = (this.palette_selected + 1) % count;
                        cx.notify();
                    }
                }
                SearchInputEvent::Submitted => {
                    this.execute_selected_palette_command(window, cx);
                }
                SearchInputEvent::Escape => {
                    this.close_palette(window, cx);
                }
            },
        )
        .detach();

        window.focus(&focus_handle, cx);

        let mut view = Self {
            focus_handle,
            tab,
            lang,
            theme_mode,
            theme,
            redact,
            days,
            home_dir,
            state_dir,
            settings,
            scan_phase: ScanPhase::Idle,
            scan_seq: 0,
            is_busy_action: false,
            is_dialog_open: false,
            is_checking_updates: false,
            available_update: None,
            update_status: None,
            raw_report: None,
            report: None,
            presets: PresetsFile::built_in(),
            selected_preset: "minimal".to_string(),
            preset_plan: None,
            backups: Vec::new(),
            selected_backup: None,
            snapshots: Vec::new(),
            before_snapshot: None,
            after_snapshot: None,
            session_first_turns: Vec::new(),
            compare_report: None,
            last_exported_html: None,
            diet_sim: DietSimulatorState::default(),
            sim_filter: SimFilter::All,
            preset_name_input,
            search_input,
            snapshot_name_input,
            filter_agent: None,
            filter_category: None,
            show_disabled: false,
            issues_only: false,
            show_all_warnings: false,
            audit_sort_col: AuditSortColumn::FixedTokens,
            audit_sort_dir: AuditSortDir::Desc,
            audit_scroll_handle: UniformListScrollHandle::new(),
            selected_audit_index: None,
            hovered_profiler_day: None,
            pinned_profiler_day: None,
            config_fingerprint: None,
            pending_fingerprint: None,
            config_change_detected: false,
            changed_config_files: Vec::new(),
            palette_open: false,
            palette_input,
            palette_selected: 0,
            confirm_modal: None,
            toast: None,
            toast_seq: 0,
        };
        view.start_scan(cx);
        view.maybe_auto_check_updates(cx);
        view.start_config_watcher(cx);
        view
    }

    fn persist_settings(&mut self) {
        self.settings.lang = self.lang;
        self.settings.theme = self.theme_mode.into();
        self.settings.redact = self.redact;
        self.settings.active_tab = self.tab.into();
        self.settings.days = self.days;
        let _ = save_gui_settings(&self.state_dir, &self.settings);
    }

    fn rebuild_projected_report(&mut self) {
        self.report = self.raw_report.as_ref().map(|raw| {
            project_report(raw, self.home_dir.as_deref(), self.redact, self.lang)
        });
        if let Some(rep) = &self.report {
            if self.diet_sim.entries.is_empty() {
                self.diet_sim = DietSimulatorState::from_audit(&rep.audit);
            } else {
                self.diet_sim = self.diet_sim.rebuild_preserving_overrides(&rep.audit);
            }
        }
    }

    pub fn set_tab(&mut self, tab: ActiveTab, cx: &mut Context<Self>) {
        if self.tab != tab {
            self.tab = tab;
            self.persist_settings();
            cx.notify();
        }
    }

    pub fn is_modal_blocking(&self) -> bool {
        self.confirm_modal.is_some() || self.is_dialog_open || self.palette_open
    }

    // ------------------------------------------------------------------------
    // Global keyboard shortcut & Command Palette (Ctrl+K) handlers
    // ------------------------------------------------------------------------
    fn on_toggle_palette(&mut self, _: &TogglePalette, window: &mut Window, cx: &mut Context<Self>) {
        if self.confirm_modal.is_some() || self.is_dialog_open {
            return;
        }
        if self.palette_open {
            self.close_palette(window, cx);
        } else {
            self.open_palette(window, cx);
        }
    }

    pub fn open_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.confirm_modal.is_some() || self.is_dialog_open {
            return;
        }
        self.palette_open = true;
        self.palette_selected = 0;
        self.palette_input.update(cx, |input, cx| {
            input.clear(cx);
            input.focus(window, cx);
        });
        cx.notify();
    }

    pub fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette_open {
            self.palette_open = false;
            self.palette_selected = 0;
            window.focus(&self.focus_handle, cx);
            cx.notify();
        }
    }

    fn on_switch_tab(&mut self, tab: ActiveTab, cx: &mut Context<Self>) {
        if !self.is_modal_blocking() {
            self.set_tab(tab, cx);
        }
    }

    fn on_trigger_rescan(&mut self, _: &TriggerRescan, _: &mut Window, cx: &mut Context<Self>) {
        if !self.is_modal_blocking() {
            self.start_scan(cx);
        }
    }

    fn on_focus_search(
        &mut self,
        _: &FocusAuditSearch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_modal_blocking() {
            return;
        }
        self.set_tab(ActiveTab::Audit, cx);
        self.search_input
            .update(cx, |input, cx| input.focus(window, cx));
        cx.notify();
    }

    fn on_dismiss_overlay(
        &mut self,
        _: &DismissOverlay,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.palette_open {
            self.close_palette(window, cx);
        } else if self.confirm_modal.is_some() {
            self.cancel_confirm(cx);
            window.focus(&self.focus_handle, cx);
        } else if self.selected_audit_index.is_some() {
            self.selected_audit_index = None;
            cx.notify();
        }
    }

    fn build_palette_commands(&self) -> Vec<PaletteCommand> {
        let is_ja = self.lang == Lang::Ja;
        let mut cmds = vec![
            PaletteCommand {
                id: "tab-overview".into(),
                title: if is_ja { "概要タブへ移動" } else { "Go to Overview" }.into(),
                subtitle: if is_ja { "固定費ヘルスバー・処方箋" } else { "Health X-Ray & Prescriptions" }.into(),
                shortcut: "Ctrl+1",
                keywords: "overview 概要 ヘルスバー 処方箋 home".into(),
                action: PaletteAction::SwitchTab(ActiveTab::Overview),
            },
            PaletteCommand {
                id: "tab-audit".into(),
                title: if is_ja { "固定費監査タブへ移動" } else { "Go to Context Audit" }.into(),
                subtitle: if is_ja { "項目検索・行展開・ファイル即開き" } else { "Inspect items, expand details, open files" }.into(),
                shortcut: "Ctrl+2",
                keywords: "audit 監査 固定費 ルール スキル mcp 検索".into(),
                action: PaletteAction::SwitchTab(ActiveTab::Audit),
            },
            PaletteCommand {
                id: "tab-diet".into(),
                title: if is_ja { "ダイエット試算タブへ移動" } else { "Go to Diet Simulator" }.into(),
                subtitle: if is_ja { "仮 ON/OFF でリアルタイム削減シミュレーション" } else { "Interactive hypothetical ON/OFF gauge & preset builder" }.into(),
                shortcut: "Ctrl+3",
                keywords: "diet simulator ダイエット 試算 シミュレーター 削減 toggle".into(),
                action: PaletteAction::SwitchTab(ActiveTab::DietSimulator),
            },
            PaletteCommand {
                id: "tab-profiler".into(),
                title: if is_ja { "セッション分析タブへ移動" } else { "Go to Session Profiler" }.into(),
                subtitle: if is_ja { "キャッシュヒット率・日別推移・ツール肥大" } else { "Cache hit rate, daily trend & heavy tools" }.into(),
                shortcut: "Ctrl+4",
                keywords: "profiler セッション ログ キャッシュ ツール 分析".into(),
                action: PaletteAction::SwitchTab(ActiveTab::Profiler),
            },
            PaletteCommand {
                id: "tab-presets".into(),
                title: if is_ja { "プリセット・比較タブへ移動" } else { "Go to Presets & Compare" }.into(),
                subtitle: if is_ja { "プリセット切替・スナップショット比較・HTML出力" } else { "Presets, snapshots, Before/After compare & HTML" }.into(),
                shortcut: "Ctrl+5",
                keywords: "presets compare プリセット 比較 スナップショット backup".into(),
                action: PaletteAction::SwitchTab(ActiveTab::PresetsCompare),
            },
            PaletteCommand {
                id: "act-rescan".into(),
                title: if is_ja { "設定とログを再スキャン" } else { "Rescan Configs & Session Logs" }.into(),
                subtitle: if is_ja { "2段階ストリーミングスキャンを実行" } else { "Run 2-stage streaming scan" }.into(),
                shortcut: "Ctrl+R",
                keywords: "rescan reload refresh 再スキャン 更新".into(),
                action: PaletteAction::Rescan,
            },
            PaletteCommand {
                id: "act-focus-search".into(),
                title: if is_ja { "監査アイテムを検索" } else { "Search Audit Items" }.into(),
                subtitle: if is_ja { "固定費監査の検索ボックスにフォーカス" } else { "Jump to Context Audit search box" }.into(),
                shortcut: "Ctrl+F",
                keywords: "search find filter 検索 絞り込み".into(),
                action: PaletteAction::FocusSearch,
            },
            PaletteCommand {
                id: "act-redact".into(),
                title: if is_ja {
                    if self.redact { "匿名化を OFF にする" } else { "匿名化を ON にする" }
                } else if self.redact {
                    "Turn Redaction OFF"
                } else {
                    "Turn Redaction ON"
                }
                .into(),
                subtitle: if is_ja { "パス・ユーザー名の即時マスク切替" } else { "Toggle path redaction instantaneously" }.into(),
                shortcut: "",
                keywords: "redact privacy mask 匿名化 パス プライバシー".into(),
                action: PaletteAction::ToggleRedact,
            },
            PaletteCommand {
                id: "act-lang".into(),
                title: if is_ja { "表示言語を切り替え (JA / EN)" } else { "Switch Language (JA / EN)" }.into(),
                subtitle: if is_ja { "再スキャンなしで即時切替" } else { "Switch Japanese / English instantly" }.into(),
                shortcut: "",
                keywords: "language lang ja en 日本語 英語 言語".into(),
                action: PaletteAction::ToggleLang,
            },
            PaletteCommand {
                id: "act-theme".into(),
                title: if is_ja { "テーマを切り替え (Dark / Light)" } else { "Toggle Theme (Dark / Light)" }.into(),
                subtitle: if is_ja { "ダーク / ライト外観を切替" } else { "Switch between Dark and Light mode" }.into(),
                shortcut: "",
                keywords: "theme dark light テーマ ダーク ライト 外観".into(),
                action: PaletteAction::ToggleTheme,
            },
            PaletteCommand {
                id: "act-sim-minimal".into(),
                title: if is_ja { "ダイエット試算: minimal 構成を仮適用" } else { "Diet Simulator: Preview 'minimal'" }.into(),
                subtitle: if is_ja { "最小構成での削減量をリアルタイム確認" } else { "Simulate minimal preset savings" }.into(),
                shortcut: "",
                keywords: "minimal diet simulate 最小 試算 ダイエット".into(),
                action: PaletteAction::SimMinimal,
            },
            PaletteCommand {
                id: "act-sim-reset".into(),
                title: if is_ja { "ダイエット試算をリセット" } else { "Reset Diet Simulator" }.into(),
                subtitle: if is_ja { "すべての仮 ON/OFF を現在設定へ戻す" } else { "Revert all hypothetical toggles to current state" }.into(),
                shortcut: "",
                keywords: "reset diet simulator リセット 元に戻す".into(),
                action: PaletteAction::ResetSimulator,
            },
            PaletteCommand {
                id: "act-card-png".into(),
                title: if is_ja {
                    "レントゲン診断カードを PNG 画像保存"
                } else {
                    "Save X-Ray Diagnosis Card (PNG)"
                }
                .into(),
                subtitle: if is_ja {
                    "現在の匿名化設定と連動した 1200×630 診断カードを書き出し"
                } else {
                    "Export a shareable 1200x630 PNG card honoring Redact mode"
                }
                .into(),
                shortcut: "",
                keywords: "card png image xray share 診断カード 画像 保存 レントゲン".into(),
                action: PaletteAction::SaveCardPng,
            },
            PaletteCommand {
                id: "act-card-md".into(),
                title: if is_ja {
                    "レントゲン診断カードを Markdown コピー"
                } else {
                    "Copy X-Ray Diagnosis Card (Markdown)"
                }
                .into(),
                subtitle: if is_ja {
                    "匿名化連動の診断サマリーをクリップボードへコピー"
                } else {
                    "Copy redacted/plain Markdown summary to clipboard"
                }
                .into(),
                shortcut: "",
                keywords: "card markdown copy clipboard share 診断カード コピー".into(),
                action: PaletteAction::CopyCardMarkdown,
            },
            PaletteCommand {
                id: "act-compare-live".into(),
                title: if is_ja {
                    "スナップショット vs 現在値 (Live) を比較"
                } else {
                    "Compare Snapshot vs Current (Live)"
                }
                .into(),
                subtitle: if is_ja {
                    "未保存の最新スキャン結果を After に指定して Before/After 比較"
                } else {
                    "Compare a past snapshot directly against the live unsaved scan"
                }
                .into(),
                shortcut: "",
                keywords: "compare live before after 現在値 ライブ 比較".into(),
                action: PaletteAction::CompareWithLive,
            },
            PaletteCommand {
                id: "act-onboarding".into(),
                title: if is_ja {
                    "初回スタートガイドを再表示"
                } else {
                    "Show Quick Start Guide"
                }
                .into(),
                subtitle: if is_ja {
                    "概要タブ上部の 3 ステップ案内を表示"
                } else {
                    "Re-open the 3-step onboarding card on Overview"
                }
                .into(),
                shortcut: "",
                keywords: "onboarding guide help start 初回 ガイド 使い方".into(),
                action: PaletteAction::ShowOnboarding,
            },
            PaletteCommand {
                id: "act-export-html".into(),
                title: if is_ja { "総合レポートを HTML 出力" } else { "Export Full HTML Report" }.into(),
                subtitle: if is_ja { "単一ファイル HTML を保存して開く" } else { "Save self-contained HTML report" }.into(),
                shortcut: "",
                keywords: "export html report レポート 出力 保存".into(),
                action: PaletteAction::ExportHtml,
            },
        ];

        for (pname, is_custom) in ordered_preset_names(&self.presets) {
            let desc = self
                .presets
                .presets
                .get(&pname)
                .map(|d| d.description.clone())
                .unwrap_or_default();
            let tag = if is_custom {
                if is_ja { "カスタムプリセット" } else { "Custom preset" }
            } else if is_ja {
                "標準プリセット"
            } else {
                "Built-in preset"
            };
            cmds.push(PaletteCommand {
                id: format!("preset-{pname}"),
                title: if is_ja {
                    format!("プリセット Dry-Run: {pname}")
                } else {
                    format!("Preset Dry-Run: {pname}")
                },
                subtitle: format!("{tag} — {desc}"),
                shortcut: "",
                keywords: format!("preset dry-run apply プリセット 適用 {pname} {desc}"),
                action: PaletteAction::PresetDryRun(pname),
            });
        }
        cmds
    }

    fn filtered_palette_commands(&self, cx: &Context<Self>) -> Vec<PaletteCommand> {
        let query = self.palette_input.read(cx).text().trim().to_lowercase();
        let all = self.build_palette_commands();
        if query.is_empty() {
            return all;
        }
        let terms: Vec<&str> = query.split_whitespace().collect();
        all.into_iter()
            .filter(|cmd| {
                let hay = format!(
                    "{} {} {}",
                    cmd.title.to_lowercase(),
                    cmd.subtitle.to_lowercase(),
                    cmd.keywords.to_lowercase()
                );
                terms.iter().all(|term| hay.contains(term))
            })
            .collect()
    }

    fn execute_selected_palette_command(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let cmds = self.filtered_palette_commands(cx);
        if cmds.is_empty() {
            return;
        }
        let idx = self.palette_selected.min(cmds.len() - 1);
        let action = cmds[idx].action.clone();
        self.execute_palette_action(action, window, cx);
    }

    fn execute_palette_action(
        &mut self,
        action: PaletteAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_palette(window, cx);
        match action {
            PaletteAction::SwitchTab(tab) => self.set_tab(tab, cx),
            PaletteAction::Rescan => self.start_scan(cx),
            PaletteAction::FocusSearch => {
                self.set_tab(ActiveTab::Audit, cx);
                self.search_input
                    .update(cx, |input, cx| input.focus(window, cx));
                cx.notify();
            }
            PaletteAction::ToggleRedact => self.toggle_redact(cx),
            PaletteAction::ToggleLang => self.toggle_lang(cx),
            PaletteAction::ToggleTheme => self.toggle_theme(cx),
            PaletteAction::ResetSimulator => {
                self.reset_sim(cx);
                self.set_tab(ActiveTab::DietSimulator, cx);
            }
            PaletteAction::SimMinimal => {
                self.apply_sim_preset_preview("minimal", cx);
                self.set_tab(ActiveTab::DietSimulator, cx);
            }
            PaletteAction::SaveCardPng => self.save_diagnosis_card_png_dialog(cx),
            PaletteAction::CopyCardMarkdown => self.copy_diagnosis_card_markdown(cx),
            PaletteAction::CompareWithLive => {
                self.set_tab(ActiveTab::PresetsCompare, cx);
                let before = self
                    .before_snapshot
                    .clone()
                    .or_else(|| self.snapshots.first().map(|s| s.label.clone()));
                if before.is_some() {
                    self.select_compare_pair(before, Some(LIVE_AFTER_KEY.to_string()), cx);
                } else {
                    let msg = if self.lang == Lang::Ja {
                        "比較するには先にスナップショットを 1 件保存してください".to_string()
                    } else {
                        "Save at least one snapshot first to compare with Live".to_string()
                    };
                    self.set_toast(msg, true, cx);
                }
            }
            PaletteAction::ShowOnboarding => {
                self.settings.onboarding_dismissed = false;
                self.persist_settings();
                self.set_tab(ActiveTab::Overview, cx);
            }
            PaletteAction::ExportHtml => self.export_html_dialog(false, true, cx),
            PaletteAction::PresetDryRun(name) => self.jump_to_preset_dry_run(name, cx),
        }
    }

    // ------------------------------------------------------------------------
    // Update checker
    // ------------------------------------------------------------------------
    pub fn maybe_auto_check_updates(&mut self, cx: &mut Context<Self>) {
        let now = current_epoch_secs();
        if should_auto_check(
            self.settings.auto_check_updates,
            self.settings.last_update_check_epoch,
            now,
        ) {
            self.run_update_check(false, cx);
        }
    }

    pub fn check_updates_manual(&mut self, cx: &mut Context<Self>) {
        if self.is_modal_blocking() || self.is_checking_updates {
            return;
        }
        self.run_update_check(true, cx);
    }

    fn run_update_check(&mut self, is_manual: bool, cx: &mut Context<Self>) {
        if self.is_checking_updates {
            return;
        }
        self.is_checking_updates = true;
        if is_manual {
            self.update_status = Some(if self.lang == Lang::Ja {
                "更新を確認中...".to_string()
            } else {
                "Checking for updates...".to_string()
            });
        }
        cx.notify();

        let (tx, rx) = async_channel::bounded::<Result<CheckOutcome, UpdateError>>(1);
        let _ = std::thread::Builder::new()
            .name("mierutok-updater".into())
            .spawn(move || {
                let res = updater::check_latest_release();
                let _ = tx.send_blocking(res);
            });

        cx.spawn(async move |this, cx| {
            let received = rx.recv().await;
            let _ = this.update(cx, |view, cx| {
                view.is_checking_updates = false;
                let now = current_epoch_secs();
                view.settings.last_update_check_epoch = now;
                let _ = save_gui_settings(&view.state_dir, &view.settings);

                let is_ja = view.lang == Lang::Ja;
                match received {
                    Ok(Ok(CheckOutcome::UpdateAvailable(info))) => {
                        let ver = info.version.clone();
                        view.available_update = Some(info);
                        let msg = if is_ja {
                            format!("新しいバージョン v{ver} が利用可能です")
                        } else {
                            format!("New version v{ver} is available")
                        };
                        view.update_status = Some(msg.clone());
                        if is_manual {
                            view.set_toast(msg, false, cx);
                        }
                    }
                    Ok(Ok(CheckOutcome::UpToDate)) => {
                        if is_manual {
                            let msg = if is_ja {
                                format!("最新バージョンです (v{CURRENT_VERSION})")
                            } else {
                                format!("You are up to date (v{CURRENT_VERSION})")
                            };
                            view.update_status = Some(msg.clone());
                            view.set_toast(msg, false, cx);
                        }
                    }
                    Ok(Err(err)) => {
                        if is_manual {
                            let msg = match err {
                                UpdateError::RateLimited => {
                                    if is_ja {
                                        "GitHub API の回数制限に達しました。時間をおいて再試行してください".to_string()
                                    } else {
                                        "GitHub API rate limit reached. Please try again later.".to_string()
                                    }
                                }
                                UpdateError::HttpStatus(code) => {
                                    if is_ja {
                                        format!("更新確認に失敗しました (HTTP {code})")
                                    } else {
                                        format!("Update check failed (HTTP {code})")
                                    }
                                }
                                UpdateError::Network(_) | UpdateError::Parse(_) => {
                                    if is_ja {
                                        "オフラインまたは接続エラーのため更新を確認できませんでした".to_string()
                                    } else {
                                        "Could not check for updates (offline or network error)".to_string()
                                    }
                                }
                            };
                            view.update_status = Some(msg.clone());
                            view.set_toast(msg, true, cx);
                        }
                    }
                    Err(_) => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn toggle_auto_check_updates(&mut self, cx: &mut Context<Self>) {
        if self.is_modal_blocking() {
            return;
        }
        self.settings.auto_check_updates = !self.settings.auto_check_updates;
        let _ = save_gui_settings(&self.state_dir, &self.settings);
        let msg = if self.lang == Lang::Ja {
            if self.settings.auto_check_updates {
                "起動時の自動更新確認を ON にしました（1日1回）".to_string()
            } else {
                "起動時の自動更新確認を OFF にしました".to_string()
            }
        } else if self.settings.auto_check_updates {
            "Automatic update checks enabled (once daily)".to_string()
        } else {
            "Automatic update checks disabled".to_string()
        };
        self.set_toast(msg, false, cx);
    }

    pub fn open_update_download_page(&mut self, cx: &mut Context<Self>) {
        if let Err(e) = updater::open_releases_page() {
            self.set_toast(e, true, cx);
        }
    }

    pub fn dismiss_update_banner(&mut self, cx: &mut Context<Self>) {
        self.available_update = None;
        cx.notify();
    }

    fn make_scan_config(&self) -> ScanConfig {
        let mut cfg = ScanConfig::detect(self.days, self.redact);
        cfg.state_dir = Some(self.state_dir.clone());
        cfg
    }

    fn make_raw_scan_config(&self) -> ScanConfig {
        let mut cfg = ScanConfig::detect(self.days, false);
        cfg.state_dir = Some(self.state_dir.clone());
        cfg
    }

    // ------------------------------------------------------------------------
    // 2-Stage Streaming Scan (Stage 1: Fast Audit -> Stage 2: Async Profiler)
    // ------------------------------------------------------------------------
    pub fn start_scan(&mut self, cx: &mut Context<Self>) {
        self.start_scan_internal(false, cx);
    }

    fn start_scan_reset_sim(&mut self, cx: &mut Context<Self>) {
        self.start_scan_internal(true, cx);
    }

    fn start_scan_internal(&mut self, reset_sim: bool, cx: &mut Context<Self>) {
        self.scan_seq = self.scan_seq.wrapping_add(1);
        let my_seq = self.scan_seq;
        self.scan_phase = self.scan_phase.transition_start();
        cx.notify();

        let cfg = self.make_raw_scan_config();
        let lang = self.lang;
        let redact = self.redact;
        let home_dir = self.home_dir.clone();
        let state_dir = self.state_dir.clone();
        let selected_preset = self.selected_preset.clone();
        let prev_before = self.before_snapshot.clone();
        let prev_after = self.after_snapshot.clone();

        let (tx, rx) = async_channel::unbounded::<ScanEvent>();
        let _ = std::thread::Builder::new()
            .name("mierutok-stream-scan".into())
            .spawn(move || {
                let total_start = Instant::now();

                // Stage 1: Fast Audit + Config Fingerprint + Presets + Snapshots + Backups
                let config_fingerprint = ConfigFingerprint::capture(&cfg);
                let mut raw_report = build_audit_only_report(&cfg, lang);
                let presets = load_presets(&state_dir).unwrap_or_else(|_| PresetsFile::built_in());
                let snapshots = list_snapshots(&state_dir);
                let backups = list_backups(&state_dir);
                let effective_preset = if presets.presets.contains_key(&selected_preset) {
                    selected_preset
                } else {
                    ordered_preset_names(&presets)
                        .into_iter()
                        .next()
                        .map(|(n, _)| n)
                        .unwrap_or_else(|| "minimal".to_string())
                };
                let preset_plan = plan_preset(&cfg, &state_dir, &effective_preset).ok();
                let (before_label, after_label) =
                    pick_default_compare_pair(&snapshots, prev_before, prev_after);

                let _ = tx.send_blocking(ScanEvent::AuditReady(AuditStagePayload {
                    raw_report: raw_report.clone(),
                    config_fingerprint,
                    presets,
                    snapshots,
                    backups,
                    preset_plan,
                    before_label: before_label.clone(),
                    after_label: after_label.clone(),
                }));

                // Stage 2: Background session log profiling with throttled progress updates
                let tx_prog = tx.clone();
                let mut last_emit = Instant::now();
                let profile = run_profile_with_progress(&cfg, Utc::now(), move |prog| {
                    if prog.scanned == 0
                        || prog.scanned == prog.total
                        || last_emit.elapsed().as_millis() >= 60
                    {
                        last_emit = Instant::now();
                        let _ = tx_prog.send_blocking(ScanEvent::ProfileProgress(prog));
                    }
                });

                let total_elapsed_ms = total_start.elapsed().as_millis() as u64;
                merge_profile_into_report(&mut raw_report, profile.clone(), total_elapsed_ms, lang);
                let live_projected = project_report(&raw_report, home_dir.as_deref(), redact, lang);

                let session_first_turns = collect_session_first_turns(&cfg);
                let compare = match (&before_label, &after_label) {
                    (Some(b), Some(a)) if a == LIVE_AFTER_KEY => {
                        load_snapshot(b, &state_dir).ok().map(|sb| {
                            compare_snapshot_with_live(
                                &sb,
                                &live_projected,
                                &session_first_turns,
                                lang,
                            )
                        })
                    }
                    (Some(b), Some(a)) => {
                        match (load_snapshot(b, &state_dir), load_snapshot(a, &state_dir)) {
                            (Ok(sb), Ok(sa)) => Some(compare_snapshots_with_sessions(
                                &sb,
                                &sa,
                                &session_first_turns,
                            )),
                            _ => None,
                        }
                    }
                    _ => None,
                };

                let _ = tx.send_blocking(ScanEvent::ProfileReady(ProfileStagePayload {
                    profile,
                    total_elapsed_ms,
                    session_first_turns,
                    compare,
                    before_label,
                    after_label,
                }));
            });

        cx.spawn(async move |this, cx| {
            while let Ok(ev) = rx.recv().await {
                let mut keep_going = true;
                let update_res = this.update(cx, |view, cx| {
                    if view.scan_seq != my_seq {
                        keep_going = false;
                        return;
                    }
                    match ev {
                        ScanEvent::AuditReady(stage1) => {
                            view.raw_report = Some(stage1.raw_report);
                            view.config_fingerprint = Some(stage1.config_fingerprint);
                            view.pending_fingerprint = None;
                            view.config_change_detected = false;
                            view.changed_config_files.clear();
                            view.selected_audit_index = None;
                            view.presets = stage1.presets;
                            if !view.presets.presets.contains_key(&view.selected_preset)
                                && let Some((first_name, _)) =
                                    ordered_preset_names(&view.presets).into_iter().next()
                            {
                                view.selected_preset = first_name;
                            }
                            view.snapshots = stage1.snapshots;
                            view.backups = stage1.backups;
                            if view.selected_backup.is_none()
                                || !view
                                    .backups
                                    .iter()
                                    .any(|b| Some(b) == view.selected_backup.as_ref())
                            {
                                view.selected_backup = view.backups.first().cloned();
                            }
                            view.preset_plan = stage1.preset_plan;
                            view.before_snapshot = stage1.before_label;
                            view.after_snapshot = stage1.after_label;

                            if reset_sim {
                                view.diet_sim = DietSimulatorState::default();
                            }
                            view.rebuild_projected_report();
                            view.scan_phase = view.scan_phase.transition_audit_ready();
                            cx.notify();
                        }
                        ScanEvent::ProfileProgress(prog) => {
                            view.scan_phase = view
                                .scan_phase
                                .transition_profile_progress(prog.scanned, prog.total);
                            cx.notify();
                        }
                        ScanEvent::ProfileReady(stage2) => {
                            let lang = view.lang;
                            if let Some(raw) = view.raw_report.as_mut() {
                                merge_profile_into_report(
                                    raw,
                                    stage2.profile,
                                    stage2.total_elapsed_ms,
                                    lang,
                                );
                            }
                            view.rebuild_projected_report();
                            view.session_first_turns = stage2.session_first_turns;
                            view.before_snapshot = stage2.before_label;
                            view.after_snapshot = stage2.after_label;
                            view.compare_report = stage2.compare;
                            view.scan_phase = view.scan_phase.transition_complete();
                            cx.notify();
                            keep_going = false;
                        }
                    }
                });
                if update_res.is_err() || !keep_going {
                    break;
                }
            }
            let _ = this.update(cx, |view, cx| {
                if view.scan_seq == my_seq && view.scan_phase.is_scanning() {
                    view.scan_phase = view.scan_phase.transition_complete();
                    cx.notify();
                }
            });
        })
        .detach();
    }

    // ------------------------------------------------------------------------
    // Diet Simulator actions
    // ------------------------------------------------------------------------
    pub fn toggle_sim_entry(&mut self, key: String, cx: &mut Context<Self>) {
        if self.is_modal_blocking() {
            return;
        }
        if self.diet_sim.toggle(&key) {
            cx.notify();
        }
    }

    pub fn reset_sim(&mut self, cx: &mut Context<Self>) {
        if self.is_modal_blocking() {
            return;
        }
        self.diet_sim.reset();
        cx.notify();
    }

    pub fn apply_sim_preset_preview(&mut self, preset_name: &str, cx: &mut Context<Self>) {
        if self.is_modal_blocking() {
            return;
        }
        if self
            .diet_sim
            .apply_preset_hypothetically(&self.presets, preset_name)
        {
            cx.notify();
        }
    }

    pub fn disable_sim_issues(&mut self, cx: &mut Context<Self>) {
        if self.is_modal_blocking() {
            return;
        }
        self.diet_sim.disable_issues_hypothetically();
        cx.notify();
    }

    pub fn save_sim_as_custom_preset(&mut self, cx: &mut Context<Self>) {
        if self.is_modal_blocking() || self.is_busy_action {
            return;
        }
        let name = self.preset_name_input.read(cx).text().trim().to_string();
        if name.is_empty() {
            let msg = if self.lang == Lang::Ja {
                "カスタムプリセット名を入力してください".to_string()
            } else {
                "Please enter a custom preset name".to_string()
            };
            self.set_toast(msg, true, cx);
            return;
        }

        let (plugins, mcps) = self.diet_sim.selected_plugins_and_mcps();
        let desc = if self.lang == Lang::Ja {
            format!(
                "ダイエット試算から作成 (プラグイン {} / MCP {})",
                plugins.len(),
                mcps.len()
            )
        } else {
            format!(
                "Saved from Diet Simulator ({} plugins, {} MCPs)",
                plugins.len(),
                mcps.len()
            )
        };
        let state_dir = self.state_dir.clone();
        let lang = self.lang;
        self.is_busy_action = true;
        cx.notify();

        let (tx, rx) = async_channel::bounded::<Result<(String, PresetsFile), String>>(1);
        let _ = std::thread::Builder::new()
            .name("mierutok-save-preset".into())
            .spawn(move || {
                let res = save_custom_preset(&state_dir, &name, &desc, plugins, mcps)
                    .map(|pf| (name, pf));
                let _ = tx.send_blocking(res);
            });

        cx.spawn(async move |this, cx| {
            if let Ok(res) = rx.recv().await {
                let _ = this.update(cx, |view, cx| {
                    view.is_busy_action = false;
                    match res {
                        Ok((saved_name, presets)) => {
                            view.presets = presets;
                            view.selected_preset = saved_name.clone();
                            view.preset_name_input.update(cx, |i, cx| i.clear(cx));
                            let msg = if lang == Lang::Ja {
                                format!(
                                    "カスタムプリセット '{saved_name}' を presets.toml に保存しました"
                                )
                            } else {
                                format!("Saved custom preset '{saved_name}' to presets.toml")
                            };
                            view.set_toast(msg, false, cx);
                        }
                        Err(e) => view.set_toast(e, true, cx),
                    }
                    cx.notify();
                });
            } else {
                let _ = this.update(cx, |view, cx| {
                    view.is_busy_action = false;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub fn request_apply_sim_confirm(&mut self, cx: &mut Context<Self>) {
        if self.is_modal_blocking() || self.is_busy_action {
            return;
        }
        let applicable_changes = self.diet_sim.applicable_modified_count();
        if applicable_changes == 0 {
            let msg = if self.lang == Lang::Ja {
                "適用可能なプラグイン/MCP の変更がありません（スキル/ルール単体はファイルを開いて編集してください）".to_string()
            } else {
                "No applicable Plugin/MCP changes to write (standalone skills/rules are what-if only)".to_string()
            };
            self.set_toast(msg, true, cx);
            return;
        }
        let (plugins, mcps) = self.diet_sim.selected_plugins_and_mcps();
        let (fixed_delta, lazy_delta) = self
            .report
            .as_ref()
            .map(|rep| {
                let m = evaluate_simulation(&rep.audit, &rep.profile, &self.diet_sim, self.lang);
                (m.delta_fixed_tokens, m.delta_lazy_tokens)
            })
            .unwrap_or((0, 0));

        self.confirm_modal = Some(ConfirmAction::ApplySimulatedDiet {
            plugins,
            mcps,
            applicable_changes,
            what_if_only_changes: self.diet_sim.what_if_only_modified_count(),
            fixed_delta,
            lazy_delta,
        });
        cx.notify();
    }

    // ------------------------------------------------------------------------
    // Preset & Backup actions
    // ------------------------------------------------------------------------
    pub fn select_preset_dry_run(&mut self, name: String, cx: &mut Context<Self>) {
        if self.is_modal_blocking() || self.is_busy_action {
            return;
        }
        self.selected_preset = name.clone();
        self.is_busy_action = true;
        cx.notify();

        let cfg = self.make_scan_config();
        let state_dir = self.state_dir.clone();
        let (tx, rx) = async_channel::bounded::<Result<PresetPlan, String>>(1);
        let _ = std::thread::Builder::new()
            .name("mierutok-plan".into())
            .spawn(move || {
                let res = plan_preset(&cfg, &state_dir, &name);
                let _ = tx.send_blocking(res);
            });

        cx.spawn(async move |this, cx| {
            if let Ok(res) = rx.recv().await {
                let _ = this.update(cx, |view, cx| {
                    view.is_busy_action = false;
                    match res {
                        Ok(plan) => {
                            view.preset_plan = Some(plan);
                        }
                        Err(e) => {
                            view.set_toast(e, true, cx);
                        }
                    }
                    cx.notify();
                });
            } else {
                let _ = this.update(cx, |view, cx| {
                    view.is_busy_action = false;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub fn request_apply_confirm(&mut self, cx: &mut Context<Self>) {
        if self.is_modal_blocking() || self.is_busy_action {
            return;
        }
        if let Some(plan) = &self.preset_plan
            && !plan.changes.is_empty()
        {
            self.confirm_modal = Some(ConfirmAction::ApplyPreset {
                preset_name: plan.preset_name.clone(),
                changes_count: plan.changes.len(),
                fixed_delta: plan.estimated_fixed_delta,
                lazy_delta: plan.estimated_lazy_delta,
            });
            cx.notify();
        }
    }

    pub fn request_restore_confirm(&mut self, cx: &mut Context<Self>) {
        if self.is_modal_blocking() || self.is_busy_action {
            return;
        }
        if let Some(backup_name) = self.selected_backup.clone() {
            self.confirm_modal = Some(ConfirmAction::RestoreBackup { backup_name });
            cx.notify();
        }
    }

    pub fn cancel_confirm(&mut self, cx: &mut Context<Self>) {
        self.confirm_modal = None;
        cx.notify();
    }

    pub fn execute_confirmed_action(&mut self, cx: &mut Context<Self>) {
        let Some(action) = self.confirm_modal.take() else {
            return;
        };
        self.is_busy_action = true;
        cx.notify();

        let cfg = self.make_scan_config();
        let state_dir = self.state_dir.clone();
        let lang = self.lang;
        let (tx, rx) = async_channel::bounded::<Result<ConfirmedActionOutcome, String>>(1);

        let _ = std::thread::Builder::new()
            .name("mierutok-apply".into())
            .spawn(move || {
                let res = match action {
                    ConfirmAction::ApplyPreset { preset_name, .. } => {
                        apply_preset(&cfg, &state_dir, &preset_name, false).map(|r| {
                            let undo_backup = r.backup_name.clone();
                            let bname = r.backup_name.unwrap_or_default();
                            let message = if lang == Lang::Ja {
                                format!(
                                    "プリセット '{preset_name}' を適用しました（{}件変更 / バックアップ: {bname}）",
                                    r.applied_changes
                                )
                            } else {
                                format!(
                                    "Applied preset '{preset_name}' ({} changes / backup: {bname})",
                                    r.applied_changes
                                )
                            };
                            ConfirmedActionOutcome {
                                message,
                                undo_backup,
                            }
                        })
                    }
                    ConfirmAction::ApplySimulatedDiet { plugins, mcps, .. } => {
                        apply_custom_selection(
                            &cfg,
                            &state_dir,
                            "diet-simulator",
                            "Applied from Interactive Diet Simulator",
                            plugins,
                            mcps,
                            false,
                        )
                        .map(|r| {
                            let undo_backup = r.backup_name.clone();
                            let bname = r.backup_name.unwrap_or_default();
                            let message = if lang == Lang::Ja {
                                format!(
                                    "ダイエット試算の構成を適用しました（{}件変更 / バックアップ: {bname}）",
                                    r.applied_changes
                                )
                            } else {
                                format!(
                                    "Applied Diet Simulator changes ({} changes / backup: {bname})",
                                    r.applied_changes
                                )
                            };
                            ConfirmedActionOutcome {
                                message,
                                undo_backup,
                            }
                        })
                    }
                    ConfirmAction::RestoreBackup { backup_name } => {
                        restore_backup(&cfg, &state_dir, Some(&backup_name)).map(|restored| {
                            let message = if lang == Lang::Ja {
                                format!("バックアップ '{restored}' から設定を復元しました")
                            } else {
                                format!("Restored configuration from '{restored}'")
                            };
                            ConfirmedActionOutcome {
                                message,
                                undo_backup: None,
                            }
                        })
                    }
                };
                let _ = tx.send_blocking(res);
            });

        cx.spawn(async move |this, cx| {
            if let Ok(res) = rx.recv().await {
                let _ = this.update(cx, |view, cx| {
                    view.is_busy_action = false;
                    match res {
                        Ok(outcome) => {
                            if let Some(bname) = outcome.undo_backup {
                                view.set_undo_toast(outcome.message, bname, cx);
                            } else {
                                view.set_toast(outcome.message, false, cx);
                            }
                            view.start_scan_reset_sim(cx);
                        }
                        Err(err) => {
                            view.set_toast(err, true, cx);
                        }
                    }
                    cx.notify();
                });
            } else {
                let _ = this.update(cx, |view, cx| {
                    view.is_busy_action = false;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub fn undo_preset_apply(&mut self, backup_name: String, cx: &mut Context<Self>) {
        if self.is_modal_blocking() || self.is_busy_action {
            return;
        }
        self.is_busy_action = true;
        self.toast = None;
        cx.notify();

        let cfg = self.make_scan_config();
        let state_dir = self.state_dir.clone();
        let lang = self.lang;
        let (tx, rx) = async_channel::bounded::<Result<String, String>>(1);

        let _ = std::thread::Builder::new()
            .name("mierutok-undo".into())
            .spawn(move || {
                let res = restore_backup(&cfg, &state_dir, Some(&backup_name)).map(|restored| {
                    if lang == Lang::Ja {
                        format!("直前の設定変更を取り消しました（復元: {restored}）")
                    } else {
                        format!("Reverted configuration change (restored: {restored})")
                    }
                });
                let _ = tx.send_blocking(res);
            });

        cx.spawn(async move |this, cx| {
            if let Ok(res) = rx.recv().await {
                let _ = this.update(cx, |view, cx| {
                    view.is_busy_action = false;
                    match res {
                        Ok(msg) => {
                            view.set_toast(msg, false, cx);
                            view.start_scan_reset_sim(cx);
                        }
                        Err(err) => {
                            view.set_toast(err, true, cx);
                        }
                    }
                    cx.notify();
                });
            } else {
                let _ = this.update(cx, |view, cx| {
                    view.is_busy_action = false;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    // ------------------------------------------------------------------------
    // Navigation, Audit row expansion & Instant File/Folder Open
    // ------------------------------------------------------------------------
    pub fn jump_to_preset_dry_run(&mut self, preset_name: String, cx: &mut Context<Self>) {
        if self.is_modal_blocking() {
            return;
        }
        self.set_tab(ActiveTab::PresetsCompare, cx);
        self.select_preset_dry_run(preset_name, cx);
    }

    pub fn jump_to_audit_filter(
        &mut self,
        category: Option<CostCategory>,
        query: Option<String>,
        issues_only: bool,
        cx: &mut Context<Self>,
    ) {
        if self.is_modal_blocking() {
            return;
        }
        self.filter_agent = None;
        self.filter_category = category;
        self.issues_only = issues_only;
        self.selected_audit_index = None;
        if let Some(q) = query {
            self.search_input.update(cx, |i, cx| i.set_text(q, cx));
        } else {
            self.search_input.update(cx, |i, cx| i.clear(cx));
        }
        self.set_tab(ActiveTab::Audit, cx);
    }

    pub fn jump_to_diet_simulator(&mut self, cx: &mut Context<Self>) {
        if self.is_modal_blocking() {
            return;
        }
        self.set_tab(ActiveTab::DietSimulator, cx);
    }

    pub fn jump_to_profiler(&mut self, cx: &mut Context<Self>) {
        if self.is_modal_blocking() {
            return;
        }
        self.set_tab(ActiveTab::Profiler, cx);
    }

    pub fn set_audit_sort(&mut self, col: AuditSortColumn, cx: &mut Context<Self>) {
        if self.is_modal_blocking() {
            return;
        }
        if self.audit_sort_col == col {
            self.audit_sort_dir = self.audit_sort_dir.toggle();
        } else {
            self.audit_sort_col = col;
            self.audit_sort_dir = col.default_dir();
        }
        cx.notify();
    }

    pub fn filtered_sorted_audit_indices(&self, cx: &Context<Self>) -> Vec<usize> {
        let Some(report) = &self.report else {
            return Vec::new();
        };
        let query = self.search_input.read(cx).text().trim().to_lowercase();
        let mut indices: Vec<usize> = report
            .audit
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| {
                if !self.show_disabled && !item.enabled {
                    return false;
                }
                if let Some(a) = self.filter_agent
                    && item.agent != a
                {
                    return false;
                }
                if let Some(c) = self.filter_category
                    && item.category != c
                {
                    return false;
                }
                if self.issues_only && !item.is_duplicate && !item.is_long_description {
                    return false;
                }
                if !query.is_empty() {
                    let hit = item.name.to_lowercase().contains(&query)
                        || item.group.to_lowercase().contains(&query)
                        || item.path.to_lowercase().contains(&query);
                    if !hit {
                        return false;
                    }
                }
                true
            })
            .map(|(idx, _)| idx)
            .collect();
        sort_audit_indices(
            &report.audit.items,
            &mut indices,
            self.audit_sort_col,
            self.audit_sort_dir,
        );
        indices
    }

    pub fn select_audit_row(&mut self, orig_idx: usize, cx: &mut Context<Self>) {
        if self.is_modal_blocking() {
            return;
        }
        if self.selected_audit_index == Some(orig_idx) {
            self.selected_audit_index = None;
        } else {
            self.selected_audit_index = Some(orig_idx);
        }
        cx.notify();
    }

    pub fn clear_selected_audit_row(&mut self, cx: &mut Context<Self>) {
        if self.selected_audit_index.is_some() {
            self.selected_audit_index = None;
            cx.notify();
        }
    }

    // ------------------------------------------------------------------------
    // Phase 3: Onboarding, Config Watcher, Diagnosis Card (PNG / Markdown)
    // ------------------------------------------------------------------------
    pub fn dismiss_onboarding(&mut self, cx: &mut Context<Self>) {
        if !self.settings.onboarding_dismissed {
            self.settings.onboarding_dismissed = true;
            self.persist_settings();
            cx.notify();
        }
    }

    pub fn dismiss_config_change_banner(&mut self, cx: &mut Context<Self>) {
        if let Some(fp) = self.pending_fingerprint.take() {
            self.config_fingerprint = Some(fp);
        }
        self.config_change_detected = false;
        self.changed_config_files.clear();
        cx.notify();
    }

    fn start_config_watcher(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(4))
                    .await;

                let poll_inputs = this
                    .read_with(cx, |view, _| {
                        if view.scan_phase.is_scanning() || view.is_busy_action {
                            return None;
                        }
                        let base = view.config_fingerprint.clone()?;
                        Some((view.make_raw_scan_config(), base))
                    })
                    .ok();

                let Some(maybe_inputs) = poll_inputs else {
                    // View entity has been dropped; stop background watcher cleanly.
                    break;
                };
                let Some((cfg, baseline)) = maybe_inputs else {
                    continue;
                };

                let current_fp = cx
                    .background_executor()
                    .spawn(async move { ConfigFingerprint::capture(&cfg) })
                    .await;

                let changed = baseline.changed_names(&current_fp);
                if !changed.is_empty() {
                    let update_res = this.update(cx, |view, cx| {
                        if !view.scan_phase.is_scanning() && !view.is_busy_action {
                            view.pending_fingerprint = Some(current_fp);
                            view.config_change_detected = true;
                            view.changed_config_files = changed;
                            cx.notify();
                        }
                    });
                    if update_res.is_err() {
                        break;
                    }
                }
            }
        })
        .detach();
    }

    pub fn copy_diagnosis_card_markdown(&mut self, cx: &mut Context<Self>) {
        if self.is_modal_blocking() {
            return;
        }
        let Some(rep) = &self.report else {
            return;
        };
        let md = card::render_diagnosis_card_markdown(
            rep,
            self.lang,
            self.home_dir.as_deref(),
            self.redact,
        );
        cx.write_to_clipboard(ClipboardItem::new_string(md));
        let msg = if self.lang == Lang::Ja {
            if self.redact {
                "レントゲン診断カード (Markdown・匿名化 ON) をクリップボードへコピーしました"
                    .to_string()
            } else {
                "レントゲン診断カード (Markdown) をクリップボードへコピーしました".to_string()
            }
        } else if self.redact {
            "Copied X-Ray diagnosis card (Markdown, Redacted) to clipboard".to_string()
        } else {
            "Copied X-Ray diagnosis card (Markdown) to clipboard".to_string()
        };
        self.set_toast(msg, false, cx);
    }

    pub fn save_diagnosis_card_png_dialog(&mut self, cx: &mut Context<Self>) {
        if self.is_modal_blocking() {
            return;
        }
        let Some(rep) = self.report.clone() else {
            return;
        };

        self.is_dialog_open = true;
        cx.notify();

        let lang = self.lang;
        let redact = self.redact;
        let home_dir = self.home_dir.clone();
        let title = if lang == Lang::Ja {
            "レントゲン診断カード (PNG) を保存"
        } else {
            "Save X-Ray Diagnosis Card (PNG)"
        };

        let dialog = rfd::AsyncFileDialog::new()
            .set_title(title)
            .set_file_name("mierutok-xray-card.png")
            .add_filter("PNG Image", &["png"]);

        cx.spawn(async move |this, cx| {
            let picked = dialog.save_file().await.map(|h| h.path().to_path_buf());
            let write_result = match picked {
                Some(path) => {
                    let home_for_bg = home_dir.clone();
                    let res = cx
                        .background_executor()
                        .spawn(async move {
                            let bytes = card::render_diagnosis_card_png(
                                &rep,
                                lang,
                                home_for_bg.as_deref(),
                                redact,
                            )?;
                            std::fs::write(&path, &bytes)
                                .map_err(|e| format!("Failed to save PNG: {e}"))?;
                            Ok::<PathBuf, String>(path)
                        })
                        .await;
                    Some(res)
                }
                None => None,
            };

            let _ = this.update(cx, |view, cx| {
                view.is_dialog_open = false;
                if let Some(res) = write_result {
                    match res {
                        Ok(saved_path) => {
                            let shown = redact_path(
                                &saved_path,
                                view.home_dir.as_deref(),
                                view.redact,
                            );
                            let msg = if lang == Lang::Ja {
                                format!("レントゲン診断カード PNG を保存しました: {shown}")
                            } else {
                                format!("Saved X-Ray diagnosis card PNG: {shown}")
                            };
                            view.set_toast(msg, false, cx);
                        }
                        Err(e) => view.set_toast(e, true, cx),
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn open_audit_item_path(
        &mut self,
        item_index: usize,
        open_parent_folder: bool,
        cx: &mut Context<Self>,
    ) {
        if self.is_modal_blocking() {
            return;
        }
        let resolved = self
            .raw_report
            .as_ref()
            .and_then(|raw| raw.audit.items.get(item_index))
            .map(|it| it.path.clone())
            .or_else(|| {
                self.report
                    .as_ref()
                    .and_then(|rep| rep.audit.items.get(item_index))
                    .map(|it| self.resolve_real_path(None, &it.path))
            });

        let Some(resolved_path) = resolved else {
            return;
        };
        self.open_resolved_path(&resolved_path, open_parent_folder, cx);
    }

    pub fn open_target_path(
        &mut self,
        prescription_id: Option<&str>,
        display_path: &str,
        cx: &mut Context<Self>,
    ) {
        if self.is_modal_blocking() {
            return;
        }
        let resolved = self.resolve_real_path(prescription_id, display_path);
        self.open_resolved_path(&resolved, false, cx);
    }

    pub fn open_target_folder(&mut self, display_path: &str, cx: &mut Context<Self>) {
        if self.is_modal_blocking() {
            return;
        }
        let resolved = self.resolve_real_path(None, display_path);
        self.open_resolved_path(&resolved, true, cx);
    }

    fn open_resolved_path(
        &mut self,
        resolved: &str,
        open_parent_folder: bool,
        cx: &mut Context<Self>,
    ) {
        let mut target = PathBuf::from(resolved);
        if open_parent_folder
            && target.is_file()
            && let Some(parent) = target.parent()
        {
            target = parent.to_path_buf();
        }
        if !target.exists() {
            // If exact path doesn't exist yet, try parent folder when opening folder
            if open_parent_folder
                && let Some(parent) = target.parent()
                && parent.exists()
            {
                target = parent.to_path_buf();
            } else {
                let shown = redact_path(&target, self.home_dir.as_deref(), self.redact);
                let msg = if self.lang == Lang::Ja {
                    format!("対象パスが見つかりませんでした: {shown}")
                } else {
                    format!("Target path not found: {shown}")
                };
                self.set_toast(msg, true, cx);
                return;
            }
        }
        open_path_async(target.clone());
        let shown = redact_path(&target, self.home_dir.as_deref(), self.redact);
        let msg = if self.lang == Lang::Ja {
            format!("開きました: {shown}")
        } else {
            format!("Opened: {shown}")
        };
        self.set_toast(msg, false, cx);
    }

    fn resolve_real_path(&self, prescription_id: Option<&str>, display_path: &str) -> String {
        if let (Some(pid), Some(raw)) = (prescription_id, &self.raw_report) {
            let raw_rxs = generate_prescriptions(&raw.audit, &raw.profile, self.lang);
            if let Some(found) = raw_rxs
                .into_iter()
                .find(|p| p.id == pid)
                .and_then(|p| p.target_path)
            {
                return found;
            }
        }
        if let Some(rest) = display_path.strip_prefix("~/")
            && let Some(home) = &self.home_dir
        {
            return home.join(rest).to_string_lossy().to_string();
        }
        display_path.to_string()
    }

    pub fn copy_command_to_clipboard(&mut self, command: String, cx: &mut Context<Self>) {
        if self.is_modal_blocking() {
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(command.clone()));
        let msg = if self.lang == Lang::Ja {
            format!("コマンドをコピーしました: {command}")
        } else {
            format!("Copied command: {command}")
        };
        self.set_toast(msg, false, cx);
    }

    pub fn copy_path_to_clipboard(&mut self, path: String, cx: &mut Context<Self>) {
        if self.is_modal_blocking() {
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(path.clone()));
        let msg = if self.lang == Lang::Ja {
            format!("パスをコピーしました: {path}")
        } else {
            format!("Copied path: {path}")
        };
        self.set_toast(msg, false, cx);
    }

    pub fn dismiss_toast(&mut self, cx: &mut Context<Self>) {
        self.toast = None;
        cx.notify();
    }

    pub fn save_current_snapshot(&mut self, cx: &mut Context<Self>) {
        if self.is_modal_blocking() || self.is_busy_action {
            return;
        }
        let Some(report) = self.report.clone() else {
            return;
        };
        let label_raw = self.snapshot_name_input.read(cx).text().trim().to_string();
        let label_opt = if label_raw.is_empty() {
            None
        } else {
            Some(label_raw)
        };
        let state_dir = self.state_dir.clone();
        let lang = self.lang;
        self.is_busy_action = true;
        cx.notify();

        let (tx, rx) = async_channel::bounded::<Result<(String, Vec<SnapshotMeta>), String>>(1);
        let _ = std::thread::Builder::new()
            .name("mierutok-snapshot".into())
            .spawn(move || {
                let res = save_snapshot(&report, label_opt.as_deref(), &state_dir)
                    .map(|(label, _)| (label, list_snapshots(&state_dir)));
                let _ = tx.send_blocking(res);
            });

        cx.spawn(async move |this, cx| {
            if let Ok(res) = rx.recv().await {
                let _ = this.update(cx, |view, cx| {
                    view.is_busy_action = false;
                    match res {
                        Ok((label, snaps)) => {
                            view.snapshots = snaps;
                            view.snapshot_name_input.update(cx, |i, cx| i.clear(cx));
                            if view.before_snapshot.is_none() {
                                view.select_compare_pair(
                                    Some(label.clone()),
                                    Some(LIVE_AFTER_KEY.to_string()),
                                    cx,
                                );
                            }
                            let msg = if lang == Lang::Ja {
                                format!("スナップショット '{label}' を保存しました")
                            } else {
                                format!("Saved snapshot '{label}'")
                            };
                            view.set_toast(msg, false, cx);
                        }
                        Err(e) => view.set_toast(e, true, cx),
                    }
                    cx.notify();
                });
            } else {
                let _ = this.update(cx, |view, cx| {
                    view.is_busy_action = false;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub fn select_compare_pair(
        &mut self,
        before: Option<String>,
        after: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if let Some(b) = before {
            self.before_snapshot = Some(b);
        }
        if let Some(a) = after {
            self.after_snapshot = Some(a);
        }
        let (Some(b), Some(a)) = (self.before_snapshot.clone(), self.after_snapshot.clone()) else {
            return;
        };
        let state_dir = self.state_dir.clone();
        let sessions = self.session_first_turns.clone();
        let live_report = self.report.clone();
        let lang = self.lang;
        let (tx, rx) = async_channel::bounded::<Result<CompareReport, String>>(1);
        let _ = std::thread::Builder::new()
            .name("mierutok-compare".into())
            .spawn(move || {
                let res = if a == LIVE_AFTER_KEY {
                    match live_report {
                        Some(live) => load_snapshot(&b, &state_dir).map(|sb| {
                            compare_snapshot_with_live(&sb, &live, &sessions, lang)
                        }),
                        None => Err("Live scan report is not ready yet".to_string()),
                    }
                } else {
                    load_snapshot(&b, &state_dir).and_then(|sb| {
                        load_snapshot(&a, &state_dir)
                            .map(|sa| compare_snapshots_with_sessions(&sb, &sa, &sessions))
                    })
                };
                let _ = tx.send_blocking(res);
            });

        cx.spawn(async move |this, cx| {
            if let Ok(res) = rx.recv().await {
                let _ = this.update(cx, |view, cx| {
                    match res {
                        Ok(cmp) => view.compare_report = Some(cmp),
                        Err(e) => view.set_toast(e, true, cx),
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub fn export_html_dialog(&mut self, is_compare: bool, open_after: bool, cx: &mut Context<Self>) {
        if self.is_modal_blocking() {
            return;
        }
        let html_content = if is_compare {
            let Some(cmp) = &self.compare_report else {
                return;
            };
            html::render_compare_html(cmp, self.lang)
        } else {
            let Some(rep) = &self.report else {
                return;
            };
            html::render_html(rep, self.lang)
        };

        self.is_dialog_open = true;
        cx.notify();

        let default_name = if is_compare {
            "mierutok-diff.html"
        } else {
            "mierutok-report.html"
        };
        let title = if self.lang == Lang::Ja {
            "HTML レポートを保存"
        } else {
            "Save HTML Report"
        };
        let lang = self.lang;

        let dialog = rfd::AsyncFileDialog::new()
            .set_title(title)
            .set_file_name(default_name)
            .add_filter("HTML", &["html"]);

        cx.spawn(async move |this, cx| {
            let picked = dialog.save_file().await.map(|h| h.path().to_path_buf());
            let write_result = picked.map(|path| {
                let res = std::fs::write(&path, html_content.as_bytes())
                    .map_err(|e| format!("Failed to write HTML: {e}"));
                (path, res)
            });

            let _ = this.update(cx, |view, cx| {
                view.is_dialog_open = false;
                if let Some((path, res)) = write_result {
                    match res {
                        Ok(()) => {
                            if open_after {
                                open_path_in_browser(&path);
                            }
                            view.last_exported_html = Some(path.clone());
                            let msg = if lang == Lang::Ja {
                                "HTML レポートを書き出しました".to_string()
                            } else {
                                "Exported self-contained HTML report".to_string()
                            };
                            view.set_toast(msg, false, cx);
                        }
                        Err(e) => view.set_toast(e, true, cx),
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn open_last_html(&mut self, cx: &mut Context<Self>) {
        if let Some(p) = &self.last_exported_html {
            open_path_in_browser(p);
        } else {
            self.export_html_dialog(false, true, cx);
        }
    }

    pub fn toggle_lang(&mut self, cx: &mut Context<Self>) {
        self.lang = match self.lang {
            Lang::Ja => Lang::En,
            Lang::En => Lang::Ja,
        };
        let (s_ph, snap_ph, preset_ph, pal_ph) = input_placeholders(self.lang);
        self.search_input
            .update(cx, |i, cx| i.set_placeholder(s_ph, cx));
        self.snapshot_name_input
            .update(cx, |i, cx| i.set_placeholder(snap_ph, cx));
        self.preset_name_input
            .update(cx, |i, cx| i.set_placeholder(preset_ph, cx));
        self.palette_input
            .update(cx, |i, cx| i.set_placeholder(pal_ph, cx));
        self.persist_settings();
        self.rebuild_projected_report();
        if self.after_snapshot.as_deref() == Some(LIVE_AFTER_KEY) && self.before_snapshot.is_some()
        {
            self.select_compare_pair(None, None, cx);
        }
        cx.notify();
    }

    pub fn toggle_theme(&mut self, cx: &mut Context<Self>) {
        self.theme_mode = self.theme_mode.toggle();
        self.theme = Theme::for_mode(self.theme_mode);
        let t = self.theme;
        self.search_input.update(cx, |i, cx| i.set_theme(t, cx));
        self.snapshot_name_input
            .update(cx, |i, cx| i.set_theme(t, cx));
        self.preset_name_input
            .update(cx, |i, cx| i.set_theme(t, cx));
        self.palette_input.update(cx, |i, cx| i.set_theme(t, cx));
        self.persist_settings();
        cx.notify();
    }

    pub fn toggle_redact(&mut self, cx: &mut Context<Self>) {
        self.redact = !self.redact;
        self.persist_settings();
        self.rebuild_projected_report();
        if self.after_snapshot.as_deref() == Some(LIVE_AFTER_KEY) && self.before_snapshot.is_some()
        {
            self.select_compare_pair(None, None, cx);
        }
        cx.notify();
    }

    pub fn set_days(&mut self, days: u32, cx: &mut Context<Self>) {
        if self.days != days {
            self.days = days;
            self.persist_settings();
            self.start_scan(cx);
        }
    }

    fn set_toast(&mut self, text: String, is_error: bool, cx: &mut Context<Self>) {
        self.show_toast(
            ToastMessage {
                text,
                is_error,
                undo: None,
            },
            4,
            cx,
        );
    }

    fn set_undo_toast(&mut self, text: String, backup_name: String, cx: &mut Context<Self>) {
        let label = if self.lang == Lang::Ja {
            "元に戻す (Undo)".to_string()
        } else {
            "Undo".to_string()
        };
        self.show_toast(
            ToastMessage {
                text,
                is_error: false,
                undo: Some(ToastUndoAction { label, backup_name }),
            },
            12,
            cx,
        );
    }

    fn show_toast(&mut self, toast: ToastMessage, ttl_secs: u64, cx: &mut Context<Self>) {
        self.toast_seq = self.toast_seq.wrapping_add(1);
        let seq = self.toast_seq;
        self.toast = Some(toast);
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(ttl_secs))
                .await;
            let _ = this.update(cx, |view, cx| {
                if view.toast_seq == seq {
                    view.toast = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    // ------------------------------------------------------------------------
    // Header, Command Palette Modal, Confirm Modal, Footer
    // ------------------------------------------------------------------------
    fn render_header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let is_ja = self.lang == Lang::Ja;
        let (meta_label, meta_is_active): (SharedString, bool) = match self.scan_phase {
            ScanPhase::ScanningAudit => (
                if is_ja {
                    "設定スキャン中...".into()
                } else {
                    "Scanning audit...".into()
                },
                true,
            ),
            ScanPhase::ScanningProfile { scanned, total } => (
                if total > 0 {
                    if is_ja {
                        format!("ログ解析中 {scanned}/{total}...").into()
                    } else {
                        format!("Profiling {scanned}/{total}...").into()
                    }
                } else if is_ja {
                    "ログ解析中...".into()
                } else {
                    "Profiling logs...".into()
                },
                true,
            ),
            ScanPhase::Idle | ScanPhase::Complete => match &self.report {
                Some(r) => {
                    let win_str = if r.days == 0 {
                        if is_ja { "全期間".to_string() } else { "All".to_string() }
                    } else {
                        format!("{}d", r.days)
                    };
                    (format!("{win_str} • {}ms", r.total_elapsed_ms).into(), false)
                }
                None => (
                    if is_ja {
                        "待機中".into()
                    } else {
                        "Ready".into()
                    },
                    false,
                ),
            },
        };

        let sim_mod_count = self.diet_sim.modified_count();
        let tabs_spec = [
            (ActiveTab::Overview, if is_ja { "概要" } else { "Overview" }),
            (ActiveTab::Audit, if is_ja { "固定費監査" } else { "Audit" }),
            (
                ActiveTab::DietSimulator,
                if is_ja { "ダイエット試算" } else { "Diet Sim" },
            ),
            (
                ActiveTab::Profiler,
                if is_ja { "セッション分析" } else { "Profiler" },
            ),
            (
                ActiveTab::PresetsCompare,
                if is_ja { "プリセット・比較" } else { "Presets" },
            ),
        ];

        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(10.0))
            .px(px(16.0))
            .py(px(10.0))
            .bg(t.bar_bg)
            .border_b_1()
            .border_color(t.border)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .flex_shrink_0()
                    .child(
                        div()
                            .w(px(10.0))
                            .h(px(10.0))
                            .rounded(px(5.0))
                            .bg(t.accent),
                    )
                    .child(
                        div()
                            .text_size(px(15.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(t.text_primary)
                            .child("MieruTok"),
                    )
                    .child(
                        div()
                            .px(px(6.0))
                            .py(px(2.0))
                            .rounded(px(999.0))
                            .bg(t.accent_soft)
                            .text_size(px(10.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.accent)
                            .child(format!("v{CURRENT_VERSION}")),
                    )
                    .child(
                        div()
                            .px(px(8.0))
                            .py(px(2.0))
                            .rounded(px(999.0))
                            .bg(if meta_is_active {
                                t.accent_soft
                            } else {
                                t.card_elevated
                            })
                            .border_1()
                            .border_color(if meta_is_active {
                                t.accent_border
                            } else {
                                t.bar_bg
                            })
                            .text_size(px(11.0))
                            .font_weight(if meta_is_active {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(if meta_is_active {
                                t.accent
                            } else {
                                t.text_muted
                            })
                            .child(meta_label),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(4.0))
                    .children(tabs_spec.into_iter().map(|(tab_id, label)| {
                        let active = self.tab == tab_id;
                        let show_sim_badge =
                            tab_id == ActiveTab::DietSimulator && sim_mod_count > 0;
                        div()
                            .id(SharedString::from(format!("tab-{tab_id:?}")))
                            .flex_shrink_0()
                            .px(px(10.0))
                            .py(px(6.0))
                            .rounded(px(6.0))
                            .cursor_pointer()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(5.0))
                            .text_size(px(12.5))
                            .font_weight(if active {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::NORMAL
                            })
                            .bg(if active { t.accent_soft } else { t.bar_bg })
                            .border_1()
                            .border_color(if active { t.accent_border } else { t.bar_bg })
                            .text_color(if active { t.accent } else { t.text_secondary })
                            .hover(|s| {
                                if active {
                                    s
                                } else {
                                    s.bg(t.card_elevated).text_color(t.text_primary)
                                }
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if !this.is_modal_blocking() {
                                    this.set_tab(tab_id, cx);
                                }
                            }))
                            .child(label)
                            .when(show_sim_badge, |el| {
                                el.child(
                                    div()
                                        .px(px(5.0))
                                        .py(px(1.0))
                                        .rounded(px(999.0))
                                        .bg(t.success_bg)
                                        .text_size(px(10.0))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(t.success)
                                        .child(format!("{sim_mod_count}")),
                                )
                            })
                    })),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .flex_shrink_0()
                    .child(self.header_btn(
                        "btn-cmd-palette",
                        "Ctrl+K",
                        false,
                        cx.listener(|this, _, window, cx| {
                            this.open_palette(window, cx);
                        }),
                    ))
                    .child(self.header_btn(
                        "btn-redact",
                        if self.redact {
                            if is_ja { "匿名化 ON" } else { "Redact ON" }
                        } else if is_ja {
                            "匿名化 OFF"
                        } else {
                            "Redact OFF"
                        },
                        self.redact,
                        cx.listener(|this, _, _, cx| {
                            if !this.is_modal_blocking() {
                                this.toggle_redact(cx);
                            }
                        }),
                    ))
                    .child(self.header_btn(
                        "btn-lang",
                        if is_ja { "JA" } else { "EN" },
                        false,
                        cx.listener(|this, _, _, cx| {
                            if !this.is_modal_blocking() {
                                this.toggle_lang(cx);
                            }
                        }),
                    ))
                    .child(self.header_btn(
                        "btn-theme",
                        match self.theme_mode {
                            ThemeMode::Dark => "Dark",
                            ThemeMode::Light => "Light",
                        },
                        false,
                        cx.listener(|this, _, _, cx| {
                            if !this.is_modal_blocking() {
                                this.toggle_theme(cx);
                            }
                        }),
                    ))
                    .child(
                        div()
                            .id("btn-rescan")
                            .flex_shrink_0()
                            .px(px(11.0))
                            .py(px(6.0))
                            .rounded(px(6.0))
                            .bg(t.accent)
                            .text_color(t.accent_text)
                            .text_size(px(12.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                if !this.is_modal_blocking() {
                                    this.start_scan(cx);
                                }
                            }))
                            .child(if self.scan_phase.is_scanning() {
                                if is_ja { "読込中..." } else { "Loading..." }
                            } else if is_ja {
                                "再スキャン"
                            } else {
                                "Rescan"
                            }),
                    ),
            )
    }

    fn header_btn(
        &self,
        id: &'static str,
        label: &'static str,
        highlighted: bool,
        handler: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
    ) -> impl IntoElement {
        let t = self.theme;
        div()
            .id(id)
            .flex_shrink_0()
            .px(px(8.0))
            .py(px(5.0))
            .rounded(px(6.0))
            .bg(if highlighted {
                t.success_bg
            } else {
                t.card_elevated
            })
            .border_1()
            .border_color(if highlighted { t.success } else { t.border })
            .text_size(px(11.0))
            .font_weight(FontWeight::MEDIUM)
            .text_color(if highlighted {
                t.success
            } else {
                t.text_secondary
            })
            .hover(|s| s.bg(t.card_hover))
            .cursor_pointer()
            .on_click(handler)
            .child(label)
    }

    fn render_command_palette(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let is_ja = self.lang == Lang::Ja;
        let cmds = self.filtered_palette_commands(cx);
        let selected_idx = if cmds.is_empty() {
            0
        } else {
            self.palette_selected.min(cmds.len() - 1)
        };

        div()
            .id("command-palette-backdrop")
            .occlude()
            .absolute()
            .inset_0()
            .bg(t.overlay_bg)
            .flex()
            .flex_col()
            .items_center()
            .pt(px(72.0))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    cx.stop_propagation();
                    this.close_palette(window, cx);
                }),
            )
            .child(
                div()
                    .id("command-palette-panel")
                    .w(px(560.0))
                    .max_h(px(480.0))
                    .rounded(px(12.0))
                    .bg(t.card_bg)
                    .border_1()
                    .border_color(t.accent_border)
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .p(px(12.0))
                            .border_b_1()
                            .border_color(t.border)
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(t.accent)
                                            .child(if is_ja {
                                                "コマンドパレット (Ctrl+K)"
                                            } else {
                                                "Command Palette (Ctrl+K)"
                                            }),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.0))
                                            .text_color(t.text_muted)
                                            .child(if is_ja {
                                                "↑↓ 選択 • Enter 実行 • Esc 閉じる"
                                            } else {
                                                "↑↓ Navigate • Enter Run • Esc Close"
                                            }),
                                    ),
                            )
                            .child(self.palette_input.clone()),
                    )
                    .child(
                        div()
                            .id("command-palette-scroll")
                            .flex_1()
                            .min_h_0()
                            .max_h(px(360.0))
                            .overflow_y_scroll()
                            .p(px(8.0))
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .children(if cmds.is_empty() {
                                vec![
                                    div()
                                        .p(px(16.0))
                                        .text_center()
                                        .text_size(px(12.5))
                                        .text_color(t.text_muted)
                                        .child(if is_ja {
                                            "一致するコマンドがありません"
                                        } else {
                                            "No matching commands"
                                        })
                                        .into_any_element(),
                                ]
                            } else {
                                cmds.into_iter()
                                    .enumerate()
                                    .map(|(idx, cmd)| {
                                        let active = idx == selected_idx;
                                        let action = cmd.action.clone();
                                        div()
                                            .id(SharedString::from(format!("pal-cmd-{}", cmd.id)))
                                            .px(px(10.0))
                                            .py(px(8.0))
                                            .rounded(px(7.0))
                                            .bg(if active {
                                                t.accent_soft
                                            } else {
                                                t.card_bg
                                            })
                                            .border_1()
                                            .border_color(if active {
                                                t.accent_border
                                            } else {
                                                t.card_bg
                                            })
                                            .hover(|s| s.bg(t.card_elevated))
                                            .cursor_pointer()
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.execute_palette_action(
                                                    action.clone(),
                                                    window,
                                                    cx,
                                                );
                                            }))
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .justify_between()
                                            .gap(px(10.0))
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .flex()
                                                    .flex_col()
                                                    .gap(px(2.0))
                                                    .child(
                                                        div()
                                                            .text_size(px(13.0))
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .text_color(if active {
                                                                t.accent
                                                            } else {
                                                                t.text_primary
                                                            })
                                                            .child(cmd.title),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(px(11.0))
                                                            .text_color(t.text_muted)
                                                            .child(cmd.subtitle),
                                                    ),
                                            )
                                            .when(!cmd.shortcut.is_empty(), |el| {
                                                el.child(
                                                    div()
                                                        .flex_shrink_0()
                                                        .px(px(7.0))
                                                        .py(px(2.0))
                                                        .rounded(px(5.0))
                                                        .bg(t.card_elevated)
                                                        .border_1()
                                                        .border_color(t.border)
                                                        .text_size(px(10.5))
                                                        .text_color(t.text_secondary)
                                                        .child(cmd.shortcut),
                                                )
                                            })
                                            .into_any_element()
                                    })
                                    .collect()
                            }),
                    ),
            )
    }

    fn render_confirm_modal(
        &self,
        action: &ConfirmAction,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = self.theme;
        let is_ja = self.lang == Lang::Ja;
        let (title, body, confirm_label) = match action {
            ConfirmAction::ApplyPreset {
                preset_name,
                changes_count,
                fixed_delta,
                lazy_delta,
            } => {
                let title = if is_ja {
                    format!("プリセット '{preset_name}' を適用しますか？")
                } else {
                    format!("Apply preset '{preset_name}'?")
                };
                let body = if is_ja {
                    format!(
                        "{changes_count} 件のプラグイン/MCP 設定を更新します（確定固定費: {:+} tok / Lazy 展開候補: {:+} tok）。\n適用前に自動バックアップ（初回は backup-initial + タイムスタンプ付き）が作成され、いつでも 1 クリックで復元できます。",
                        fixed_delta, lazy_delta
                    )
                } else {
                    format!(
                        "This updates {changes_count} plugin/MCP settings (fixed cost: {:+} tok / lazy potential: {:+} tok).\nAutomatic backups (backup-initial + timestamped backup) are created first so you can restore anytime.",
                        fixed_delta, lazy_delta
                    )
                };
                let btn = if is_ja { "適用を実行" } else { "Confirm Apply" };
                (title, body, btn)
            }
            ConfirmAction::ApplySimulatedDiet {
                applicable_changes,
                what_if_only_changes,
                fixed_delta,
                lazy_delta,
                ..
            } => {
                let title = if is_ja {
                    "ダイエット試算の構成を今すぐ適用しますか？".to_string()
                } else {
                    "Apply Diet Simulator changes now?".to_string()
                };
                let extra = if *what_if_only_changes > 0 {
                    if is_ja {
                        format!(
                            "\n※ 試算のみの単独スキル/ルール ({what_if_only_changes} 件) は自動変更されません。"
                        )
                    } else {
                        format!(
                            "\nNote: {what_if_only_changes} what-if-only standalone skill/rule toggles are not auto-modified."
                        )
                    }
                } else {
                    String::new()
                };
                let body = if is_ja {
                    format!(
                        "{applicable_changes} 件の Antigravity プラグイン / MCP 設定を更新します（試算固定費変化: {:+} tok / Lazy 変化: {:+} tok）。\n適用前に自動バックアップが作成され、適用後のトーストから 1 クリック Undo で即座に元へ戻せます。{extra}",
                        fixed_delta, lazy_delta
                    )
                } else {
                    format!(
                        "Updates {applicable_changes} Antigravity plugin/MCP toggles (simulated fixed delta: {:+} tok / lazy delta: {:+} tok).\nAutomatic backups are created first and 1-click Undo is available immediately after applying.{extra}",
                        fixed_delta, lazy_delta
                    )
                };
                let btn = if is_ja { "今すぐ適用" } else { "Apply Now" };
                (title, body, btn)
            }
            ConfirmAction::RestoreBackup { backup_name } => {
                let title = if is_ja {
                    format!("バックアップ '{backup_name}' を復元しますか？")
                } else {
                    format!("Restore backup '{backup_name}'?")
                };
                let body = if is_ja {
                    "現在の config.json / mcp_config.json / mcp-stash.json を選択バックアップの内容へアトミックに書き戻します。"
                        .to_string()
                } else {
                    "Atomically restores config.json, mcp_config.json, and mcp-stash.json from the selected backup."
                        .to_string()
                };
                let btn = if is_ja { "復元を実行" } else { "Confirm Restore" };
                (title, body, btn)
            }
        };

        div()
            .id("confirm-modal-backdrop")
            .occlude()
            .absolute()
            .inset_0()
            .bg(t.overlay_bg)
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .w(px(500.0))
                    .p(px(20.0))
                    .rounded(px(10.0))
                    .bg(t.card_bg)
                    .border_1()
                    .border_color(t.border)
                    .flex()
                    .flex_col()
                    .gap(px(14.0))
                    .child(
                        div()
                            .text_size(px(16.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(t.text_primary)
                            .child(title),
                    )
                    .child(
                        div()
                            .text_size(px(13.0))
                            .text_color(t.text_secondary)
                            .child(body),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .justify_end()
                            .gap(px(10.0))
                            .mt(px(4.0))
                            .child(
                                div()
                                    .id("btn-modal-cancel")
                                    .px(px(14.0))
                                    .py(px(7.0))
                                    .rounded(px(6.0))
                                    .bg(t.card_elevated)
                                    .border_1()
                                    .border_color(t.border)
                                    .text_size(px(13.0))
                                    .text_color(t.text_primary)
                                    .hover(|s| s.bg(t.card_hover))
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.cancel_confirm(cx);
                                    }))
                                    .child(if is_ja { "キャンセル" } else { "Cancel" }),
                            )
                            .child(
                                div()
                                    .id("btn-modal-confirm")
                                    .px(px(14.0))
                                    .py(px(7.0))
                                    .rounded(px(6.0))
                                    .bg(t.accent)
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.accent_text)
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.execute_confirmed_action(cx);
                                    }))
                                    .child(confirm_label),
                            ),
                    ),
            )
    }

    fn render_config_change_banner(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let is_ja = self.lang == Lang::Ja;
        let files_preview = if self.changed_config_files.is_empty() {
            String::new()
        } else {
            let head: Vec<&str> = self
                .changed_config_files
                .iter()
                .take(3)
                .map(|s| s.as_str())
                .collect();
            let extra = self.changed_config_files.len().saturating_sub(3);
            if extra > 0 {
                format!(" ({} +{})", head.join(", "), extra)
            } else {
                format!(" ({})", head.join(", "))
            }
        };
        let msg = if is_ja {
            format!("設定変更を検知しました{files_preview} — 再スキャンして最新の固定費を反映できます")
        } else {
            format!("Config changes detected{files_preview} — rescan to refresh fixed-cost data")
        };

        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .px(px(18.0))
            .py(px(8.0))
            .bg(t.warning_bg)
            .border_b_1()
            .border_color(t.warning)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(12.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.warning)
                    .child(msg),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .flex_shrink_0()
                    .child(
                        div()
                            .id("btn-config-change-rescan")
                            .px(px(10.0))
                            .py(px(4.0))
                            .rounded(px(5.0))
                            .bg(t.accent)
                            .text_size(px(11.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.accent_text)
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                if !this.is_modal_blocking() {
                                    this.start_scan(cx);
                                }
                            }))
                            .child(if is_ja { "今すぐ再スキャン" } else { "Rescan Now" }),
                    )
                    .child(
                        div()
                            .id("btn-config-change-dismiss")
                            .px(px(8.0))
                            .py(px(4.0))
                            .rounded(px(5.0))
                            .bg(t.card_bg)
                            .border_1()
                            .border_color(t.border)
                            .text_size(px(11.0))
                            .text_color(t.text_secondary)
                            .hover(|s| s.bg(t.card_hover))
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.dismiss_config_change_banner(cx);
                            }))
                            .child(if is_ja { "閉じる" } else { "Dismiss" }),
                    ),
            )
    }

    fn render_update_banner(&self, info: &UpdateInfo, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let is_ja = self.lang == Lang::Ja;
        let msg = if is_ja {
            format!(
                "新しいバージョン MieruTok v{} が公開されています（現在: v{}）",
                info.version, CURRENT_VERSION
            )
        } else {
            format!(
                "MieruTok v{} is available (current: v{})",
                info.version, CURRENT_VERSION
            )
        };
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .px(px(18.0))
            .py(px(8.0))
            .bg(t.accent_soft)
            .border_b_1()
            .border_color(t.accent_border)
            .child(
                div()
                    .text_size(px(12.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.text_primary)
                    .child(msg),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .flex_shrink_0()
                    .child(
                        div()
                            .id("btn-open-releases")
                            .px(px(10.0))
                            .py(px(4.0))
                            .rounded(px(5.0))
                            .bg(t.accent)
                            .text_size(px(11.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.accent_text)
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.open_update_download_page(cx);
                            }))
                            .child(if is_ja {
                                "ダウンロードページを開く"
                            } else {
                                "Open Releases Page"
                            }),
                    )
                    .child(
                        div()
                            .id("btn-dismiss-update")
                            .px(px(8.0))
                            .py(px(4.0))
                            .rounded(px(5.0))
                            .bg(t.card_elevated)
                            .border_1()
                            .border_color(t.border)
                            .text_size(px(11.0))
                            .text_color(t.text_secondary)
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.dismiss_update_banner(cx);
                            }))
                            .child(if is_ja { "閉じる" } else { "Dismiss" }),
                    ),
            )
    }

    fn render_footer(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let is_ja = self.lang == Lang::Ja;
        let home = dirs::home_dir();
        let state_raw = redact_path(&self.state_dir, home.as_deref(), self.redact);
        let state_display = if state_raw.chars().count() > 34 {
            let tail: String = state_raw
                .chars()
                .rev()
                .take(31)
                .collect::<String>()
                .chars()
                .rev()
                .collect();
            format!("…{tail}")
        } else {
            state_raw
        };
        let auto_label = if self.settings.auto_check_updates {
            if is_ja { "自動更新: ON" } else { "Auto-check: ON" }
        } else if is_ja {
            "自動更新: OFF"
        } else {
            "Auto-check: OFF"
        };
        let check_label = if self.is_checking_updates {
            if is_ja { "確認中..." } else { "Checking..." }
        } else if is_ja {
            "更新を確認"
        } else {
            "Check Updates"
        };

        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .px(px(18.0))
            .py(px(6.0))
            .bg(t.bar_bg)
            .border_t_1()
            .border_color(t.border)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.0))
                    .text_size(px(11.0))
                    .text_color(t.text_muted)
                    .child(format!("MieruTok v{CURRENT_VERSION}"))
                    .child("•")
                    .child(state_display)
                    .child("•")
                    .child(if is_ja {
                        "Ctrl+K パレット • Ctrl+1..5 タブ • Ctrl+F 検索 • Ctrl+R 再スキャン"
                    } else {
                        "Ctrl+K Palette • Ctrl+1..5 Tabs • Ctrl+F Search • Ctrl+R Rescan"
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .flex_shrink_0()
                    .when_some(self.update_status.clone(), |el, status| {
                        el.child(
                            div()
                                .text_size(px(11.0))
                                .text_color(t.text_secondary)
                                .child(status),
                        )
                    })
                    .child(
                        div()
                            .id("btn-auto-update-toggle")
                            .flex_shrink_0()
                            .px(px(8.0))
                            .py(px(3.0))
                            .rounded(px(5.0))
                            .bg(t.card_elevated)
                            .border_1()
                            .border_color(t.border)
                            .text_size(px(11.0))
                            .text_color(if self.settings.auto_check_updates {
                                t.text_secondary
                            } else {
                                t.text_muted
                            })
                            .hover(|s| s.bg(t.card_hover))
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.toggle_auto_check_updates(cx);
                            }))
                            .child(auto_label),
                    )
                    .child(
                        div()
                            .id("btn-check-updates")
                            .flex_shrink_0()
                            .px(px(9.0))
                            .py(px(3.0))
                            .rounded(px(5.0))
                            .bg(t.card_elevated)
                            .border_1()
                            .border_color(t.border)
                            .text_size(px(11.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.text_primary)
                            .hover(|s| s.bg(t.card_hover))
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.check_updates_manual(cx);
                            }))
                            .child(check_label),
                    ),
            )
    }
}

impl Render for MieruTokView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let is_ja = self.lang == Lang::Ja;

        let body: gpui::AnyElement = if self.report.is_none() {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(15.0))
                .text_color(t.text_muted)
                .child(if is_ja {
                    "ローカル設定（Rules / Skills / MCP）を高速スキャンしています..."
                } else {
                    "Scanning local agent configs (Rules / Skills / MCP)..."
                })
                .into_any_element()
        } else {
            match self.tab {
                ActiveTab::Overview => tabs::render_overview(self, cx).into_any_element(),
                ActiveTab::Audit => tabs::render_audit(self, cx).into_any_element(),
                ActiveTab::DietSimulator => {
                    tabs::render_diet_simulator(self, cx).into_any_element()
                }
                ActiveTab::Profiler => tabs::render_profiler(self, cx).into_any_element(),
                ActiveTab::PresetsCompare => {
                    tabs::render_presets_compare(self, cx).into_any_element()
                }
            }
        };

        div()
            .id("mierutok-root")
            .key_context("MieruTokRoot")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::on_toggle_palette))
            .on_action(cx.listener(|this, _: &SwitchTab1, _, cx| {
                this.on_switch_tab(ActiveTab::Overview, cx);
            }))
            .on_action(cx.listener(|this, _: &SwitchTab2, _, cx| {
                this.on_switch_tab(ActiveTab::Audit, cx);
            }))
            .on_action(cx.listener(|this, _: &SwitchTab3, _, cx| {
                this.on_switch_tab(ActiveTab::DietSimulator, cx);
            }))
            .on_action(cx.listener(|this, _: &SwitchTab4, _, cx| {
                this.on_switch_tab(ActiveTab::Profiler, cx);
            }))
            .on_action(cx.listener(|this, _: &SwitchTab5, _, cx| {
                this.on_switch_tab(ActiveTab::PresetsCompare, cx);
            }))
            .on_action(cx.listener(Self::on_trigger_rescan))
            .on_action(cx.listener(Self::on_focus_search))
            .on_action(cx.listener(Self::on_dismiss_overlay))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(t.bg)
            .text_color(t.text_primary)
            .font_family("Segoe UI")
            .child(self.render_header(cx))
            .when(self.config_change_detected, |el| {
                el.child(self.render_config_change_banner(cx))
            })
            .when_some(self.available_update.clone(), |el, info| {
                el.child(self.render_update_banner(&info, cx))
            })
            .when_some(self.toast.clone(), |el, toast| {
                let fg = if toast.is_error { t.danger } else { t.success };
                let bg = if toast.is_error {
                    t.danger_bg
                } else {
                    t.success_bg
                };
                el.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(12.0))
                        .px(px(18.0))
                        .py(px(8.0))
                        .bg(bg)
                        .border_b_1()
                        .border_color(fg)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(fg)
                                .child(toast.text),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .flex_shrink_0()
                                .when_some(toast.undo, |row, undo| {
                                    let bname = undo.backup_name.clone();
                                    row.child(
                                        div()
                                            .id("btn-toast-undo")
                                            .px(px(10.0))
                                            .py(px(4.0))
                                            .rounded(px(5.0))
                                            .bg(t.accent)
                                            .text_size(px(11.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(t.accent_text)
                                            .cursor_pointer()
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.undo_preset_apply(bname.clone(), cx);
                                            }))
                                            .child(undo.label),
                                    )
                                })
                                .child(
                                    div()
                                        .id("btn-toast-dismiss")
                                        .px(px(6.0))
                                        .py(px(2.0))
                                        .rounded(px(4.0))
                                        .text_size(px(11.0))
                                        .text_color(fg)
                                        .hover(|s| s.bg(t.card_hover))
                                        .cursor_pointer()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.dismiss_toast(cx);
                                        }))
                                        .child("×"),
                                ),
                        ),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .flex_col()
                    .child(body),
            )
            .child(self.render_footer(cx))
            .when_some(self.confirm_modal.clone(), |el, action| {
                el.child(self.render_confirm_modal(&action, cx))
            })
            .when(self.palette_open, |el| {
                el.child(self.render_command_palette(cx))
            })
    }
}

fn pick_default_compare_pair(
    snapshots: &[SnapshotMeta],
    prev_before: Option<String>,
    prev_after: Option<String>,
) -> (Option<String>, Option<String>) {
    let has = |label: &str| snapshots.iter().any(|s| s.label == label);
    if let (Some(b), Some(a)) = (&prev_before, &prev_after)
        && has(b)
        && (a == LIVE_AFTER_KEY || has(a))
    {
        return (prev_before, prev_after);
    }
    if has("before-dev") && has("after-env-slim") {
        return (
            Some("before-dev".to_string()),
            Some("after-env-slim".to_string()),
        );
    }
    if snapshots.len() >= 2 {
        return (
            Some(snapshots[snapshots.len() - 1].label.clone()),
            Some(snapshots[0].label.clone()),
        );
    }
    if let Some(first) = snapshots.first() {
        return (
            Some(first.label.clone()),
            Some(LIVE_AFTER_KEY.to_string()),
        );
    }
    (None, None)
}

fn input_placeholders(lang: Lang) -> (&'static str, &'static str, &'static str, &'static str) {
    match lang {
        Lang::Ja => (
            "名前・グループ・パスで検索...",
            "スナップショット名 (任意)",
            "カスタムプリセット名 (例: my-slim)",
            "コマンド・タブ・プリセットを検索...",
        ),
        Lang::En => (
            "Filter by name, group, or path...",
            "Snapshot label (optional)",
            "Custom preset name (e.g. my-slim)",
            "Search commands, tabs, or presets...",
        ),
    }
}

fn normalize_days(days: u32) -> u32 {
    match days {
        0 | 7 | 14 | 30 => days,
        _ => 14,
    }
}

fn open_path_in_browser(path: &Path) {
    open_path_async(path.to_path_buf());
}

/// Launches the OS default handler for a file/folder on a background thread so
/// Windows shell/COM message loops never re-enter GPUI's UI thread (`0xc0000409`).
fn open_path_async(path: PathBuf) {
    let _ = std::thread::Builder::new()
        .name("mierutok-open-path".into())
        .spawn(move || {
            #[cfg(target_os = "windows")]
            {
                use std::os::windows::process::CommandExt;
                const CREATE_NO_WINDOW: u32 = 0x0800_0000;
                let _ = Command::new("cmd")
                    .creation_flags(CREATE_NO_WINDOW)
                    .args(["/C", "start", "", &path.to_string_lossy()])
                    .spawn();
            }
            #[cfg(target_os = "macos")]
            {
                let _ = Command::new("open").arg(&path).spawn();
            }
            #[cfg(all(unix, not(target_os = "macos")))]
            {
                let _ = Command::new("xdg-open").arg(&path).spawn();
            }
        });
}
