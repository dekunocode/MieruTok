use crate::gui::search_input::{SearchInput, SearchInputEvent};
use crate::gui::tabs;
use crate::gui::theme::{Theme, ThemeMode};
use gpui::{App, Context, Entity, FontWeight, SharedString, Window, div, prelude::*, px};
use std::path::{Path, PathBuf};
use std::process::Command;
use tokenlens::core::compare::compare_snapshots;
use tokenlens::core::models::{AgentKind, CombinedReport, CompareReport, CostCategory, Lang, PresetPlan};
use tokenlens::core::preset::{PresetsFile, apply_preset, list_backups, load_presets, plan_preset, restore_backup};
use tokenlens::core::snapshot::{SnapshotMeta, list_snapshots, load_snapshot, save_snapshot};
use tokenlens::core::{ScanConfig, build_combined_report, default_state_dir};
use tokenlens::render::html;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveTab {
    Overview,
    Audit,
    Profiler,
    PresetsCompare,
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
pub struct ToastMessage {
    pub text: String,
    pub is_error: bool,
}

struct ScanBundle {
    report: CombinedReport,
    presets: PresetsFile,
    snapshots: Vec<SnapshotMeta>,
    backups: Vec<String>,
    preset_plan: Option<PresetPlan>,
    compare: Option<CompareReport>,
    before_label: Option<String>,
    after_label: Option<String>,
}

pub struct TokenLensView {
    pub tab: ActiveTab,
    pub lang: Lang,
    pub theme_mode: ThemeMode,
    pub theme: Theme,
    pub redact: bool,
    pub days: u32,
    pub state_dir: PathBuf,

    // Async state flags
    pub is_loading: bool,
    pub is_busy_action: bool,
    pub is_dialog_open: bool,

    // Loaded domain data
    pub report: Option<CombinedReport>,
    pub presets: PresetsFile,
    pub selected_preset: String,
    pub preset_plan: Option<PresetPlan>,
    pub backups: Vec<String>,
    pub selected_backup: Option<String>,
    pub snapshots: Vec<SnapshotMeta>,
    pub before_snapshot: Option<String>,
    pub after_snapshot: Option<String>,
    pub compare_report: Option<CompareReport>,
    pub last_exported_html: Option<PathBuf>,

    // Audit filters
    pub search_input: Entity<SearchInput>,
    pub snapshot_name_input: Entity<SearchInput>,
    pub filter_agent: Option<AgentKind>,
    pub filter_category: Option<CostCategory>,
    pub show_disabled: bool,
    pub issues_only: bool,

    // Overlays / feedback
    pub confirm_modal: Option<ConfirmAction>,
    pub toast: Option<ToastMessage>,
    toast_seq: u64,
}

impl TokenLensView {
    pub fn new(_window: &mut Window, cx: &mut Context<Self>) -> Self {
        let theme_mode = ThemeMode::Dark;
        let theme = Theme::for_mode(theme_mode);
        let lang = Lang::Ja;
        let state_dir = default_state_dir();

        let search_input = cx.new(|cx| {
            SearchInput::new(
                "audit-search-input",
                "名前・グループ・パスで検索...",
                theme,
                cx,
            )
        });
        cx.subscribe(&search_input, |_this, _, ev: &SearchInputEvent, cx| {
            if matches!(ev, SearchInputEvent::Changed | SearchInputEvent::Submitted) {
                cx.notify();
            }
        })
        .detach();

        let snapshot_name_input = cx.new(|cx| {
            SearchInput::new(
                "snapshot-name-input",
                "スナップショット名 (任意)",
                theme,
                cx,
            )
        });
        cx.subscribe(&snapshot_name_input, |this, _, ev: &SearchInputEvent, cx| {
            if matches!(ev, SearchInputEvent::Submitted) {
                this.save_current_snapshot(cx);
            } else {
                cx.notify();
            }
        })
        .detach();

        let mut view = Self {
            tab: ActiveTab::Overview,
            lang,
            theme_mode,
            theme,
            redact: true,
            days: 14,
            state_dir,
            is_loading: false,
            is_busy_action: false,
            is_dialog_open: false,
            report: None,
            presets: PresetsFile::built_in(),
            selected_preset: "minimal".to_string(),
            preset_plan: None,
            backups: Vec::new(),
            selected_backup: None,
            snapshots: Vec::new(),
            before_snapshot: None,
            after_snapshot: None,
            compare_report: None,
            last_exported_html: None,
            search_input,
            snapshot_name_input,
            filter_agent: None,
            filter_category: None,
            show_disabled: false,
            issues_only: false,
            confirm_modal: None,
            toast: None,
            toast_seq: 0,
        };
        view.start_scan(cx);
        view
    }

    pub fn is_modal_blocking(&self) -> bool {
        self.confirm_modal.is_some() || self.is_dialog_open
    }

    fn make_scan_config(&self) -> ScanConfig {
        let mut cfg = ScanConfig::detect(self.days, self.redact);
        cfg.state_dir = Some(self.state_dir.clone());
        cfg
    }

    pub fn start_scan(&mut self, cx: &mut Context<Self>) {
        if self.is_loading {
            return;
        }
        self.is_loading = true;
        cx.notify();

        let cfg = self.make_scan_config();
        let lang = self.lang;
        let state_dir = self.state_dir.clone();
        let selected_preset = self.selected_preset.clone();
        let prev_before = self.before_snapshot.clone();
        let prev_after = self.after_snapshot.clone();

        let (tx, rx) = async_channel::bounded::<ScanBundle>(1);
        let _ = std::thread::Builder::new()
            .name("tokenlens-scan".into())
            .spawn(move || {
                let report = build_combined_report(&cfg, lang);
                let presets = load_presets(&state_dir).unwrap_or_else(|_| PresetsFile::built_in());
                let snapshots = list_snapshots(&state_dir);
                let backups = list_backups(&state_dir);
                let preset_plan = plan_preset(&cfg, &state_dir, &selected_preset).ok();

                let (before_label, after_label) =
                    pick_default_compare_pair(&snapshots, prev_before, prev_after);
                let compare = match (&before_label, &after_label) {
                    (Some(b), Some(a)) => {
                        match (load_snapshot(b, &state_dir), load_snapshot(a, &state_dir)) {
                            (Ok(sb), Ok(sa)) => Some(compare_snapshots(&sb, &sa)),
                            _ => None,
                        }
                    }
                    _ => None,
                };

                let _ = tx.send_blocking(ScanBundle {
                    report,
                    presets,
                    snapshots,
                    backups,
                    preset_plan,
                    compare,
                    before_label,
                    after_label,
                });
            });

        cx.spawn(async move |this, cx| {
            if let Ok(bundle) = rx.recv().await {
                let _ = this.update(cx, |view, cx| {
                    view.is_loading = false;
                    view.report = Some(bundle.report);
                    view.presets = bundle.presets;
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
            .name("tokenlens-plan".into())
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
        let (tx, rx) = async_channel::bounded::<Result<String, String>>(1);

        let _ = std::thread::Builder::new()
            .name("tokenlens-apply".into())
            .spawn(move || {
                let res = match action {
                    ConfirmAction::ApplyPreset { preset_name, .. } => {
                        apply_preset(&cfg, &state_dir, &preset_name, false).map(|r| {
                            let bname = r.backup_name.unwrap_or_default();
                            if lang == Lang::Ja {
                                format!(
                                    "プリセット '{preset_name}' を適用しました（{}件変更 / バックアップ: {bname}）",
                                    r.applied_changes
                                )
                            } else {
                                format!(
                                    "Applied preset '{preset_name}' ({} changes / backup: {bname})",
                                    r.applied_changes
                                )
                            }
                        })
                    }
                    ConfirmAction::RestoreBackup { backup_name } => {
                        restore_backup(&cfg, &state_dir, Some(&backup_name)).map(|restored| {
                            if lang == Lang::Ja {
                                format!("バックアップ '{restored}' から設定を復元しました")
                            } else {
                                format!("Restored configuration from '{restored}'")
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
            .name("tokenlens-snapshot".into())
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
        let (tx, rx) = async_channel::bounded::<Result<CompareReport, String>>(1);
        let _ = std::thread::Builder::new()
            .name("tokenlens-compare".into())
            .spawn(move || {
                let res = load_snapshot(&b, &state_dir).and_then(|sb| {
                    load_snapshot(&a, &state_dir).map(|sa| compare_snapshots(&sb, &sa))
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
            "tokenlens-diff.html"
        } else {
            "tokenlens-report.html"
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
        let (s_ph, snap_ph) = match self.lang {
            Lang::Ja => ("名前・グループ・パスで検索...", "スナップショット名 (任意)"),
            Lang::En => ("Filter by name, group, or path...", "Snapshot label (optional)"),
        };
        self.search_input.update(cx, |i, cx| i.set_placeholder(s_ph, cx));
        self.snapshot_name_input
            .update(cx, |i, cx| i.set_placeholder(snap_ph, cx));
        self.start_scan(cx);
    }

    pub fn toggle_theme(&mut self, cx: &mut Context<Self>) {
        self.theme_mode = self.theme_mode.toggle();
        self.theme = Theme::for_mode(self.theme_mode);
        let t = self.theme;
        self.search_input.update(cx, |i, cx| i.set_theme(t, cx));
        self.snapshot_name_input.update(cx, |i, cx| i.set_theme(t, cx));
        cx.notify();
    }

    pub fn toggle_redact(&mut self, cx: &mut Context<Self>) {
        self.redact = !self.redact;
        self.start_scan(cx);
    }

    pub fn set_days(&mut self, days: u32, cx: &mut Context<Self>) {
        if self.days != days {
            self.days = days;
            self.start_scan(cx);
        }
    }

    fn set_toast(&mut self, text: String, is_error: bool, cx: &mut Context<Self>) {
        self.toast_seq = self.toast_seq.wrapping_add(1);
        let seq = self.toast_seq;
        self.toast = Some(ToastMessage { text, is_error });
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(4))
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
                            .child("TokenLens"),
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
                                    this.tab = tab_id;
                                    cx.notify();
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
}

impl Render for TokenLensView {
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
            .when_some(self.toast.clone(), |el, toast| {
                el.child(
                    div()
                        .px(px(18.0))
                        .py(px(8.0))
                        .bg(if toast.is_error {
                            t.danger_bg
                        } else {
                            t.success_bg
                        })
                        .border_b_1()
                        .border_color(if toast.is_error { t.danger } else { t.success })
                        .text_size(px(12.0))
                        .text_color(if toast.is_error { t.danger } else { t.success })
                        .child(toast.text),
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

fn open_path_in_browser(path: &Path) {
    #[cfg(target_os = "windows")]
    {
        let _ = Command::new("cmd")
            .args(["/C", "start", "", &path.to_string_lossy()])
            .spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = Command::new("open").arg(path).spawn();
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = Command::new("xdg-open").arg(path).spawn();
    }
}
