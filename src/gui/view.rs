use crate::gui::search_input::{SearchInput, SearchInputEvent};
use crate::gui::tabs;
use crate::gui::theme::{Theme, ThemeMode};
use chrono::{DateTime, Utc};
use gpui::{
    App, ClipboardItem, Context, Entity, FontWeight, SharedString, Window, div, prelude::*, px,
};
use mierutok::core::compare::compare_snapshots_with_sessions;
use mierutok::core::models::{
    AgentKind, CombinedReport, CompareReport, CostCategory, Lang, PresetPlan,
};
use mierutok::core::prescribe::generate_prescriptions;
use mierutok::core::preset::{
    PresetsFile, apply_preset, list_backups, load_presets, ordered_preset_names, plan_preset,
    restore_backup,
};
use mierutok::core::profile::collect_session_first_turns;
use mierutok::core::redact::redact_path;
use mierutok::core::settings::{
    GuiSettings, SavedTab, SavedTheme, load_gui_settings, save_gui_settings,
};
use mierutok::core::snapshot::{SnapshotMeta, list_snapshots, load_snapshot, save_snapshot};
use mierutok::core::{ScanConfig, build_combined_report, default_state_dir, project_report};
use mierutok::render::html;
use mierutok::updater::{
    self, CURRENT_VERSION, CheckOutcome, UpdateError, UpdateInfo, current_epoch_secs,
    should_auto_check,
};
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveTab {
    Overview,
    Audit,
    Profiler,
    PresetsCompare,
}

impl From<SavedTab> for ActiveTab {
    fn from(value: SavedTab) -> Self {
        match value {
            SavedTab::Overview => Self::Overview,
            SavedTab::Audit => Self::Audit,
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

struct ConfirmedActionOutcome {
    message: String,
    undo_backup: Option<String>,
}

struct ScanBundle {
    raw_report: CombinedReport,
    presets: PresetsFile,
    snapshots: Vec<SnapshotMeta>,
    backups: Vec<String>,
    preset_plan: Option<PresetPlan>,
    session_first_turns: Vec<(DateTime<Utc>, u64)>,
    compare: Option<CompareReport>,
    before_label: Option<String>,
    after_label: Option<String>,
}

pub struct MieruTokView {
    pub tab: ActiveTab,
    pub lang: Lang,
    pub theme_mode: ThemeMode,
    pub theme: Theme,
    pub redact: bool,
    pub days: u32,
    pub home_dir: Option<PathBuf>,
    pub state_dir: PathBuf,
    pub settings: GuiSettings,

    // Async state flags
    pub is_loading: bool,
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

    // Audit & Overview UI state
    pub search_input: Entity<SearchInput>,
    pub snapshot_name_input: Entity<SearchInput>,
    pub filter_agent: Option<AgentKind>,
    pub filter_category: Option<CostCategory>,
    pub show_disabled: bool,
    pub issues_only: bool,
    pub show_all_warnings: bool,

    // Overlays / feedback
    pub confirm_modal: Option<ConfirmAction>,
    pub toast: Option<ToastMessage>,
    toast_seq: u64,
}

impl MieruTokView {
    pub fn new(_window: &mut Window, cx: &mut Context<Self>) -> Self {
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

        let (search_ph, snap_ph) = input_placeholders(lang);

        let search_input =
            cx.new(|cx| SearchInput::new("audit-search-input", search_ph, theme, cx));
        cx.subscribe(&search_input, |_this, _, ev: &SearchInputEvent, cx| {
            if matches!(ev, SearchInputEvent::Changed | SearchInputEvent::Submitted) {
                cx.notify();
            }
        })
        .detach();

        let snapshot_name_input =
            cx.new(|cx| SearchInput::new("snapshot-name-input", snap_ph, theme, cx));
        cx.subscribe(&snapshot_name_input, |this, _, ev: &SearchInputEvent, cx| {
            if matches!(ev, SearchInputEvent::Submitted) {
                this.save_current_snapshot(cx);
            } else {
                cx.notify();
            }
        })
        .detach();

        let mut view = Self {
            tab,
            lang,
            theme_mode,
            theme,
            redact,
            days,
            home_dir,
            state_dir,
            settings,
            is_loading: false,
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
            search_input,
            snapshot_name_input,
            filter_agent: None,
            filter_category: None,
            show_disabled: false,
            issues_only: false,
            show_all_warnings: false,
            confirm_modal: None,
            toast: None,
            toast_seq: 0,
        };
        view.start_scan(cx);
        view.maybe_auto_check_updates(cx);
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
    }

    pub fn set_tab(&mut self, tab: ActiveTab, cx: &mut Context<Self>) {
        if self.tab != tab {
            self.tab = tab;
            self.persist_settings();
            cx.notify();
        }
    }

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

    pub fn is_modal_blocking(&self) -> bool {
        self.confirm_modal.is_some() || self.is_dialog_open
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

    pub fn start_scan(&mut self, cx: &mut Context<Self>) {
        if self.is_loading {
            return;
        }
        self.is_loading = true;
        cx.notify();

        // Always scan unredacted into memory so toggling redact or language updates
        // instantaneously without re-parsing session logs.
        let cfg = self.make_raw_scan_config();
        let lang = self.lang;
        let state_dir = self.state_dir.clone();
        let selected_preset = self.selected_preset.clone();
        let prev_before = self.before_snapshot.clone();
        let prev_after = self.after_snapshot.clone();

        let (tx, rx) = async_channel::bounded::<ScanBundle>(1);
        let _ = std::thread::Builder::new()
            .name("mierutok-scan".into())
            .spawn(move || {
                let raw_report = build_combined_report(&cfg, lang);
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
                let session_first_turns = collect_session_first_turns(&cfg);

                let (before_label, after_label) =
                    pick_default_compare_pair(&snapshots, prev_before, prev_after);
                let compare = match (&before_label, &after_label) {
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

                let _ = tx.send_blocking(ScanBundle {
                    raw_report,
                    presets,
                    snapshots,
                    backups,
                    preset_plan,
                    session_first_turns,
                    compare,
                    before_label,
                    after_label,
                });
            });

        cx.spawn(async move |this, cx| {
            if let Ok(bundle) = rx.recv().await {
                let _ = this.update(cx, |view, cx| {
                    view.is_loading = false;
                    view.raw_report = Some(bundle.raw_report);
                    view.rebuild_projected_report();
                    view.presets = bundle.presets;
                    if !view.presets.presets.contains_key(&view.selected_preset)
                        && let Some((first_name, _)) =
                            ordered_preset_names(&view.presets).into_iter().next()
                    {
                        view.selected_preset = first_name;
                    }
                    view.snapshots = bundle.snapshots;
                    view.backups = bundle.backups;
                    if view.selected_backup.is_none()
                        || !view
                            .backups
                            .iter()
                            .any(|b| Some(b) == view.selected_backup.as_ref())
                    {
                        view.selected_backup = view.backups.first().cloned();
                    }
                    view.preset_plan = bundle.preset_plan;
                    view.session_first_turns = bundle.session_first_turns;
                    view.before_snapshot = bundle.before_label;
                    view.after_snapshot = bundle.after_label;
                    view.compare_report = bundle.compare;
                    cx.notify();
                });
            } else {
                let _ = this.update(cx, |view, cx| {
                    view.is_loading = false;
                    cx.notify();
                });
            }
        })
        .detach();
    }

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
                            view.start_scan(cx);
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
                        format!("直前のプリセット適用を取り消しました（復元: {restored}）")
                    } else {
                        format!("Reverted preset change (restored: {restored})")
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
                            view.start_scan(cx);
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
        if let Some(q) = query {
            self.search_input.update(cx, |i, cx| i.set_text(q, cx));
        } else {
            self.search_input.update(cx, |i, cx| i.clear(cx));
        }
        self.set_tab(ActiveTab::Audit, cx);
    }

    pub fn jump_to_profiler(&mut self, cx: &mut Context<Self>) {
        if self.is_modal_blocking() {
            return;
        }
        self.set_tab(ActiveTab::Profiler, cx);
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
        let target = PathBuf::from(&resolved);
        if !target.exists() {
            let msg = if self.lang == Lang::Ja {
                format!("対象パスが見つかりませんでした: {display_path}")
            } else {
                format!("Target path not found: {display_path}")
            };
            self.set_toast(msg, true, cx);
            return;
        }
        open_path_async(target);
        let shown = redact_path(Path::new(&resolved), self.home_dir.as_deref(), self.redact);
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
        let (tx, rx) = async_channel::bounded::<Result<CompareReport, String>>(1);
        let _ = std::thread::Builder::new()
            .name("mierutok-compare".into())
            .spawn(move || {
                let res = load_snapshot(&b, &state_dir).and_then(|sb| {
                    load_snapshot(&a, &state_dir)
                        .map(|sa| compare_snapshots_with_sessions(&sb, &sa, &sessions))
                });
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
        let (s_ph, snap_ph) = input_placeholders(self.lang);
        self.search_input
            .update(cx, |i, cx| i.set_placeholder(s_ph, cx));
        self.snapshot_name_input
            .update(cx, |i, cx| i.set_placeholder(snap_ph, cx));
        self.persist_settings();
        self.rebuild_projected_report();
        cx.notify();
    }

    pub fn toggle_theme(&mut self, cx: &mut Context<Self>) {
        self.theme_mode = self.theme_mode.toggle();
        self.theme = Theme::for_mode(self.theme_mode);
        let t = self.theme;
        self.search_input.update(cx, |i, cx| i.set_theme(t, cx));
        self.snapshot_name_input
            .update(cx, |i, cx| i.set_theme(t, cx));
        self.persist_settings();
        cx.notify();
    }

    pub fn toggle_redact(&mut self, cx: &mut Context<Self>) {
        self.redact = !self.redact;
        self.persist_settings();
        self.rebuild_projected_report();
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

    fn render_header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let is_ja = self.lang == Lang::Ja;
        let meta_label: SharedString = match &self.report {
            Some(r) => format!("{}d • {}ms", r.days, r.total_elapsed_ms).into(),
            None => if is_ja { "スキャン中..." } else { "Scanning..." }.into(),
        };

        let tabs_spec = [
            (ActiveTab::Overview, if is_ja { "概要" } else { "Overview" }),
            (ActiveTab::Audit, if is_ja { "固定費監査" } else { "Context Audit" }),
            (ActiveTab::Profiler, if is_ja { "セッション分析" } else { "Session Profiler" }),
            (
                ActiveTab::PresetsCompare,
                if is_ja { "プリセット・比較" } else { "Presets & Compare" },
            ),
        ];

        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .px(px(18.0))
            .py(px(10.0))
            .bg(t.bar_bg)
            .border_b_1()
            .border_color(t.border)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.0))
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
                            .text_size(px(16.0))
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
                            .bg(t.card_elevated)
                            .text_size(px(11.0))
                            .text_color(t.text_muted)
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
                        div()
                            .id(SharedString::from(format!("tab-{tab_id:?}")))
                            .flex_shrink_0()
                            .px(px(12.0))
                            .py(px(6.0))
                            .rounded(px(6.0))
                            .cursor_pointer()
                            .text_size(px(13.0))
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
                            .px(px(12.0))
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
                            .child(if self.is_loading {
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
            .px(px(9.0))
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

    fn render_confirm_modal(&self, action: &ConfirmAction, cx: &mut Context<Self>) -> impl IntoElement {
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
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .w(px(480.0))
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
        let state_display = redact_path(&self.state_dir, home.as_deref(), self.redact);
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
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.0))
                    .text_size(px(11.0))
                    .text_color(t.text_muted)
                    .child(format!("MieruTok v{CURRENT_VERSION}"))
                    .child("•")
                    .child(state_display),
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
                    "ローカル設定とセッションログをスキャンしています..."
                } else {
                    "Scanning local agent configs and session logs..."
                })
                .into_any_element()
        } else {
            match self.tab {
                ActiveTab::Overview => tabs::render_overview(self, cx).into_any_element(),
                ActiveTab::Audit => tabs::render_audit(self, cx).into_any_element(),
                ActiveTab::Profiler => tabs::render_profiler(self, cx).into_any_element(),
                ActiveTab::PresetsCompare => {
                    tabs::render_presets_compare(self, cx).into_any_element()
                }
            }
        };

        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(t.bg)
            .text_color(t.text_primary)
            .font_family("Segoe UI")
            .child(self.render_header(cx))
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
        && has(a)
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
        return (Some(first.label.clone()), Some(first.label.clone()));
    }
    (None, None)
}

fn input_placeholders(lang: Lang) -> (&'static str, &'static str) {
    match lang {
        Lang::Ja => ("名前・グループ・パスで検索...", "スナップショット名 (任意)"),
        Lang::En => ("Filter by name, group, or path...", "Snapshot label (optional)"),
    }
}

fn normalize_days(days: u32) -> u32 {
    match days {
        7 | 14 | 30 => days,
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
