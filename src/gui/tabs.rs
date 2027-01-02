use crate::gui::theme::Theme;
use crate::gui::view::MieruTokView;
use gpui::{
    Context, FontWeight, Hsla, MouseButton, SharedString, div, prelude::*, px, uniform_list,
};
use mierutok::core::audit::{AuditSortColumn, AuditSortDir};
use mierutok::core::compare::LIVE_AFTER_KEY;
use mierutok::core::health::{HealthGrade, evaluate_health};
use mierutok::core::models::{
    AgentKind, AuditReport, CostCategory, FirstTurnCompare, GroupCostSummary, Lang, MetricDelta,
    Severity,
};
use mierutok::core::prescribe::fmt_num;
use mierutok::core::preset::ordered_preset_names;
use mierutok::core::profile::{baseline_ratio, map_snapshot_markers};
use mierutok::core::simulator::{ScanPhase, SimFilter, SimToggleKind, evaluate_simulation};
use mierutok::render::terminal::{fmt_compact_k, fmt_signed};
use std::collections::BTreeMap;

// ============================================================================
// Tab 1: Overview
// ============================================================================
pub fn render_overview(view: &MieruTokView, cx: &mut Context<MieruTokView>) -> impl IntoElement {
    let t = view.theme;
    let is_ja = view.lang == Lang::Ja;
    let report = view.report.as_ref().expect("report checked by caller");
    let audit = &report.audit;
    let prof = &report.profile;
    let health = evaluate_health(audit, prof, view.lang);
    let has_warnings = !audit.warnings.is_empty() || prof.parse_warnings > 0;
    let show_onboarding = !view.settings.onboarding_dismissed;
    let is_empty_env = audit.items.is_empty();
    let days_label = if prof.days == 0 {
        if is_ja { "全期間".to_string() } else { "All".to_string() }
    } else {
        format!("{}d", prof.days)
    };

    div()
        .id("tab-scroll-overview")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .p(px(18.0))
        .flex()
        .flex_col()
        .gap(px(16.0))
        // Optional First-Run Onboarding Guide (dismissible, persisted in settings.json)
        .when(show_onboarding, |el| {
            el.child(render_onboarding_card(
                t,
                audit.by_agent.len(),
                view.snapshots.len(),
                is_ja,
                cx,
            ))
        })
        // Empty environment notice when zero agent configs were detected
        .when(is_empty_env, |el| {
            el.child(render_empty_env_card(t, is_ja, cx))
        })
        // Row 0: Fixed-Cost X-Ray Health Bar
        .child(render_health_xray_card(t, &health, view.lang, view.redact, cx))
        // Optional Warnings Banner (audit.warnings + profile.parse_warnings)
        .when(has_warnings, |el| {
            el.child(render_warnings_banner(
                t,
                &audit.warnings,
                prof.parse_warnings,
                view.show_all_warnings,
                is_ja,
                cx,
            ))
        })
        // Row 1: 4 KPI Cards
        .child(
            div()
                .flex()
                .flex_row()
                .gap(px(12.0))
                .child(kpi_card(
                    t,
                    if is_ja { "毎ターン確定固定費" } else { "Per-Turn Fixed Cost" },
                    format!("~{} tok", fmt_num(audit.total_estimated_tokens)),
                    format!(
                        "{} active / {} off • Eager {}t",
                        audit.active_items,
                        audit.disabled_items,
                        fmt_num(audit.eager_mcp_tokens)
                    ),
                    t.accent,
                ))
                .child(kpi_card(
                    t,
                    if is_ja { "Lazy 展開ポテンシャル" } else { "Lazy Potential" },
                    format!("{} tok", fmt_num(audit.total_lazy_potential_tokens)),
                    format!(
                        "Lazy catalog: {} tok",
                        fmt_num(audit.lazy_mcp_catalog_tokens)
                    ),
                    t.warning,
                ))
                .child(kpi_card(
                    t,
                    if is_ja {
                        "キャッシュヒット率"
                    } else {
                        "Cache Hit Rate"
                    },
                    if view.scan_phase.is_profiling() && prof.totals.turns == 0 {
                        if is_ja { "解析中...".to_string() } else { "Profiling...".to_string() }
                    } else {
                        format!("{:.1}%", prof.cache_hit_rate)
                    },
                    if let ScanPhase::ScanningProfile { scanned, total } = view.scan_phase {
                        if total > 0 {
                            if is_ja {
                                format!("バックグラウンド解析中 {scanned}/{total}...")
                            } else {
                                format!("Profiling sessions {scanned}/{total}...")
                            }
                        } else if is_ja {
                            "セッションログを非同期解析中...".to_string()
                        } else {
                            "Profiling session logs...".to_string()
                        }
                    } else {
                        format!(
                            "{days_label} • {} sessions / {} turns",
                            prof.sessions_in_window,
                            fmt_num(prof.totals.turns)
                        )
                    },
                    t.success,
                ))
                .child(kpi_card(
                    t,
                    if is_ja {
                        "キャッシュ失効再課金"
                    } else {
                        "Cache Expiry Re-billed"
                    },
                    format!("{} tok", fmt_num(prof.total_recharged_tokens)),
                    format!(
                        "{} events • {} dup / {} long desc",
                        prof.cache_expiries.len(),
                        audit.duplicate_skills.len(),
                        audit.long_description_skills.len()
                    ),
                    if prof.total_recharged_tokens > 0 {
                        t.danger
                    } else {
                        t.success
                    },
                )),
        )
        // Row 2: Horizontal Bar Charts (By Agent & By Category)
        .child(
            div()
                .flex()
                .flex_row()
                .gap(px(12.0))
                .child(bar_chart_card(
                    t,
                    if is_ja { "エージェント別 固定費" } else { "Fixed Cost by Agent" },
                    &audit.by_agent,
                    audit.total_estimated_tokens,
                    t.accent,
                ))
                .child(bar_chart_card(
                    t,
                    if is_ja { "カテゴリ別 固定費" } else { "Fixed Cost by Category" },
                    &audit.by_category,
                    audit.total_estimated_tokens,
                    t.success,
                )),
        )
        // Row 2.5: Fixed Cost by Plugin (clickable to filter Audit)
        .child(render_plugin_breakdown_card(
            t,
            &audit.by_plugin,
            audit.total_estimated_tokens,
            is_ja,
            cx,
        ))
        // Row 3: Diet Prescriptions TOP List with Direct Action Buttons
        .child(
            card(t)
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(section_title(
                    t,
                    if is_ja {
                        "ダイエット処方箋 TOP リスト"
                    } else {
                        "Top Diet Prescriptions"
                    },
                ))
                .children(if report.prescriptions.is_empty() {
                    vec![
                        div()
                            .text_size(px(13.0))
                            .text_color(t.text_muted)
                            .child(if is_ja {
                                "大きなボトルネックは検出されませんでした。"
                            } else {
                                "No major bottlenecks detected."
                            })
                            .into_any_element(),
                    ]
                } else {
                    report
                        .prescriptions
                        .iter()
                        .take(8)
                        .enumerate()
                        .map(|(idx, rx)| {
                            let (sev_fg, sev_bg) = match rx.severity {
                                Severity::High => (t.danger, t.danger_bg),
                                Severity::Medium => (t.warning, t.warning_bg),
                                Severity::Low => (t.accent, t.accent_soft),
                            };
                            let mut action_btns: Vec<gpui::AnyElement> = Vec::new();

                            if let Some(preset_name) = rx.suggested_preset.clone() {
                                let label = if is_ja {
                                    format!("'{preset_name}' で試算")
                                } else {
                                    format!("Preview '{preset_name}'")
                                };
                                let pname = preset_name.clone();
                                action_btns.push(
                                    rx_action_btn(
                                        t,
                                        SharedString::from(format!("rx-preset-{idx}")),
                                        label,
                                        true,
                                        cx.listener(move |this, _, _, cx| {
                                            this.jump_to_preset_dry_run(pname.clone(), cx);
                                        }),
                                    )
                                    .into_any_element(),
                                );
                            }

                            match rx.category.as_str() {
                                "duplicate_skills" | "long_skill_desc" => {
                                    let label = if is_ja {
                                        "Audit で問題スキルを絞り込む".to_string()
                                    } else {
                                        "Filter Issues in Audit".to_string()
                                    };
                                    action_btns.push(
                                        rx_action_btn(
                                            t,
                                            SharedString::from(format!("rx-audit-{idx}")),
                                            label,
                                            false,
                                            cx.listener(|this, _, _, cx| {
                                                this.jump_to_audit_filter(
                                                    Some(CostCategory::Skill),
                                                    None,
                                                    true,
                                                    cx,
                                                );
                                            }),
                                        )
                                        .into_any_element(),
                                    );
                                }
                                "rules" | "mcp" | "unused_skills" => {
                                    let cat = match rx.category.as_str() {
                                        "rules" => Some(CostCategory::Rule),
                                        "mcp" => Some(CostCategory::Mcp),
                                        "unused_skills" => Some(CostCategory::Skill),
                                        _ => None,
                                    };
                                    let query = rx.filter_query.clone();
                                    let label = if is_ja {
                                        "Audit で絞り込む".to_string()
                                    } else {
                                        "View in Audit".to_string()
                                    };
                                    action_btns.push(
                                        rx_action_btn(
                                            t,
                                            SharedString::from(format!("rx-audit-{idx}")),
                                            label,
                                            false,
                                            cx.listener(move |this, _, _, cx| {
                                                this.jump_to_audit_filter(
                                                    cat,
                                                    query.clone(),
                                                    false,
                                                    cx,
                                                );
                                            }),
                                        )
                                        .into_any_element(),
                                    );
                                }
                                "cache" | "tools" => {
                                    let label = if is_ja {
                                        "Profiler で詳細確認".to_string()
                                    } else {
                                        "Open in Profiler".to_string()
                                    };
                                    action_btns.push(
                                        rx_action_btn(
                                            t,
                                            SharedString::from(format!("rx-prof-{idx}")),
                                            label,
                                            true,
                                            cx.listener(|this, _, _, cx| {
                                                this.jump_to_profiler(cx);
                                            }),
                                        )
                                        .into_any_element(),
                                    );
                                }
                                _ => {}
                            }

                            if let Some(target_path) = rx.target_path.clone() {
                                let rx_id = rx.id.clone();
                                let label = if is_ja {
                                    "対象ファイルを開く".to_string()
                                } else {
                                    "Open File".to_string()
                                };
                                action_btns.push(
                                    rx_action_btn(
                                        t,
                                        SharedString::from(format!("rx-open-{idx}")),
                                        label,
                                        false,
                                        cx.listener(move |this, _, _, cx| {
                                            this.open_target_path(
                                                Some(rx_id.as_str()),
                                                &target_path,
                                                cx,
                                            );
                                        }),
                                    )
                                    .into_any_element(),
                                );
                            }

                            if let Some(cli_cmd) = rx.cli_command.clone() {
                                let label = if is_ja {
                                    "コマンドコピー".to_string()
                                } else {
                                    "Copy CLI".to_string()
                                };
                                action_btns.push(
                                    rx_action_btn(
                                        t,
                                        SharedString::from(format!("rx-copy-{idx}")),
                                        label,
                                        false,
                                        cx.listener(move |this, _, _, cx| {
                                            this.copy_command_to_clipboard(cli_cmd.clone(), cx);
                                        }),
                                    )
                                    .into_any_element(),
                                );
                            }

                            div()
                                .p(px(12.0))
                                .rounded(px(8.0))
                                .bg(t.card_elevated)
                                .border_1()
                                .border_color(t.border_subtle)
                                .flex()
                                .flex_col()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(8.0))
                                        .child(pill_badge(
                                            rx.severity.label(view.lang).to_string(),
                                            sev_fg,
                                            sev_bg,
                                        ))
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .text_size(px(13.0))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(t.text_primary)
                                                .child(rx.title.clone()),
                                        )
                                        .when(rx.estimated_impact_tokens > 0, |el| {
                                            el.child(pill_badge(
                                                if is_ja {
                                                    format!(
                                                        "影響 ~{} tok",
                                                        fmt_compact_k(rx.estimated_impact_tokens)
                                                    )
                                                } else {
                                                    format!(
                                                        "~{} tok impact",
                                                        fmt_compact_k(rx.estimated_impact_tokens)
                                                    )
                                                },
                                                t.text_secondary,
                                                t.card_bg,
                                            ))
                                        }),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(t.text_muted)
                                        .child(rx.detail.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(t.text_secondary)
                                        .child(format!("→ {}", rx.action)),
                                )
                                .when(!action_btns.is_empty(), |el| {
                                    el.child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .flex_wrap()
                                            .items_center()
                                            .gap(px(6.0))
                                            .pt(px(2.0))
                                            .children(action_btns),
                                    )
                                })
                                .into_any_element()
                        })
                        .collect()
                }),
        )
}

fn render_onboarding_card(
    t: Theme,
    detected_agents: usize,
    snapshot_count: usize,
    is_ja: bool,
    cx: &mut Context<MieruTokView>,
) -> impl IntoElement {
    div()
        .p(px(14.0))
        .rounded(px(10.0))
        .bg(t.accent_soft)
        .border_1()
        .border_color(t.accent_border)
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(pill_badge(
                            if is_ja { "3秒ガイド" } else { "Quick Start" }.to_string(),
                            t.accent_text,
                            t.accent,
                        ))
                        .child(
                            div()
                                .text_size(px(13.5))
                                .font_weight(FontWeight::BOLD)
                                .text_color(t.text_primary)
                                .child(if is_ja {
                                    "MieruTok の使い方 — AI エージェントの毎ターン固定費を安全にダイエット"
                                } else {
                                    "How to use MieruTok — Safely trim AI coding agent fixed token overhead"
                                }),
                        )
                        .child(pill_badge(
                            if is_ja {
                                format!("検出エージェント {detected_agents} • スナップショット {snapshot_count}")
                            } else {
                                format!("{detected_agents} agents • {snapshot_count} snapshots")
                            },
                            t.text_secondary,
                            t.card_bg,
                        )),
                )
                .child(
                    div()
                        .id("btn-onboarding-dismiss")
                        .flex_shrink_0()
                        .px(px(10.0))
                        .py(px(4.0))
                        .rounded(px(5.0))
                        .bg(t.card_bg)
                        .border_1()
                        .border_color(t.border)
                        .text_size(px(11.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.text_secondary)
                        .hover(|s| s.bg(t.card_hover))
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.dismiss_onboarding(cx);
                        }))
                        .child(if is_ja { "閉じる（今後表示しない）" } else { "Got it (Don't show again)" }),
                ),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .gap(px(10.0))
                .child(onboarding_step_box(
                    t,
                    "1",
                    if is_ja { "固定費レントゲンを確認" } else { "Inspect Fixed-Cost X-Ray" },
                    if is_ja {
                        "下のヘルスバーと処方箋で、重い MCP・重複スキル・長文ルールを 3 秒で特定します。"
                    } else {
                        "Spot heavy MCPs, duplicate skills, and bloated rules in 3 seconds from the health bar."
                    },
                ))
                .child(onboarding_step_box(
                    t,
                    "2",
                    if is_ja { "ダイエット試算で安全に削る" } else { "Simulate & Trim Safely" },
                    if is_ja {
                        "「ダイエット試算」で仮 ON/OFF を試し、自動バックアップ＋1クリック Undo 付きで適用できます。"
                    } else {
                        "Toggle items in Diet Simulator and apply with automatic backups plus 1-click Undo."
                    },
                ))
                .child(onboarding_step_box(
                    t,
                    "3",
                    if is_ja { "比較・診断カードで共有" } else { "Compare & Share X-Ray Card" },
                    if is_ja {
                        "スナップショットと現在値をライブ比較し、匿名化連動の PNG / Markdown 診断カードを出力できます。"
                    } else {
                        "Compare snapshots against Live state and export anonymized PNG / Markdown X-Ray cards."
                    },
                )),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(rx_action_btn(
                    t,
                    SharedString::from("btn-onboard-sim"),
                    if is_ja { "ダイエット試算を開く" } else { "Open Diet Simulator" }.to_string(),
                    true,
                    cx.listener(|this, _, _, cx| {
                        this.jump_to_diet_simulator(cx);
                    }),
                ))
                .when(snapshot_count == 0, |row| {
                    row.child(rx_action_btn(
                        t,
                        SharedString::from("btn-onboard-snap"),
                        if is_ja {
                            "現在の状態を最初のスナップショット保存"
                        } else {
                            "Save First Snapshot Now"
                        }
                        .to_string(),
                        false,
                        cx.listener(|this, _, _, cx| {
                            this.save_current_snapshot(cx);
                        }),
                    ))
                })
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(t.text_muted)
                        .child(if is_ja {
                            "ヒント: Ctrl+K でコマンドパレット、Ctrl+1〜5 でタブ切替ができます"
                        } else {
                            "Tip: Press Ctrl+K for Command Palette, Ctrl+1..5 to switch tabs"
                        }),
                ),
        )
}

fn onboarding_step_box(
    t: Theme,
    num: &'static str,
    title: &'static str,
    desc: &'static str,
) -> impl IntoElement {
    div()
        .flex_1()
        .min_w_0()
        .p(px(10.0))
        .rounded(px(8.0))
        .bg(t.card_bg)
        .border_1()
        .border_color(t.border_subtle)
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .child(
                    div()
                        .w(px(18.0))
                        .h(px(18.0))
                        .flex_shrink_0()
                        .rounded(px(9.0))
                        .bg(t.accent_soft)
                        .border_1()
                        .border_color(t.accent_border)
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(10.5))
                        .font_weight(FontWeight::BOLD)
                        .text_color(t.accent)
                        .child(num),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(t.text_primary)
                        .child(title),
                ),
        )
        .child(
            div()
                .text_size(px(11.0))
                .text_color(t.text_secondary)
                .child(desc),
        )
}

fn render_empty_env_card(
    t: Theme,
    is_ja: bool,
    cx: &mut Context<MieruTokView>,
) -> impl IntoElement {
    card(t)
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(section_title(
                    t,
                    if is_ja {
                        "ローカルの AI エージェント設定がまだ検出されていません"
                    } else {
                        "No local AI coding agent configs detected yet"
                    },
                ))
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(t.text_muted)
                        .child(if is_ja {
                            "MieruTok は ~/.gemini（Antigravity）、~/.codex（Codex）、~/.claude（Claude Code）配下のルール・スキル・MCP・セッションログを 100% ローカルで解析します。"
                        } else {
                            "MieruTok scans ~/.gemini (Antigravity), ~/.codex (Codex), and ~/.claude (Claude Code) locally with zero network telemetry."
                        }),
                ),
        )
        .child(rx_action_btn(
            t,
            SharedString::from("btn-empty-rescan"),
            if is_ja { "再スキャン" } else { "Rescan" }.to_string(),
            true,
            cx.listener(|this, _, _, cx| {
                this.start_scan(cx);
            }),
        ))
}

fn render_health_xray_card(
    t: Theme,
    health: &mierutok::core::health::HealthSummary,
    lang: Lang,
    redact: bool,
    cx: &mut Context<MieruTokView>,
) -> impl IntoElement {
    let is_ja = lang == Lang::Ja;
    let (grade_fg, grade_bg) = match health.grade {
        HealthGrade::S => (t.success, t.success_bg),
        HealthGrade::A => (t.accent, t.accent_soft),
        HealthGrade::B | HealthGrade::C => (t.warning, t.warning_bg),
        HealthGrade::D => (t.danger, t.danger_bg),
    };

    let seg = &health.segments;
    let seg_specs: [(&str, u64, Hsla); 5] = [
        ("Rules", seg.rules_tokens, t.accent),
        (
            if is_ja { "スキル" } else { "Skills" },
            seg.skills_tokens,
            t.purple,
        ),
        ("Eager MCP", seg.eager_mcp_tokens, t.warning),
        (
            if is_ja { "Lazy カタログ" } else { "Lazy Catalog" },
            seg.lazy_catalog_tokens,
            t.success,
        ),
        (
            if is_ja { "その他" } else { "Other" },
            seg.other_tokens,
            t.text_muted,
        ),
    ];

    let ctx_denom = health.context_window_tokens.max(1) as f32;
    let comp_denom = seg.total().max(1) as f32;

    let savable_headline = if health.savable_tokens > 0 {
        format!(
            "-{} tok (-{:.0}%)",
            fmt_num(health.savable_tokens),
            health.savable_pct
        )
    } else if is_ja {
        "削減余地なし".to_string()
    } else {
        "Already lean".to_string()
    };

    let savable_sub = if health.savable_tokens > 0 {
        if is_ja {
            format!(
                "月間削減目安: -${:.2} (約 -¥{})",
                health.cost.savable_monthly_usd,
                fmt_num(health.cost.savable_monthly_jpy.round() as u64)
            )
        } else {
            format!(
                "Est. savings: -${:.2}/mo (~-¥{})",
                health.cost.savable_monthly_usd,
                fmt_num(health.cost.savable_monthly_jpy.round() as u64)
            )
        }
    } else if is_ja {
        "大きなムダは見つかっていません".to_string()
    } else {
        "No obvious fixed-cost waste found".to_string()
    };

    let monthly_headline = format!(
        "${:.2} / ¥{}",
        health.cost.monthly_usd,
        fmt_num(health.cost.monthly_jpy.round() as u64)
    );
    let monthly_sub = if is_ja {
        format!(
            "月間固定費 約 {} tok",
            fmt_compact_k(health.cost.monthly_tokens)
        )
    } else {
        format!(
            "~{} fixed tok/month",
            fmt_compact_k(health.cost.monthly_tokens)
        )
    };

    card(t)
        .flex()
        .flex_col()
        .gap(px(12.0))
        // Top Header: Grade + Title + Diagnosis + Right Callouts
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(14.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(12.0))
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .w(px(54.0))
                                .h(px(54.0))
                                .flex_shrink_0()
                                .rounded(px(10.0))
                                .bg(grade_bg)
                                .border_1()
                                .border_color(grade_fg)
                                .flex()
                                .flex_col()
                                .items_center()
                                .justify_center()
                                .child(
                                    div()
                                        .text_size(px(22.0))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(grade_fg)
                                        .child(health.grade.as_str()),
                                )
                                .child(
                                    div()
                                        .text_size(px(9.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(grade_fg)
                                        .child(health.grade.label(lang)),
                                ),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(3.0))
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .flex_wrap()
                                        .items_center()
                                        .gap(px(8.0))
                                        .child(section_title(
                                            t,
                                            if is_ja {
                                                "固定費レントゲン・ヘルスバー"
                                            } else {
                                                "Fixed-Cost X-Ray Health Bar"
                                            },
                                        ))
                                        .child(pill_badge(
                                            format!(
                                                "{} / {} tok ({:.1}%)",
                                                fmt_num(health.total_fixed_tokens),
                                                fmt_compact_k(health.context_window_tokens),
                                                health.context_pct
                                            ),
                                            grade_fg,
                                            grade_bg,
                                        ))
                                        .child(
                                            div()
                                                .id("btn-xray-open-sim")
                                                .flex_shrink_0()
                                                .px(px(9.0))
                                                .py(px(3.0))
                                                .rounded(px(999.0))
                                                .bg(t.accent_soft)
                                                .border_1()
                                                .border_color(t.accent_border)
                                                .text_size(px(10.5))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(t.accent)
                                                .hover(|s| s.bg(t.card_hover))
                                                .cursor_pointer()
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.jump_to_diet_simulator(cx);
                                                }))
                                                .child(if is_ja {
                                                    "ダイエット試算 →"
                                                } else {
                                                    "Diet Simulator →"
                                                }),
                                        )
                                        .child(
                                            div()
                                                .id("btn-xray-save-png")
                                                .flex_shrink_0()
                                                .px(px(9.0))
                                                .py(px(3.0))
                                                .rounded(px(999.0))
                                                .bg(t.card_elevated)
                                                .border_1()
                                                .border_color(t.border)
                                                .text_size(px(10.5))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(t.text_primary)
                                                .hover(|s| s.bg(t.card_hover))
                                                .cursor_pointer()
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.save_diagnosis_card_png_dialog(cx);
                                                }))
                                                .child(if is_ja {
                                                    if redact {
                                                        "診断カード PNG (匿名)"
                                                    } else {
                                                        "診断カード PNG"
                                                    }
                                                } else if redact {
                                                    "Save Card PNG (Redacted)"
                                                } else {
                                                    "Save Card PNG"
                                                }),
                                        )
                                        .child(
                                            div()
                                                .id("btn-xray-copy-md")
                                                .flex_shrink_0()
                                                .px(px(9.0))
                                                .py(px(3.0))
                                                .rounded(px(999.0))
                                                .bg(t.card_elevated)
                                                .border_1()
                                                .border_color(t.border)
                                                .text_size(px(10.5))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(t.text_secondary)
                                                .hover(|s| s.bg(t.card_hover))
                                                .cursor_pointer()
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.copy_diagnosis_card_markdown(cx);
                                                }))
                                                .child(if is_ja {
                                                    "Markdown コピー"
                                                } else {
                                                    "Copy Markdown"
                                                }),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(t.text_secondary)
                                        .child(health.diagnosis.clone()),
                                ),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(10.0))
                        .flex_shrink_0()
                        .child(
                            div()
                                .px(px(12.0))
                                .py(px(8.0))
                                .rounded(px(8.0))
                                .bg(if health.savable_tokens > 0 {
                                    t.success_bg
                                } else {
                                    t.card_elevated
                                })
                                .border_1()
                                .border_color(if health.savable_tokens > 0 {
                                    t.success
                                } else {
                                    t.border_subtle
                                })
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .text_size(px(10.0))
                                        .text_color(t.text_muted)
                                        .child(if is_ja {
                                            "今すぐ削れる推定余地"
                                        } else {
                                            "Est. Immediate Savings"
                                        }),
                                )
                                .child(
                                    div()
                                        .text_size(px(15.0))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(if health.savable_tokens > 0 {
                                            t.success
                                        } else {
                                            t.text_secondary
                                        })
                                        .child(savable_headline),
                                )
                                .child(
                                    div()
                                        .text_size(px(10.0))
                                        .text_color(t.text_secondary)
                                        .child(savable_sub),
                                ),
                        )
                        .child(
                            div()
                                .px(px(12.0))
                                .py(px(8.0))
                                .rounded(px(8.0))
                                .bg(t.card_elevated)
                                .border_1()
                                .border_color(t.border_subtle)
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .text_size(px(10.0))
                                        .text_color(t.text_muted)
                                        .child(if is_ja {
                                            "月間固定費コスト目安"
                                        } else {
                                            "Est. Monthly Fixed Cost"
                                        }),
                                )
                                .child(
                                    div()
                                        .text_size(px(15.0))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(t.text_primary)
                                        .child(monthly_headline),
                                )
                                .child(
                                    div()
                                        .text_size(px(10.0))
                                        .text_color(t.text_muted)
                                        .child(monthly_sub),
                                ),
                        ),
                ),
        )
        // Bar 1: Context Window Proportional Bar (against 200k window)
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .text_size(px(11.0))
                        .text_color(t.text_muted)
                        .child(if is_ja {
                            "コンテキスト枠占有率 (200k 基準)"
                        } else {
                            "Context Window Occupancy (200k ref.)"
                        })
                        .child(format!(
                            "{:.1}% used • {} free",
                            health.context_pct,
                            fmt_compact_k(
                                health
                                    .context_window_tokens
                                    .saturating_sub(health.total_fixed_tokens)
                            )
                        )),
                )
                .child(
                    div()
                        .w_full()
                        .h(px(12.0))
                        .rounded(px(6.0))
                        .bg(t.track_bg)
                        .overflow_hidden()
                        .flex()
                        .flex_row()
                        .children(seg_specs.iter().filter(|(_, tok, _)| *tok > 0).map(
                            |(_, tok, color)| {
                                let ratio = (*tok as f32 / ctx_denom).clamp(0.004, 1.0);
                                div().h_full().w(gpui::relative(ratio)).bg(*color)
                            },
                        )),
                ),
        )
        // Bar 2: Fixed-Cost Composition Bar (100% of fixed cost) + Legend
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .text_size(px(11.0))
                        .text_color(t.text_muted)
                        .child(if is_ja {
                            "固定費のカテゴリ構成比 (100%)"
                        } else {
                            "Fixed-Cost Category Breakdown (100%)"
                        })
                        .child(format!("{} tok", fmt_num(health.total_fixed_tokens))),
                )
                .child(
                    div()
                        .w_full()
                        .h(px(8.0))
                        .rounded(px(4.0))
                        .bg(t.track_bg)
                        .overflow_hidden()
                        .flex()
                        .flex_row()
                        .children(seg_specs.iter().filter(|(_, tok, _)| *tok > 0).map(
                            |(_, tok, color)| {
                                let ratio = (*tok as f32 / comp_denom).clamp(0.005, 1.0);
                                div().h_full().w(gpui::relative(ratio)).bg(*color)
                            },
                        )),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(14.0))
                        .text_size(px(11.0))
                        .text_color(t.text_secondary)
                        .children(seg_specs.iter().filter(|(_, tok, _)| *tok > 0).map(
                            |(label, tok, color)| {
                                let pct = (*tok as f32 / comp_denom) * 100.0;
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(5.0))
                                    .child(div().w(px(9.0)).h(px(9.0)).rounded(px(2.0)).bg(*color))
                                    .child(format!("{label}: {} tok ({pct:.0}%)", fmt_num(*tok)))
                            },
                        )),
                ),
        )
        // Explicit Cost Assumption Footnote
        .child(
            div()
                .pt(px(6.0))
                .border_t_1()
                .border_color(t.border_subtle)
                .text_size(px(10.0))
                .text_color(t.text_muted)
                .child(health.cost_basis_note.clone()),
        )
}

fn render_warnings_banner(
    t: Theme,
    audit_warnings: &[String],
    parse_warnings: u64,
    expanded: bool,
    is_ja: bool,
    cx: &mut Context<MieruTokView>,
) -> impl IntoElement {
    let mut messages: Vec<String> = audit_warnings.to_vec();
    if parse_warnings > 0 {
        messages.push(if is_ja {
            format!(
                "セッションログの破損・非JSON行を {} 件スキップしました（集計は正常完了）。",
                fmt_num(parse_warnings)
            )
        } else {
            format!(
                "Skipped {} malformed JSONL lines while parsing session logs.",
                fmt_num(parse_warnings)
            )
        });
    }
    let total = messages.len();
    let visible_limit = if expanded { total } else { 3 };
    let hidden_count = total.saturating_sub(visible_limit);

    div()
        .p(px(12.0))
        .rounded(px(10.0))
        .bg(t.warning_bg)
        .border_1()
        .border_color(t.warning)
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(pill_badge(
                            if is_ja {
                                format!("スキャン警告 ({total})")
                            } else {
                                format!("Warnings ({total})")
                            },
                            t.warning,
                            t.card_bg,
                        ))
                        .child(
                            div()
                                .text_size(px(12.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.text_primary)
                                .child(if is_ja {
                                    "設定ファイル・ログ読込時に検出された注意点"
                                } else {
                                    "Notices detected during config & log scan"
                                }),
                        ),
                )
                .when(total > 3, |el| {
                    el.child(
                        div()
                            .id("btn-toggle-warnings")
                            .px(px(8.0))
                            .py(px(3.0))
                            .rounded(px(5.0))
                            .bg(t.card_bg)
                            .border_1()
                            .border_color(t.warning)
                            .text_size(px(11.0))
                            .text_color(t.warning)
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.show_all_warnings = !this.show_all_warnings;
                                cx.notify();
                            }))
                            .child(if expanded {
                                if is_ja {
                                    "折りたたむ".to_string()
                                } else {
                                    "Show less".to_string()
                                }
                            } else if is_ja {
                                format!("他 {hidden_count} 件を表示")
                            } else {
                                format!("Show {hidden_count} more")
                            }),
                    )
                }),
        )
        .children(messages.into_iter().take(visible_limit).map(|msg| {
            div()
                .text_size(px(11.0))
                .text_color(t.text_secondary)
                .child(format!("• {msg}"))
        }))
}

fn render_plugin_breakdown_card(
    t: Theme,
    plugins: &[GroupCostSummary],
    total: u64,
    is_ja: bool,
    cx: &mut Context<MieruTokView>,
) -> impl IntoElement {
    let denom = total.max(1) as f32;
    let mut c = card(t)
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(section_title(
                    t,
                    if is_ja {
                        format!("プラグイン別 固定費 ({} 件)", plugins.len())
                    } else {
                        format!("Fixed Cost by Plugin ({})", plugins.len())
                    },
                ))
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(t.text_muted)
                        .child(if is_ja {
                            "クリックで Audit を絞り込み"
                        } else {
                            "Click a plugin to filter Audit"
                        }),
                ),
        );

    if plugins.is_empty() {
        c = c.child(
            div()
                .text_size(px(12.0))
                .text_color(t.text_muted)
                .child(if is_ja {
                    "有効なプラグイン由来の固定費はありません。"
                } else {
                    "No active plugin fixed-cost items detected."
                }),
        );
    } else {
        c = c.children(plugins.iter().take(8).enumerate().map(|(idx, g)| {
            let ratio = (g.estimated_tokens as f32 / denom).clamp(0.0, 1.0);
            let pct = ratio * 100.0;
            let query = format!("plugin:{}", g.name);
            div()
                .id(SharedString::from(format!("plugin-bar-{idx}")))
                .p(px(6.0))
                .rounded(px(6.0))
                .hover(|s| s.bg(t.card_elevated))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.jump_to_audit_filter(None, Some(query.clone()), false, cx);
                }))
                .flex()
                .flex_col()
                .gap(px(3.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .text_size(px(12.0))
                        .child(
                            div()
                                .text_color(t.text_secondary)
                                .child(format!("{} ({})", g.name, g.count)),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.text_primary)
                                .child(format!(
                                    "{} tok ({:.0}%)",
                                    fmt_num(g.estimated_tokens),
                                    pct
                                )),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .h(px(7.0))
                        .rounded(px(4.0))
                        .bg(t.track_bg)
                        .child(
                            div()
                                .h_full()
                                .w(gpui::relative(ratio.max(0.01)))
                                .rounded(px(4.0))
                                .bg(t.purple),
                        ),
                )
        }));
    }
    c
}

fn rx_action_btn(
    t: Theme,
    id: SharedString,
    label: String,
    primary: bool,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .flex_shrink_0()
        .px(px(10.0))
        .py(px(4.0))
        .rounded(px(5.0))
        .bg(if primary { t.accent } else { t.card_bg })
        .border_1()
        .border_color(if primary { t.accent } else { t.border })
        .text_size(px(11.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(if primary {
            t.accent_text
        } else {
            t.text_primary
        })
        .hover(|s| if primary { s } else { s.bg(t.card_hover) })
        .cursor_pointer()
        .on_click(on_click)
        .child(label)
}

// ============================================================================
// Tab 2: Context Audit (Sortable Columns + GPUI uniform_list Virtualization)
// ============================================================================
pub fn render_audit(view: &MieruTokView, cx: &mut Context<MieruTokView>) -> impl IntoElement {
    let t = view.theme;
    let is_ja = view.lang == Lang::Ja;
    let report = view.report.as_ref().expect("report checked by caller");
    let audit = &report.audit;
    let filtered_indices = view.filtered_sorted_audit_indices(cx);
    let total_matched = filtered_indices.len();

    let filtered_tok: u64 = filtered_indices
        .iter()
        .filter_map(|&idx| audit.items.get(idx))
        .filter(|i| i.enabled)
        .map(|i| i.estimated_tokens)
        .sum();

    let count_summary = if is_ja {
        format!("{total_matched} 件 (仮想化リスト) • ~{} tok", fmt_num(filtered_tok))
    } else {
        format!("{total_matched} items (virtualized) • ~{} tok", fmt_num(filtered_tok))
    };

    let selected_item = view
        .selected_audit_index
        .filter(|&idx| idx < audit.items.len());
    let indices_for_list = filtered_indices.clone();

    div()
        .flex_1()
        .min_h_0()
        .p(px(18.0))
        .flex()
        .flex_col()
        .gap(px(12.0))
        // Filter Bar
        .child(
            card(t)
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(10.0))
                        .child(div().w(px(280.0)).child(view.search_input.clone()))
                        .child(filter_pill(
                            t,
                            "flt-issues",
                            if is_ja {
                                format!(
                                    "警告のみ (重複 {} / 長文 {})",
                                    audit.duplicate_skills.len(),
                                    audit.long_description_skills.len()
                                )
                            } else {
                                format!(
                                    "Issues Only (DUP {} / LONG {})",
                                    audit.duplicate_skills.len(),
                                    audit.long_description_skills.len()
                                )
                            },
                            view.issues_only,
                            cx.listener(|this, _, _, cx| {
                                this.issues_only = !this.issues_only;
                                cx.notify();
                            }),
                        ))
                        .child(filter_pill(
                            t,
                            "flt-disabled",
                            if is_ja {
                                format!("無効/退避も表示 ({})", audit.disabled_items)
                            } else {
                                format!("Show Disabled ({})", audit.disabled_items)
                            },
                            view.show_disabled,
                            cx.listener(|this, _, _, cx| {
                                this.show_disabled = !this.show_disabled;
                                cx.notify();
                            }),
                        ))
                        .child(
                            div()
                                .id("btn-audit-to-sim")
                                .flex_shrink_0()
                                .px(px(10.0))
                                .py(px(4.0))
                                .rounded(px(6.0))
                                .bg(t.accent_soft)
                                .border_1()
                                .border_color(t.accent_border)
                                .text_size(px(11.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.accent)
                                .hover(|s| s.bg(t.card_hover))
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.jump_to_diet_simulator(cx);
                                }))
                                .child(if is_ja {
                                    "ダイエット試算 →"
                                } else {
                                    "Diet Sim →"
                                }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .text_right()
                                .text_size(px(12.0))
                                .text_color(t.text_muted)
                                .child(count_summary),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .text_color(t.text_muted)
                                        .child(if is_ja { "エージェント:" } else { "Agent:" }),
                                )
                                .child(agent_filter_btn(t, None, "All", view.filter_agent, cx))
                                .child(agent_filter_btn(
                                    t,
                                    Some(AgentKind::Antigravity),
                                    "Antigravity",
                                    view.filter_agent,
                                    cx,
                                ))
                                .child(agent_filter_btn(
                                    t,
                                    Some(AgentKind::Codex),
                                    "Codex",
                                    view.filter_agent,
                                    cx,
                                ))
                                .child(agent_filter_btn(
                                    t,
                                    Some(AgentKind::ClaudeCode),
                                    "Claude Code",
                                    view.filter_agent,
                                    cx,
                                ))
                                .child(div().w(px(12.0)))
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .text_color(t.text_muted)
                                        .child(if is_ja { "カテゴリ:" } else { "Category:" }),
                                )
                                .child(cat_filter_btn(t, None, "All", view.filter_category, cx))
                                .child(cat_filter_btn(
                                    t,
                                    Some(CostCategory::Rule),
                                    "Rules",
                                    view.filter_category,
                                    cx,
                                ))
                                .child(cat_filter_btn(
                                    t,
                                    Some(CostCategory::Skill),
                                    if is_ja { "スキル" } else { "Skill" },
                                    view.filter_category,
                                    cx,
                                ))
                                .child(cat_filter_btn(
                                    t,
                                    Some(CostCategory::Plugin),
                                    if is_ja { "プラグイン" } else { "Plugin" },
                                    view.filter_category,
                                    cx,
                                ))
                                .child(cat_filter_btn(
                                    t,
                                    Some(CostCategory::Mcp),
                                    "MCP",
                                    view.filter_category,
                                    cx,
                                )),
                        )
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(t.text_muted)
                                .child(if is_ja {
                                    "列見出しクリックでソート • 行クリックで詳細・ファイル即開き"
                                } else {
                                    "Click headers to sort • Click row for details & open file"
                                }),
                        ),
                ),
        )
        // Table Container with Sortable Headers + Virtualized uniform_list
        .child(
            card(t)
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .pb(px(6.0))
                        .border_b_1()
                        .border_color(t.border)
                        .text_size(px(11.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.text_muted)
                        .child(div().w(px(18.0)).flex_shrink_0())
                        .child(sort_header_cell(
                            t,
                            "sort-col-agent",
                            if is_ja { "エージェント" } else { "Agent" },
                            90.0,
                            false,
                            AuditSortColumn::Agent,
                            view.audit_sort_col,
                            view.audit_sort_dir,
                            cx,
                        ))
                        .child(sort_header_cell(
                            t,
                            "sort-col-cat",
                            if is_ja { "カテゴリ / タグ" } else { "Category / Tags" },
                            140.0,
                            false,
                            AuditSortColumn::Category,
                            view.audit_sort_col,
                            view.audit_sort_dir,
                            cx,
                        ))
                        .child(sort_header_cell(
                            t,
                            "sort-col-name",
                            if is_ja { "名前" } else { "Name" },
                            210.0,
                            false,
                            AuditSortColumn::Name,
                            view.audit_sort_col,
                            view.audit_sort_dir,
                            cx,
                        ))
                        .child(div().flex_1().min_w_0().child("Path"))
                        .child(sort_header_cell(
                            t,
                            "sort-col-fixed",
                            "Fixed Tok",
                            98.0,
                            true,
                            AuditSortColumn::FixedTokens,
                            view.audit_sort_col,
                            view.audit_sort_dir,
                            cx,
                        ))
                        .child(sort_header_cell(
                            t,
                            "sort-col-lazy",
                            "Lazy Pot.",
                            98.0,
                            true,
                            AuditSortColumn::LazyPotential,
                            view.audit_sort_col,
                            view.audit_sort_dir,
                            cx,
                        )),
                )
                .child(if total_matched == 0 {
                    div()
                        .flex_1()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(13.0))
                        .text_color(t.text_muted)
                        .child(if is_ja {
                            "条件に一致する項目がありません。"
                        } else {
                            "No matching audit items."
                        })
                        .into_any_element()
                } else {
                    uniform_list(
                        "audit-virtual-list",
                        total_matched,
                        cx.processor(move |this, range: std::ops::Range<usize>, _window, cx| {
                            let t = this.theme;
                            let lang = this.lang;
                            let Some(rep) = &this.report else {
                                return Vec::new();
                            };
                            let mut rows = Vec::with_capacity(range.len());
                            for list_idx in range {
                                let Some(&orig_idx) = indices_for_list.get(list_idx) else {
                                    continue;
                                };
                                let Some(item) = rep.audit.items.get(orig_idx) else {
                                    continue;
                                };
                                let row_dim = !item.enabled;
                                let is_selected = this.selected_audit_index == Some(orig_idx);

                                rows.push(
                                    div()
                                        .id(SharedString::from(format!("audit-row-{orig_idx}")))
                                        .h(px(34.0))
                                        .w_full()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(8.0))
                                        .px(px(4.0))
                                        .rounded(px(4.0))
                                        .border_b_1()
                                        .border_color(if is_selected {
                                            t.accent_border
                                        } else {
                                            t.border_subtle
                                        })
                                        .bg(if is_selected {
                                            t.accent_soft
                                        } else {
                                            t.card_bg
                                        })
                                        .hover(|s| s.bg(t.card_hover))
                                        .cursor_pointer()
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.select_audit_row(orig_idx, cx);
                                        }))
                                        .text_size(px(12.0))
                                        .child(
                                            div()
                                                .w(px(18.0))
                                                .flex_shrink_0()
                                                .text_center()
                                                .text_size(px(11.0))
                                                .text_color(if is_selected {
                                                    t.accent
                                                } else {
                                                    t.text_muted
                                                })
                                                .child(if is_selected { "▾" } else { "▸" }),
                                        )
                                        .child(
                                            div()
                                                .w(px(90.0))
                                                .flex_shrink_0()
                                                .text_color(if row_dim {
                                                    t.text_muted
                                                } else {
                                                    t.text_secondary
                                                })
                                                .child(item.agent.display_name()),
                                        )
                                        .child(
                                            div()
                                                .w(px(140.0))
                                                .flex_shrink_0()
                                                .overflow_hidden()
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap(px(4.0))
                                                .child(pill_badge(
                                                    item.category.label(lang).to_string(),
                                                    t.text_secondary,
                                                    t.card_elevated,
                                                ))
                                                .when_some(item.mcp_mode, |el, mode| {
                                                    el.child(pill_badge(
                                                        mode.label().to_string(),
                                                        t.accent,
                                                        t.accent_soft,
                                                    ))
                                                })
                                                .when(item.is_duplicate, |el| {
                                                    el.child(pill_badge(
                                                        "DUP".to_string(),
                                                        t.danger,
                                                        t.danger_bg,
                                                    ))
                                                })
                                                .when(item.is_long_description, |el| {
                                                    el.child(pill_badge(
                                                        format!("DESC {}t", item.description_tokens),
                                                        t.warning,
                                                        t.warning_bg,
                                                    ))
                                                })
                                                .when(!item.enabled, |el| {
                                                    el.child(pill_badge(
                                                        "OFF".to_string(),
                                                        t.text_muted,
                                                        t.track_bg,
                                                    ))
                                                }),
                                        )
                                        .child(
                                            div()
                                                .w(px(210.0))
                                                .flex_shrink_0()
                                                .overflow_hidden()
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(if row_dim {
                                                    t.text_muted
                                                } else {
                                                    t.text_primary
                                                })
                                                .child(truncate_chars(&item.name, 26)),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .overflow_hidden()
                                                .text_size(px(11.0))
                                                .text_color(t.text_muted)
                                                .child(truncate_chars(&item.path, 68)),
                                        )
                                        .child(
                                            div()
                                                .w(px(98.0))
                                                .flex_shrink_0()
                                                .text_right()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(if row_dim {
                                                    t.text_muted
                                                } else {
                                                    t.text_primary
                                                })
                                                .child(format!(
                                                    "{} tok",
                                                    fmt_num(item.estimated_tokens)
                                                )),
                                        )
                                        .child(
                                            div()
                                                .w(px(98.0))
                                                .flex_shrink_0()
                                                .text_right()
                                                .text_color(if item.lazy_potential_tokens > 0 {
                                                    t.warning
                                                } else {
                                                    t.text_muted
                                                })
                                                .child(if item.lazy_potential_tokens > 0 {
                                                    format!(
                                                        "+{} tok",
                                                        fmt_num(item.lazy_potential_tokens)
                                                    )
                                                } else {
                                                    "-".to_string()
                                                }),
                                        ),
                                );
                            }
                            rows
                        }),
                    )
                    .track_scroll(&view.audit_scroll_handle)
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .into_any_element()
                })
                // Docked Item Detail Inspector Drawer (preserves uniform_list virtualization)
                .when_some(selected_item, |el, orig_idx| {
                    el.child(render_audit_detail_drawer(
                        t,
                        audit,
                        orig_idx,
                        is_ja,
                        cx,
                    ))
                }),
        )
}

#[allow(clippy::too_many_arguments)]
fn sort_header_cell(
    t: Theme,
    id: &'static str,
    label: &'static str,
    width: f32,
    align_right: bool,
    col: AuditSortColumn,
    active_col: AuditSortColumn,
    active_dir: AuditSortDir,
    cx: &mut Context<MieruTokView>,
) -> impl IntoElement {
    let is_active = active_col == col;
    let text = if is_active {
        format!("{label} {}", active_dir.arrow())
    } else {
        label.to_string()
    };
    let mut cell = div()
        .id(id)
        .w(px(width))
        .flex_shrink_0()
        .px(px(4.0))
        .py(px(2.0))
        .rounded(px(4.0))
        .cursor_pointer()
        .text_color(if is_active { t.accent } else { t.text_muted })
        .hover(|s| s.bg(t.card_elevated).text_color(t.text_primary))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.set_audit_sort(col, cx);
        }));
    if align_right {
        cell = cell.text_right();
    }
    cell.child(text)
}

fn render_audit_detail_drawer(
    t: Theme,
    audit: &AuditReport,
    orig_idx: usize,
    is_ja: bool,
    cx: &mut Context<MieruTokView>,
) -> impl IntoElement {
    let item = &audit.items[orig_idx];
    let dup_group = if item.is_duplicate {
        audit
            .duplicate_skills
            .iter()
            .find(|g| g.agent == item.agent && g.name.eq_ignore_ascii_case(&item.name))
    } else {
        None
    };
    let dup_entries: Vec<String> = dup_group
        .map(|g| {
            g.entries
                .iter()
                .map(|e| {
                    format!(
                        "{} ({} tok) — {}",
                        e.group,
                        fmt_num(e.estimated_tokens),
                        e.path
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    let dup_wasted = dup_group.map(|g| g.wasted_tokens).unwrap_or(0);
    let chars_per_tok = if item.estimated_tokens > 0 {
        item.chars as f64 / item.estimated_tokens as f64
    } else {
        0.0
    };
    let total_tools = item.eager_tool_count + item.lazy_tool_count;
    let desc_savable = (item.description_tokens as f64 * 0.70).round() as u64;
    let desc_after = item.description_tokens.saturating_sub(desc_savable);
    let item_path_copy = item.path.clone();

    div()
        .mt(px(4.0))
        .p(px(12.0))
        .rounded(px(8.0))
        .bg(t.card_elevated)
        .border_1()
        .border_color(t.accent_border)
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            div()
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
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .text_size(px(12.5))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(t.text_primary)
                                        .child(item.name.clone()),
                                )
                                .child(pill_badge(
                                    item.agent.display_name().to_string(),
                                    t.accent,
                                    t.accent_soft,
                                )),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(t.text_secondary)
                                .child(item.path.clone()),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .flex_shrink_0()
                        .child(rx_action_btn(
                            t,
                            SharedString::from(format!("audit-open-file-{orig_idx}")),
                            if is_ja {
                                "ファイルを開く".to_string()
                            } else {
                                "Open File".to_string()
                            },
                            true,
                            cx.listener(move |this, _, _, cx| {
                                this.open_audit_item_path(orig_idx, false, cx);
                            }),
                        ))
                        .child(rx_action_btn(
                            t,
                            SharedString::from(format!("audit-open-dir-{orig_idx}")),
                            if is_ja {
                                "フォルダを開く".to_string()
                            } else {
                                "Open Folder".to_string()
                            },
                            false,
                            cx.listener(move |this, _, _, cx| {
                                this.open_audit_item_path(orig_idx, true, cx);
                            }),
                        ))
                        .child(rx_action_btn(
                            t,
                            SharedString::from(format!("audit-copy-path-{orig_idx}")),
                            if is_ja {
                                "パスをコピー".to_string()
                            } else {
                                "Copy Path".to_string()
                            },
                            false,
                            cx.listener(move |this, _, _, cx| {
                                this.copy_path_to_clipboard(item_path_copy.clone(), cx);
                            }),
                        ))
                        .child(
                            div()
                                .id("audit-drawer-close")
                                .px(px(7.0))
                                .py(px(3.0))
                                .rounded(px(5.0))
                                .bg(t.card_bg)
                                .border_1()
                                .border_color(t.border)
                                .text_size(px(11.0))
                                .text_color(t.text_muted)
                                .hover(|s| s.bg(t.card_hover))
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.clear_selected_audit_row(cx);
                                }))
                                .child("×"),
                        ),
                ),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(14.0))
                .text_size(px(11.5))
                .child(stat_inline(
                    t,
                    if is_ja { "グループ:" } else { "Group:" },
                    item.group.clone(),
                    t.text_primary,
                ))
                .child(stat_inline(
                    t,
                    if is_ja { "状態:" } else { "State:" },
                    if item.enabled {
                        if is_ja { "有効 (ON)" } else { "Enabled" }
                    } else if is_ja {
                        "無効/退避 (OFF)"
                    } else {
                        "Disabled"
                    }
                    .to_string(),
                    if item.enabled {
                        t.success
                    } else {
                        t.text_muted
                    },
                ))
                .child(stat_inline(
                    t,
                    if is_ja { "算出根拠:" } else { "Estimate:" },
                    format!(
                        "{} chars → {} tok ({:.1} ch/tok)",
                        fmt_num(item.chars),
                        fmt_num(item.estimated_tokens),
                        chars_per_tok
                    ),
                    t.accent,
                ))
                .when(item.lazy_potential_tokens > 0, |row| {
                    row.child(stat_inline(
                        t,
                        if is_ja {
                            "Lazy 展開候補:"
                        } else {
                            "Lazy Potential:"
                        },
                        format!(
                            "{} chars → +{} tok",
                            fmt_num(item.lazy_potential_chars),
                            fmt_num(item.lazy_potential_tokens)
                        ),
                        t.warning,
                    ))
                })
                .when(total_tools > 0, |row| {
                    row.child(stat_inline(
                        t,
                        if is_ja {
                            "MCP ツール内訳:"
                        } else {
                            "MCP Tools:"
                        },
                        format!(
                            "Eager {} / Lazy {} (計 {})",
                            item.eager_tool_count, item.lazy_tool_count, total_tools
                        ),
                        t.purple,
                    ))
                }),
        )
        .when(!dup_entries.is_empty(), |box_el| {
            box_el.child(
                div()
                    .p(px(8.0))
                    .rounded(px(6.0))
                    .bg(t.danger_bg)
                    .border_1()
                    .border_color(t.danger)
                    .flex()
                    .flex_col()
                    .gap(px(3.0))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.danger)
                            .child(if is_ja {
                                format!(
                                    "重複スキル検出: 複数パスに同名登録（無駄コスト ~{} tok/ターン）",
                                    fmt_num(dup_wasted)
                                )
                            } else {
                                format!(
                                    "Duplicate skill registered in multiple locations (~{} wasted tok/turn)",
                                    fmt_num(dup_wasted)
                                )
                            }),
                    )
                    .children(dup_entries.into_iter().map(|line| {
                        div()
                            .text_size(px(11.0))
                            .text_color(t.text_secondary)
                            .child(format!("• {line}"))
                    })),
            )
        })
        .when(item.is_long_description, |box_el| {
            box_el.child(
                div()
                    .p(px(8.0))
                    .rounded(px(6.0))
                    .bg(t.warning_bg)
                    .border_1()
                    .border_color(t.warning)
                    .text_size(px(11.5))
                    .text_color(t.warning)
                    .child(if is_ja {
                        format!(
                            "長文 description ({} tok): 1〜2行の簡潔な要約にスリム化すると ~{} tok → ~{} tok（約 -{} tok/ターン削減見込）",
                            fmt_num(item.description_tokens),
                            fmt_num(item.description_tokens),
                            fmt_num(desc_after),
                            fmt_num(desc_savable)
                        )
                    } else {
                        format!(
                            "Long description ({} tok): trimming to 1-2 lines can reduce ~{} → ~{} tok (~-{} tok/turn)",
                            fmt_num(item.description_tokens),
                            fmt_num(item.description_tokens),
                            fmt_num(desc_after),
                            fmt_num(desc_savable)
                        )
                    }),
            )
        })
}

// ============================================================================
// Tab 3: Interactive Diet Simulator
// ============================================================================
pub fn render_diet_simulator(
    view: &MieruTokView,
    cx: &mut Context<MieruTokView>,
) -> impl IntoElement {
    let t = view.theme;
    let is_ja = view.lang == Lang::Ja;
    let report = view.report.as_ref().expect("report checked by caller");
    let sim = &view.diet_sim;
    let metrics = evaluate_simulation(&report.audit, &report.profile, sim, view.lang);

    let (before_fg, before_bg) = grade_colors(t, metrics.current_health.grade);
    let (after_fg, after_bg) = grade_colors(t, metrics.simulated_health.grade);

    let delta_color = if metrics.delta_fixed_tokens < 0 {
        t.success
    } else if metrics.delta_fixed_tokens > 0 {
        t.warning
    } else {
        t.text_muted
    };

    let bar_max = metrics
        .current_fixed_tokens
        .max(metrics.simulated_fixed_tokens)
        .max(1) as f32;

    let filtered_entries: Vec<&mierutok::core::simulator::SimEntry> = sim
        .entries
        .iter()
        .filter(|e| match view.sim_filter {
            SimFilter::All => true,
            SimFilter::Plugins => e.kind == SimToggleKind::Plugin,
            SimFilter::Mcps => e.kind == SimToggleKind::Mcp,
            SimFilter::Issues => e.is_duplicate || e.is_long_description,
            SimFilter::Modified => e.is_modified(),
        })
        .collect();

    let plugin_count = sim
        .entries
        .iter()
        .filter(|e| e.kind == SimToggleKind::Plugin)
        .count();
    let mcp_count = sim
        .entries
        .iter()
        .filter(|e| e.kind == SimToggleKind::Mcp)
        .count();
    let issue_count = sim
        .entries
        .iter()
        .filter(|e| e.is_duplicate || e.is_long_description)
        .count();

    let monthly_delta_label = if metrics.monthly_jpy_delta.abs() < 0.5 {
        if is_ja {
            "変動なし".to_string()
        } else {
            "No change".to_string()
        }
    } else if metrics.monthly_jpy_delta < 0.0 {
        format!(
            "-${:.2} / 約 -¥{}/月",
            metrics.monthly_usd_delta.abs(),
            fmt_num(metrics.monthly_jpy_delta.abs().round() as u64)
        )
    } else {
        format!(
            "+${:.2} / 約 +¥{}/月",
            metrics.monthly_usd_delta,
            fmt_num(metrics.monthly_jpy_delta.round() as u64)
        )
    };

    let has_applicable = metrics.applicable_modified_count > 0;
    let has_any_mod = metrics.modified_count > 0;

    div()
        .flex_1()
        .min_h_0()
        .p(px(18.0))
        .flex()
        .flex_col()
        .gap(px(12.0))
        // Row 1: Live Simulation Gauge & Health Bar Card
        .child(
            card(t)
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(14.0))
                        // Left: Grade transition badge + Headline
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(10.0))
                                .child(grade_tile(
                                    metrics.current_health.grade,
                                    before_fg,
                                    before_bg,
                                    view.lang,
                                ))
                                .child(
                                    div()
                                        .text_size(px(18.0))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(delta_color)
                                        .child("→"),
                                )
                                .child(grade_tile(
                                    metrics.simulated_health.grade,
                                    after_fg,
                                    after_bg,
                                    view.lang,
                                ))
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.0))
                                        .child(section_title(
                                            t,
                                            if is_ja {
                                                "インタラクティブ・ダイエットシミュレーター"
                                            } else {
                                                "Interactive Diet Simulator"
                                            },
                                        ))
                                        .child(
                                            div()
                                                .text_size(px(12.0))
                                                .text_color(t.text_secondary)
                                                .child(if has_any_mod {
                                                    if is_ja {
                                                        format!(
                                                            "{} 件の仮変更をリアルタイム試算中（適用対象: {} 件 / 試算のみ: {} 件）",
                                                            metrics.modified_count,
                                                            metrics.applicable_modified_count,
                                                            metrics.what_if_only_modified_count
                                                        )
                                                    } else {
                                                        format!(
                                                            "Simulating {} changes live ({} applicable / {} what-if only)",
                                                            metrics.modified_count,
                                                            metrics.applicable_modified_count,
                                                            metrics.what_if_only_modified_count
                                                        )
                                                    }
                                                } else if is_ja {
                                                    "下のチェックボックスでプラグイン・MCP・重複スキルを仮 ON/OFF すると固定費と健全度が即座に変化します".to_string()
                                                } else {
                                                    "Toggle plugins, MCP servers, or duplicate skills below to preview real-time fixed-cost & health changes".to_string()
                                                }),
                                        ),
                                ),
                        )
                        // Right: Live Numeric Callout Tiles
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(10.0))
                                .flex_shrink_0()
                                .child(
                                    div()
                                        .px(px(12.0))
                                        .py(px(7.0))
                                        .rounded(px(8.0))
                                        .bg(if metrics.delta_fixed_tokens < 0 {
                                            t.success_bg
                                        } else if metrics.delta_fixed_tokens > 0 {
                                            t.warning_bg
                                        } else {
                                            t.card_elevated
                                        })
                                        .border_1()
                                        .border_color(if metrics.delta_fixed_tokens < 0 {
                                            t.success
                                        } else if metrics.delta_fixed_tokens > 0 {
                                            t.warning
                                        } else {
                                            t.border_subtle
                                        })
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.0))
                                        .child(
                                            div()
                                                .text_size(px(10.0))
                                                .text_color(t.text_muted)
                                                .child(if is_ja {
                                                    "毎ターン削減 / 増減"
                                                } else {
                                                    "Per-Turn Delta"
                                                }),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(15.0))
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(delta_color)
                                                .child(format!(
                                                    "{} tok ({:+.1}%)",
                                                    fmt_signed(metrics.delta_fixed_tokens),
                                                    metrics.delta_pct
                                                )),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(10.5))
                                                .text_color(t.text_secondary)
                                                .child(format!(
                                                    "{} → {} tok",
                                                    fmt_num(metrics.current_fixed_tokens),
                                                    fmt_num(metrics.simulated_fixed_tokens)
                                                )),
                                        ),
                                )
                                .child(
                                    div()
                                        .px(px(12.0))
                                        .py(px(7.0))
                                        .rounded(px(8.0))
                                        .bg(t.card_elevated)
                                        .border_1()
                                        .border_color(t.border_subtle)
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.0))
                                        .child(
                                            div()
                                                .text_size(px(10.0))
                                                .text_color(t.text_muted)
                                                .child(if is_ja {
                                                    "月間コスト目安の変化"
                                                } else {
                                                    "Est. Monthly Cost"
                                                }),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(14.0))
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(t.text_primary)
                                                .child(format!(
                                                    "¥{} → ¥{}",
                                                    fmt_num(
                                                        metrics
                                                            .current_health
                                                            .cost
                                                            .monthly_jpy
                                                            .round()
                                                            as u64
                                                    ),
                                                    fmt_num(
                                                        metrics
                                                            .simulated_health
                                                            .cost
                                                            .monthly_jpy
                                                            .round()
                                                            as u64
                                                    )
                                                )),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(10.5))
                                                .text_color(delta_color)
                                                .child(monthly_delta_label),
                                        ),
                                ),
                        ),
                )
                // Visual Before vs After Proportional Stacked Gauge
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(render_sim_stacked_bar(
                            t,
                            if is_ja { "現在" } else { "Current" },
                            &metrics.current_health.segments,
                            metrics.current_fixed_tokens,
                            0,
                            bar_max,
                        ))
                        .child(render_sim_stacked_bar(
                            t,
                            if is_ja { "試算後" } else { "Simulated" },
                            &metrics.simulated_health.segments,
                            metrics.simulated_fixed_tokens,
                            metrics.saved_tokens,
                            bar_max,
                        ))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap(px(10.0))
                                .pt(px(2.0))
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .flex_wrap()
                                        .items_center()
                                        .gap(px(12.0))
                                        .child(legend_dot(t.accent, "Rules"))
                                        .child(legend_dot(
                                            t.purple,
                                            if is_ja { "スキル" } else { "Skills" },
                                        ))
                                        .child(legend_dot(t.warning, "Eager MCP"))
                                        .child(legend_dot(
                                            t.success,
                                            if is_ja { "Lazy カタログ" } else { "Lazy Catalog" },
                                        ))
                                        .when(metrics.saved_tokens > 0, |row| {
                                            row.child(legend_dot(
                                                t.success_bg,
                                                if is_ja { "削減分" } else { "Saved" },
                                            ))
                                        }),
                                )
                                .child(
                                    div()
                                        .text_size(px(10.5))
                                        .text_color(t.text_muted)
                                        .child(metrics.simulated_health.cost_basis_note.clone()),
                                ),
                        ),
                ),
        )
        // Row 2: Filters, Quick Presets, Save Custom Preset & Apply Now
        .child(
            card(t)
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .flex_wrap()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .child(sim_filter_btn(
                                    t,
                                    SimFilter::All,
                                    format!(
                                        "{} ({})",
                                        if is_ja { "すべて" } else { "All" },
                                        sim.entries.len()
                                    ),
                                    view.sim_filter,
                                    cx,
                                ))
                                .child(sim_filter_btn(
                                    t,
                                    SimFilter::Plugins,
                                    format!(
                                        "{} ({plugin_count})",
                                        if is_ja { "プラグイン" } else { "Plugins" }
                                    ),
                                    view.sim_filter,
                                    cx,
                                ))
                                .child(sim_filter_btn(
                                    t,
                                    SimFilter::Mcps,
                                    format!("MCP ({mcp_count})"),
                                    view.sim_filter,
                                    cx,
                                ))
                                .child(sim_filter_btn(
                                    t,
                                    SimFilter::Issues,
                                    format!(
                                        "{} ({issue_count})",
                                        if is_ja { "重複・長文" } else { "Issues" }
                                    ),
                                    view.sim_filter,
                                    cx,
                                ))
                                .child(sim_filter_btn(
                                    t,
                                    SimFilter::Modified,
                                    format!(
                                        "{} ({})",
                                        if is_ja { "変更済み" } else { "Modified" },
                                        metrics.modified_count
                                    ),
                                    view.sim_filter,
                                    cx,
                                )),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .child(rx_action_btn(
                                    t,
                                    SharedString::from("btn-sim-minimal"),
                                    if is_ja {
                                        "minimal を仮試算".to_string()
                                    } else {
                                        "Try 'minimal'".to_string()
                                    },
                                    false,
                                    cx.listener(|this, _, _, cx| {
                                        this.apply_sim_preset_preview("minimal", cx);
                                    }),
                                ))
                                .child(rx_action_btn(
                                    t,
                                    SharedString::from("btn-sim-disable-issues"),
                                    if is_ja {
                                        "重複・長文を仮OFF".to_string()
                                    } else {
                                        "Mock-Disable Issues".to_string()
                                    },
                                    false,
                                    cx.listener(|this, _, _, cx| {
                                        this.disable_sim_issues(cx);
                                    }),
                                ))
                                .child(
                                    div()
                                        .id("btn-sim-reset")
                                        .flex_shrink_0()
                                        .px(px(10.0))
                                        .py(px(4.0))
                                        .rounded(px(6.0))
                                        .bg(if has_any_mod {
                                            t.danger_bg
                                        } else {
                                            t.card_elevated
                                        })
                                        .border_1()
                                        .border_color(if has_any_mod {
                                            t.danger
                                        } else {
                                            t.border
                                        })
                                        .text_size(px(11.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(if has_any_mod {
                                            t.danger
                                        } else {
                                            t.text_muted
                                        })
                                        .when(has_any_mod, |el| {
                                            el.cursor_pointer().on_click(cx.listener(
                                                |this, _, _, cx| {
                                                    this.reset_sim(cx);
                                                },
                                            ))
                                        })
                                        .child(if is_ja { "リセット" } else { "Reset" }),
                                ),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .flex_wrap()
                        .gap(px(10.0))
                        .pt(px(8.0))
                        .border_t_1()
                        .border_color(t.border_subtle)
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(div().w(px(260.0)).child(view.preset_name_input.clone()))
                                .child(action_btn(
                                    t,
                                    "btn-sim-save-preset",
                                    if is_ja {
                                        "この構成をカスタムプリセット保存"
                                    } else {
                                        "Save as Custom Preset"
                                    },
                                    false,
                                    cx.listener(|this, _, _, cx| {
                                        this.save_sim_as_custom_preset(cx);
                                    }),
                                )),
                        )
                        .child(
                            div()
                                .id("btn-sim-apply-now")
                                .flex_shrink_0()
                                .px(px(14.0))
                                .py(px(7.0))
                                .rounded(px(6.0))
                                .bg(if has_applicable {
                                    t.accent
                                } else {
                                    t.track_bg
                                })
                                .text_size(px(12.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(if has_applicable {
                                    t.accent_text
                                } else {
                                    t.text_muted
                                })
                                .when(has_applicable, |el| {
                                    el.cursor_pointer().on_click(cx.listener(|this, _, _, cx| {
                                        this.request_apply_sim_confirm(cx);
                                    }))
                                })
                                .child(if is_ja {
                                    format!(
                                        "今すぐ適用（自動バックアップ＋Undo） [{}件]",
                                        metrics.applicable_modified_count
                                    )
                                } else {
                                    format!(
                                        "Apply Now (Auto-Backup + Undo) [{}]",
                                        metrics.applicable_modified_count
                                    )
                                }),
                        ),
                ),
        )
        // Row 3: Interactive Toggle List
        .child(
            card(t)
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .pb(px(6.0))
                        .border_b_1()
                        .border_color(t.border)
                        .text_size(px(11.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.text_muted)
                        .child(if is_ja {
                            "項目をクリックして仮 ON / 仮 OFF を切り替え（プラグイン・MCP はそのまま保存/適用可能）"
                        } else {
                            "Click any item to toggle ON / OFF hypothetically (Plugins & MCPs can be saved or applied directly)"
                        })
                        .child(format!("{} items", filtered_entries.len())),
                )
                .child(
                    div()
                        .id("diet-sim-scroll")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .gap(px(3.0))
                        .children(if filtered_entries.is_empty() {
                            vec![
                                div()
                                    .p(px(16.0))
                                    .text_center()
                                    .text_size(px(12.5))
                                    .text_color(t.text_muted)
                                    .child(if is_ja {
                                        "該当する項目がありません"
                                    } else {
                                        "No matching items"
                                    })
                                    .into_any_element(),
                            ]
                        } else {
                            filtered_entries
                                .into_iter()
                                .enumerate()
                                .map(|(idx, entry)| {
                                    let key_owned = entry.key.clone();
                                    let path_opt = entry.path.clone();
                                    let is_mod = entry.is_modified();
                                    let delta = entry.fixed_delta();

                                    div()
                                        .id(SharedString::from(format!("sim-row-{idx}")))
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(10.0))
                                        .px(px(10.0))
                                        .py(px(7.0))
                                        .rounded(px(6.0))
                                        .bg(if is_mod {
                                            if delta <= 0 {
                                                t.success_bg
                                            } else {
                                                t.warning_bg
                                            }
                                        } else {
                                            t.card_elevated
                                        })
                                        .border_1()
                                        .border_color(if is_mod {
                                            if delta <= 0 { t.success } else { t.warning }
                                        } else {
                                            t.border_subtle
                                        })
                                        .hover(|s| s.bg(t.card_hover))
                                        .cursor_pointer()
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.toggle_sim_entry(key_owned.clone(), cx);
                                        }))
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap(px(8.0))
                                                // Checkbox indicator
                                                .child(
                                                    div()
                                                        .w(px(20.0))
                                                        .h(px(20.0))
                                                        .flex_shrink_0()
                                                        .rounded(px(4.0))
                                                        .bg(if entry.simulated_enabled {
                                                            t.accent
                                                        } else {
                                                            t.input_bg
                                                        })
                                                        .border_1()
                                                        .border_color(if entry.simulated_enabled {
                                                            t.accent
                                                        } else {
                                                            t.border
                                                        })
                                                        .flex()
                                                        .items_center()
                                                        .justify_center()
                                                        .text_size(px(12.0))
                                                        .font_weight(FontWeight::BOLD)
                                                        .text_color(t.accent_text)
                                                        .child(if entry.simulated_enabled {
                                                            "✓"
                                                        } else {
                                                            ""
                                                        }),
                                                )
                                                .child(pill_badge(
                                                    entry.kind.label(view.lang).to_string(),
                                                    t.text_secondary,
                                                    t.card_bg,
                                                ))
                                                .child(pill_badge(
                                                    if entry.applicable {
                                                        if is_ja { "適用可" } else { "Apply" }
                                                    } else if is_ja {
                                                        "試算のみ"
                                                    } else {
                                                        "What-if"
                                                    }
                                                    .to_string(),
                                                    if entry.applicable {
                                                        t.accent
                                                    } else {
                                                        t.text_muted
                                                    },
                                                    if entry.applicable {
                                                        t.accent_soft
                                                    } else {
                                                        t.track_bg
                                                    },
                                                ))
                                                .when(is_mod, |el| {
                                                    el.child(pill_badge(
                                                        if entry.simulated_enabled {
                                                            "OFF → ON"
                                                        } else {
                                                            "ON → OFF"
                                                        }
                                                        .to_string(),
                                                        if entry.simulated_enabled {
                                                            t.warning
                                                        } else {
                                                            t.success
                                                        },
                                                        t.card_bg,
                                                    ))
                                                })
                                                .when(entry.is_duplicate, |el| {
                                                    el.child(pill_badge(
                                                        "DUP".to_string(),
                                                        t.danger,
                                                        t.danger_bg,
                                                    ))
                                                })
                                                .when(entry.is_long_description, |el| {
                                                    el.child(pill_badge(
                                                        "LONG".to_string(),
                                                        t.warning,
                                                        t.warning_bg,
                                                    ))
                                                })
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .flex()
                                                        .flex_col()
                                                        .gap(px(1.0))
                                                        .child(
                                                            div()
                                                                .text_size(px(12.5))
                                                                .font_weight(FontWeight::SEMIBOLD)
                                                                .text_color(if entry.simulated_enabled {
                                                                    t.text_primary
                                                                } else {
                                                                    t.text_muted
                                                                })
                                                                .child(if entry.item_count > 1 {
                                                                    format!(
                                                                        "{} ({} items)",
                                                                        entry.name, entry.item_count
                                                                    )
                                                                } else {
                                                                    entry.name.clone()
                                                                }),
                                                        )
                                                        .when_some(entry.path.clone(), |col, p| {
                                                            col.child(
                                                                div()
                                                                    .text_size(px(10.5))
                                                                    .text_color(t.text_muted)
                                                                    .child(truncate_chars(&p, 72)),
                                                            )
                                                        }),
                                                ),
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
                                                        .flex()
                                                        .flex_col()
                                                        .items_end()
                                                        .gap(px(1.0))
                                                        .child(
                                                            div()
                                                                .text_size(px(12.5))
                                                                .font_weight(FontWeight::BOLD)
                                                                .text_color(if is_mod {
                                                                    if delta <= 0 {
                                                                        t.success
                                                                    } else {
                                                                        t.warning
                                                                    }
                                                                } else if entry.simulated_enabled {
                                                                    t.text_primary
                                                                } else {
                                                                    t.text_muted
                                                                })
                                                                .child(if is_mod {
                                                                    format!("{} tok", fmt_signed(delta))
                                                                } else {
                                                                    format!(
                                                                        "{} tok",
                                                                        fmt_num(entry.fixed_tokens)
                                                                    )
                                                                }),
                                                        )
                                                        .when(
                                                            entry.lazy_potential_tokens > 0,
                                                            |col| {
                                                                col.child(
                                                                    div()
                                                                        .text_size(px(10.0))
                                                                        .text_color(t.text_muted)
                                                                        .child(format!(
                                                                            "Lazy +{} tok",
                                                                            fmt_num(
                                                                                entry
                                                                                    .lazy_potential_tokens
                                                                            )
                                                                        )),
                                                                )
                                                            },
                                                        ),
                                                )
                                                .when_some(path_opt, |row, p| {
                                                    row.child(
                                                        div()
                                                            .id(SharedString::from(format!(
                                                                "sim-open-{idx}"
                                                            )))
                                                            .px(px(7.0))
                                                            .py(px(3.0))
                                                            .rounded(px(5.0))
                                                            .bg(t.card_bg)
                                                            .border_1()
                                                            .border_color(t.border)
                                                            .text_size(px(10.5))
                                                            .text_color(t.text_secondary)
                                                            .hover(|s| s.bg(t.card_hover))
                                                            .cursor_pointer()
                                                            .on_mouse_down(
                                                                MouseButton::Left,
                                                                |_, _, cx| cx.stop_propagation(),
                                                            )
                                                            .on_click(cx.listener(
                                                                move |this, _, _, cx| {
                                                                    cx.stop_propagation();
                                                                    this.open_target_folder(&p, cx);
                                                                },
                                                            ))
                                                            .child(if is_ja {
                                                                "開く"
                                                            } else {
                                                                "Open"
                                                            }),
                                                    )
                                                }),
                                        )
                                        .into_any_element()
                                })
                                .collect()
                        }),
                ),
        )
}

fn grade_colors(t: Theme, grade: HealthGrade) -> (Hsla, Hsla) {
    match grade {
        HealthGrade::S => (t.success, t.success_bg),
        HealthGrade::A => (t.accent, t.accent_soft),
        HealthGrade::B | HealthGrade::C => (t.warning, t.warning_bg),
        HealthGrade::D => (t.danger, t.danger_bg),
    }
}

fn grade_tile(grade: HealthGrade, fg: Hsla, bg: Hsla, lang: Lang) -> impl IntoElement {
    div()
        .w(px(46.0))
        .h(px(46.0))
        .flex_shrink_0()
        .rounded(px(9.0))
        .bg(bg)
        .border_1()
        .border_color(fg)
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .child(
            div()
                .text_size(px(19.0))
                .font_weight(FontWeight::BOLD)
                .text_color(fg)
                .child(grade.as_str()),
        )
        .child(
            div()
                .text_size(px(8.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(fg)
                .child(grade.label(lang)),
        )
}

fn render_sim_stacked_bar(
    t: Theme,
    label: &'static str,
    seg: &mierutok::core::health::FixedCostSegments,
    total_tok: u64,
    saved_tok: u64,
    max_tok: f32,
) -> impl IntoElement {
    let segs: [(u64, Hsla); 5] = [
        (seg.rules_tokens, t.accent),
        (seg.skills_tokens, t.purple),
        (seg.eager_mcp_tokens, t.warning),
        (seg.lazy_catalog_tokens, t.success),
        (seg.other_tokens, t.text_muted),
    ];

    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(10.0))
        .child(
            div()
                .w(px(64.0))
                .flex_shrink_0()
                .text_size(px(11.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.text_secondary)
                .child(label),
        )
        .child(
            div()
                .flex_1()
                .h(px(16.0))
                .rounded(px(5.0))
                .bg(t.track_bg)
                .overflow_hidden()
                .flex()
                .flex_row()
                .children(segs.into_iter().filter(|(tok, _)| *tok > 0).map(|(tok, col)| {
                    let frac = (tok as f32 / max_tok).clamp(0.0, 1.0);
                    div().h_full().w(gpui::relative(frac)).bg(col)
                }))
                .when(saved_tok > 0, |bar| {
                    let frac = (saved_tok as f32 / max_tok).clamp(0.0, 1.0);
                    bar.child(
                        div()
                            .h_full()
                            .w(gpui::relative(frac))
                            .bg(t.success_bg)
                            .border_l_1()
                            .border_color(t.success),
                    )
                }),
        )
        .child(
            div()
                .w(px(150.0))
                .flex_shrink_0()
                .text_right()
                .text_size(px(11.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(if saved_tok > 0 {
                    t.success
                } else {
                    t.text_primary
                })
                .child(if saved_tok > 0 {
                    format!("{} tok (-{})", fmt_num(total_tok), fmt_num(saved_tok))
                } else {
                    format!("{} tok", fmt_num(total_tok))
                }),
        )
}

fn sim_filter_btn(
    t: Theme,
    target: SimFilter,
    label: String,
    current: SimFilter,
    cx: &mut Context<MieruTokView>,
) -> impl IntoElement {
    filter_pill(
        t,
        SharedString::from(format!("sim-flt-{target:?}")),
        label,
        current == target,
        cx.listener(move |this, _, _, cx| {
            this.sim_filter = target;
            cx.notify();
        }),
    )
}

// ============================================================================
// Tab 4: Session Profiler (All Window, Baseline, Snapshot Markers, Hover Detail)
// ============================================================================
pub fn render_profiler(view: &MieruTokView, cx: &mut Context<MieruTokView>) -> impl IntoElement {
    let t = view.theme;
    let is_ja = view.lang == Lang::Ja;
    let report = view.report.as_ref().expect("report checked by caller");
    let audit = &report.audit;
    let prof = &report.profile;
    let baseline_tok = audit.total_estimated_tokens;

    let max_days_bars = if view.days == 0 || view.days >= 30 {
        30usize
    } else {
        14usize
    };

    let daily_slice: Vec<_> = prof.by_day.iter().rev().take(max_days_bars).rev().collect();
    let max_daily_in = daily_slice
        .iter()
        .map(|d| d.totals.total_input())
        .max()
        .unwrap_or(1)
        .max(1) as f32;
    let avg_daily_in: u64 = if daily_slice.is_empty() {
        0
    } else {
        let sum: u128 = daily_slice
            .iter()
            .map(|d| u128::from(d.totals.total_input()))
            .sum();
        (sum / daily_slice.len() as u128) as u64
    };

    let mut cold_daily_slice: Vec<_> = prof
        .by_day
        .iter()
        .filter(|d| d.first_turn_stats.count > 0)
        .rev()
        .take(max_days_bars)
        .collect();
    cold_daily_slice.reverse();
    let max_cold_med = cold_daily_slice
        .iter()
        .map(|d| d.first_turn_stats.median)
        .max()
        .unwrap_or(0)
        .max(baseline_tok)
        .max(1) as f32;
    let ft = &prof.first_turn_stats;

    let snap_pairs: Vec<(String, chrono::DateTime<chrono::Utc>)> = view
        .snapshots
        .iter()
        .map(|s| (s.label.clone(), s.created_at))
        .collect();
    let cold_dates: Vec<String> = cold_daily_slice.iter().map(|d| d.date.clone()).collect();
    let daily_dates: Vec<String> = daily_slice.iter().map(|d| d.date.clone()).collect();
    let cold_snap_markers = map_snapshot_markers(&cold_dates, &snap_pairs);
    let daily_snap_markers = map_snapshot_markers(&daily_dates, &snap_pairs);

    let day_map: BTreeMap<&str, &mierutok::core::models::DailyStats> =
        prof.by_day.iter().map(|d| (d.date.as_str(), d)).collect();

    let (active_day_str, active_mode) = if let Some(h) = view.hovered_profiler_day.as_deref() {
        (Some(h), if is_ja { "ホバー詳細" } else { "Hover" })
    } else if let Some(p) = view.pinned_profiler_day.as_deref() {
        (Some(p), if is_ja { "ピン留め" } else { "Pinned" })
    } else {
        (
            cold_daily_slice
                .last()
                .or_else(|| daily_slice.last())
                .map(|d| d.date.as_str()),
            if is_ja { "最新日" } else { "Latest" },
        )
    };
    let active_day_stats = active_day_str.and_then(|k| day_map.get(k).copied());
    let active_day_snaps: Vec<String> = active_day_str
        .map(|k| {
            let mut merged = cold_snap_markers.get(k).cloned().unwrap_or_default();
            if let Some(extra) = daily_snap_markers.get(k) {
                for lbl in extra {
                    if !merged.contains(lbl) {
                        merged.push(lbl.clone());
                    }
                }
            }
            merged
        })
        .unwrap_or_default();

    div()
        .id("tab-scroll-profiler")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .p(px(18.0))
        .flex()
        .flex_col()
        .gap(px(14.0))
        // Streaming Stage 2 progress banner (non-blocking while Audit is already live)
        .when(view.scan_phase.is_profiling(), |el| {
            let progress_text = match view.scan_phase {
                ScanPhase::ScanningProfile { scanned, total } if total > 0 => {
                    if is_ja {
                        format!(
                            "セッションログをバックグラウンド解析中 ({scanned}/{total}) — 完了次第グラフと集計が自動反映されます"
                        )
                    } else {
                        format!(
                            "Profiling session logs in background ({scanned}/{total}) — charts will populate automatically when done"
                        )
                    }
                }
                _ => {
                    if is_ja {
                        "セッションログをバックグラウンド解析中 — 概要・固定費監査・ダイエット試算は先に操作できます".to_string()
                    } else {
                        "Profiling session logs in background — Overview, Audit, and Diet Simulator are already interactive".to_string()
                    }
                }
            };
            el.child(
                div()
                    .px(px(14.0))
                    .py(px(9.0))
                    .rounded(px(8.0))
                    .bg(t.accent_soft)
                    .border_1()
                    .border_color(t.accent_border)
                    .text_size(px(12.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.accent)
                    .child(progress_text),
            )
        })
        // Window Selector + Totals
        .child(
            card(t)
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_size(px(12.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.text_secondary)
                                .child(if is_ja { "集計期間:" } else { "Window:" }),
                        )
                        .children([7u32, 14, 30, 0].into_iter().map(|d| {
                            let active = view.days == d;
                            let label = if d == 0 {
                                if is_ja {
                                    "全期間 (All)".to_string()
                                } else {
                                    "All".to_string()
                                }
                            } else if is_ja {
                                format!("直近 {d} 日")
                            } else {
                                format!("Last {d}d")
                            };
                            filter_pill(
                                t,
                                SharedString::from(format!("days-{d}")),
                                label,
                                active,
                                cx.listener(move |this, _, _, cx| {
                                    this.set_days(d, cx);
                                }),
                            )
                        })),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(16.0))
                        .text_size(px(12.0))
                        .child(stat_inline(
                            t,
                            if is_ja { "新規入力" } else { "Uncached" },
                            fmt_num(prof.totals.uncached_input),
                            t.warning,
                        ))
                        .child(stat_inline(
                            t,
                            if is_ja { "キャッシュ読込" } else { "Cache Read" },
                            fmt_num(prof.totals.cache_read),
                            t.success,
                        ))
                        .child(stat_inline(
                            t,
                            if is_ja { "出力" } else { "Output" },
                            fmt_num(prof.totals.output),
                            t.accent,
                        ))
                        .child(stat_inline(
                            t,
                            if is_ja { "ヒット率" } else { "Hit Rate" },
                            format!("{:.1}%", prof.cache_hit_rate),
                            t.success,
                        )),
                ),
        )
        // First-Turn Cold-Start KPI Cards
        .child(
            div()
                .flex()
                .flex_row()
                .gap(px(12.0))
                .child(kpi_card(
                    t,
                    if is_ja {
                        "初回ターン実測 (中央値)"
                    } else {
                        "First-Turn Measured (Median)"
                    },
                    if ft.count > 0 {
                        format!("{} tok", fmt_num(ft.median))
                    } else if is_ja {
                        "データなし (0件)".to_string()
                    } else {
                        "No data (0)".to_string()
                    },
                    if ft.count > 0 {
                        if is_ja {
                            format!("コールドスタート {} セッション", ft.count)
                        } else {
                            format!("{} sessions (cold start)", ft.count)
                        }
                    } else {
                        "-".to_string()
                    },
                    t.accent,
                ))
                .child(kpi_card(
                    t,
                    if is_ja {
                        "初回ターン実測 (平均)"
                    } else {
                        "First-Turn Measured (Avg)"
                    },
                    if ft.count > 0 {
                        format!("{} tok", fmt_num(ft.avg))
                    } else if is_ja {
                        "データなし (0件)".to_string()
                    } else {
                        "No data (0)".to_string()
                    },
                    if ft.count > 0 {
                        if is_ja {
                            format!("最大 {} tok", fmt_num(ft.max))
                        } else {
                            format!("Max {} tok", fmt_num(ft.max))
                        }
                    } else {
                        "-".to_string()
                    },
                    t.warning,
                ))
                .child(kpi_card(
                    t,
                    if is_ja {
                        "初回ターン実測 (最小)"
                    } else {
                        "First-Turn Measured (Min)"
                    },
                    if ft.count > 0 {
                        format!("{} tok", fmt_num(ft.min))
                    } else if is_ja {
                        "データなし (0件)".to_string()
                    } else {
                        "No data (0)".to_string()
                    },
                    if is_ja {
                        "ベースライン下限 (固定費に近い値)".to_string()
                    } else {
                        "Baseline floor (closest to fixed cost)".to_string()
                    },
                    t.success,
                )),
        )
        // Daily Cold-Start First-Turn Trend Bar Chart (with Baseline, Snapshot Markers & Hover Inspector)
        .child(
            card(t)
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .flex_wrap()
                        .gap(px(8.0))
                        .child(section_title(
                            t,
                            if is_ja {
                                "初回ターン (コールドスタート) 日別推移"
                            } else {
                                "Daily First-Turn (Cold-Start) Trend"
                            },
                        ))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .flex_wrap()
                                .items_center()
                                .gap(px(12.0))
                                .text_size(px(11.0))
                                .text_color(t.text_muted)
                                .child(legend_dot(
                                    t.accent,
                                    if is_ja {
                                        "日別中央値 (input_tokens)"
                                    } else {
                                        "Daily Median (input_tokens)"
                                    },
                                ))
                                .when(baseline_tok > 0, |row| {
                                    let lbl = if is_ja {
                                        format!("固定費基準線 (~{} tok)", fmt_compact_k(baseline_tok))
                                    } else {
                                        format!("Fixed Baseline (~{} tok)", fmt_compact_k(baseline_tok))
                                    };
                                    row.child(legend_dot_owned(t.warning, lbl))
                                })
                                .when(!cold_snap_markers.is_empty() || !daily_snap_markers.is_empty(), |row| {
                                    row.child(legend_dot(
                                        t.purple,
                                        if is_ja {
                                            "スナップショット境界"
                                        } else {
                                            "Snapshot Marker"
                                        },
                                    ))
                                }),
                        ),
                )
                // Interactive Hover / Pin Detail Strip
                .child(render_profiler_hover_strip(
                    t,
                    active_day_stats,
                    active_mode,
                    baseline_tok,
                    &active_day_snaps,
                    view.pinned_profiler_day.is_some(),
                    is_ja,
                    cx,
                ))
                .child(if cold_daily_slice.is_empty() {
                    div()
                        .py(px(18.0))
                        .text_size(px(13.0))
                        .text_color(t.text_muted)
                        .child(if is_ja {
                            "初回ターン実測データがありません (0件)。"
                        } else {
                            "No first-turn measured data in selected window (0)."
                        })
                        .into_any_element()
                } else {
                    let chart_h = 120.0_f32;
                    let baseline_y = if baseline_tok > 0 {
                        ((baseline_tok as f32 / max_cold_med) * chart_h).clamp(2.0, chart_h - 2.0)
                    } else {
                        0.0
                    };
                    let needs_scroll = cold_daily_slice.len() > 14;
                    let scroll_min_w = (cold_daily_slice.len() as f32 * 52.0).max(1100.0);
                    let active_key = active_day_str.map(str::to_string);

                    div()
                        .id("profiler-cold-scroll")
                        .w_full()
                        .when(needs_scroll, |el| el.overflow_x_scroll())
                        .child(
                            div()
                                .relative()
                                .when(!needs_scroll, |el| el.w_full())
                                .when(needs_scroll, |el| el.w(px(scroll_min_w)))
                                .h(px(196.0))
                                .pt(px(22.0))
                                .flex()
                                .flex_row()
                                .items_end()
                                .gap(px(6.0))
                                .children(cold_daily_slice.into_iter().enumerate().map(|(idx, d)| {
                                    let dft = &d.first_turn_stats;
                                    let bar_h =
                                        ((dft.median as f32 / max_cold_med) * chart_h).max(4.0);
                                    let short_day = d.date.get(5..).unwrap_or(&d.date).to_string();
                                    let date_for_hover = d.date.clone();
                                    let date_for_click = d.date.clone();
                                    let is_active = active_key.as_deref() == Some(d.date.as_str());
                                    let snap_labels = cold_snap_markers.get(&d.date);
                                    let has_snap = snap_labels.is_some();
                                    let snap_badge = snap_labels.map(|v| {
                                        if v.len() == 1 {
                                            format!("◆ {}", truncate_chars(&v[0], 10))
                                        } else {
                                            format!("◆ {}+{}", truncate_chars(&v[0], 8), v.len() - 1)
                                        }
                                    });

                                    div()
                                        .id(SharedString::from(format!("cold-bar-{idx}")))
                                        .relative()
                                        .flex_1()
                                        .min_w(px(44.0))
                                        .px(px(2.0))
                                        .py(px(2.0))
                                        .rounded(px(5.0))
                                        .bg(if is_active {
                                            t.accent_soft
                                        } else {
                                            t.card_bg
                                        })
                                        .border_l_1()
                                        .border_color(if has_snap {
                                            t.purple
                                        } else {
                                            t.card_bg
                                        })
                                        .cursor_pointer()
                                        .on_hover(cx.listener(move |this, hovered, _, cx| {
                                            if *hovered {
                                                this.hovered_profiler_day =
                                                    Some(date_for_hover.clone());
                                            } else if this.hovered_profiler_day.as_deref()
                                                == Some(date_for_hover.as_str())
                                            {
                                                this.hovered_profiler_day = None;
                                            }
                                            cx.notify();
                                        }))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if this.pinned_profiler_day.as_deref()
                                                == Some(date_for_click.as_str())
                                            {
                                                this.pinned_profiler_day = None;
                                            } else {
                                                this.pinned_profiler_day =
                                                    Some(date_for_click.clone());
                                            }
                                            cx.notify();
                                        }))
                                        .flex()
                                        .flex_col()
                                        .items_center()
                                        .gap(px(3.0))
                                        .when_some(snap_badge, |col, tag| {
                                            col.child(
                                                div()
                                                    .absolute()
                                                    .top(px(-20.0))
                                                    .left(px(0.0))
                                                    .px(px(4.0))
                                                    .py(px(1.0))
                                                    .rounded(px(4.0))
                                                    .bg(t.purple_bg)
                                                    .border_1()
                                                    .border_color(t.purple)
                                                    .text_size(px(8.5))
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(t.purple)
                                                    .child(tag),
                                            )
                                        })
                                        .child(
                                            div()
                                                .text_size(px(10.0))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(if is_active {
                                                    t.text_primary
                                                } else {
                                                    t.accent
                                                })
                                                .child(fmt_compact_k(dft.median)),
                                        )
                                        .child(
                                            div()
                                                .w(px(26.0))
                                                .h(px(chart_h))
                                                .flex()
                                                .flex_col()
                                                .justify_end()
                                                .child(
                                                    div()
                                                        .w_full()
                                                        .h(px(bar_h))
                                                        .rounded_t(px(3.0))
                                                        .bg(if is_active {
                                                            t.success
                                                        } else {
                                                            t.accent
                                                        }),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(10.0))
                                                .font_weight(if is_active {
                                                    FontWeight::BOLD
                                                } else {
                                                    FontWeight::NORMAL
                                                })
                                                .text_color(if is_active {
                                                    t.text_primary
                                                } else {
                                                    t.text_muted
                                                })
                                                .child(short_day),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(9.0))
                                                .text_color(t.text_muted)
                                                .child(format!("n={}", dft.count)),
                                        )
                                }))
                                // Horizontal Fixed-Cost Baseline Reference Line (rendered over bars cleanly)
                                .when(baseline_tok > 0, |plot| {
                                    let bottom_px = 36.0 + baseline_y;
                                    plot.child(
                                        div()
                                            .absolute()
                                            .left_0()
                                            .right_0()
                                            .bottom(px(bottom_px))
                                            .h(px(2.0))
                                            .bg(t.warning),
                                    )
                                }),
                        )
                        .into_any_element()
                }),
        )
        // Daily Cache Efficiency Stacked Bar Chart (with Snapshot Markers, Avg Baseline & Hover Sync)
        .child(
            card(t)
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .flex_wrap()
                        .gap(px(8.0))
                        .child(section_title(
                            t,
                            if is_ja {
                                "日別トークン推移・キャッシュ効率"
                            } else {
                                "Daily Token Usage & Cache Efficiency"
                            },
                        ))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(12.0))
                                .text_size(px(11.0))
                                .text_color(t.text_muted)
                                .child(legend_dot(t.success, "Cache Read"))
                                .child(legend_dot(t.warning, "Uncached Input"))
                                .when(avg_daily_in > 0, |row| {
                                    let lbl = if is_ja {
                                        format!("日平均入力 ({})", fmt_compact_k(avg_daily_in))
                                    } else {
                                        format!("Daily Avg ({})", fmt_compact_k(avg_daily_in))
                                    };
                                    row.child(legend_dot_owned(t.accent, lbl))
                                }),
                        ),
                )
                .child(if daily_slice.is_empty() {
                    div()
                        .py(px(24.0))
                        .text_size(px(13.0))
                        .text_color(t.text_muted)
                        .child(if is_ja {
                            "対象期間のセッションログがありません。"
                        } else {
                            "No session logs in selected window."
                        })
                        .into_any_element()
                } else {
                    let chart_h = 132.0_f32;
                    let avg_y = ((avg_daily_in as f32 / max_daily_in) * chart_h)
                        .clamp(2.0, chart_h - 2.0);
                    let needs_scroll = daily_slice.len() > 14;
                    let scroll_min_w = (daily_slice.len() as f32 * 52.0).max(1100.0);
                    let active_key = active_day_str.map(str::to_string);

                    div()
                        .id("profiler-daily-scroll")
                        .w_full()
                        .when(needs_scroll, |el| el.overflow_x_scroll())
                        .child(
                            div()
                                .relative()
                                .when(!needs_scroll, |el| el.w_full())
                                .when(needs_scroll, |el| el.w(px(scroll_min_w)))
                                .h(px(198.0))
                                .pt(px(22.0))
                                .flex()
                                .flex_row()
                                .items_end()
                                .gap(px(6.0))
                                .children(daily_slice.into_iter().enumerate().map(|(idx, d)| {
                                    let cache_h =
                                        ((d.totals.cache_read as f32 / max_daily_in) * chart_h)
                                            .max(2.0);
                                    let uncached_h = ((d.totals.uncached_input as f32
                                        / max_daily_in)
                                        * chart_h)
                                        .max(if d.totals.uncached_input > 0 { 2.0 } else { 0.0 });
                                    let short_day = d.date.get(5..).unwrap_or(&d.date).to_string();
                                    let date_for_hover = d.date.clone();
                                    let date_for_click = d.date.clone();
                                    let is_active = active_key.as_deref() == Some(d.date.as_str());
                                    let snap_labels = daily_snap_markers.get(&d.date);
                                    let has_snap = snap_labels.is_some();
                                    let snap_badge = snap_labels.map(|v| {
                                        if v.len() == 1 {
                                            format!("◆ {}", truncate_chars(&v[0], 10))
                                        } else {
                                            format!("◆ {}+{}", truncate_chars(&v[0], 8), v.len() - 1)
                                        }
                                    });

                                    div()
                                        .id(SharedString::from(format!("daily-bar-{idx}")))
                                        .relative()
                                        .flex_1()
                                        .min_w(px(44.0))
                                        .px(px(2.0))
                                        .py(px(2.0))
                                        .rounded(px(5.0))
                                        .bg(if is_active {
                                            t.accent_soft
                                        } else {
                                            t.card_bg
                                        })
                                        .border_l_1()
                                        .border_color(if has_snap {
                                            t.purple
                                        } else {
                                            t.card_bg
                                        })
                                        .cursor_pointer()
                                        .on_hover(cx.listener(move |this, hovered, _, cx| {
                                            if *hovered {
                                                this.hovered_profiler_day =
                                                    Some(date_for_hover.clone());
                                            } else if this.hovered_profiler_day.as_deref()
                                                == Some(date_for_hover.as_str())
                                            {
                                                this.hovered_profiler_day = None;
                                            }
                                            cx.notify();
                                        }))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if this.pinned_profiler_day.as_deref()
                                                == Some(date_for_click.as_str())
                                            {
                                                this.pinned_profiler_day = None;
                                            } else {
                                                this.pinned_profiler_day =
                                                    Some(date_for_click.clone());
                                            }
                                            cx.notify();
                                        }))
                                        .flex()
                                        .flex_col()
                                        .items_center()
                                        .gap(px(3.0))
                                        .when_some(snap_badge, |col, tag| {
                                            col.child(
                                                div()
                                                    .absolute()
                                                    .top(px(-20.0))
                                                    .left(px(0.0))
                                                    .px(px(4.0))
                                                    .py(px(1.0))
                                                    .rounded(px(4.0))
                                                    .bg(t.purple_bg)
                                                    .border_1()
                                                    .border_color(t.purple)
                                                    .text_size(px(8.5))
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(t.purple)
                                                    .child(tag),
                                            )
                                        })
                                        .child(
                                            div()
                                                .w(px(26.0))
                                                .h(px(chart_h))
                                                .flex()
                                                .flex_col()
                                                .justify_end()
                                                .child(
                                                    div()
                                                        .w_full()
                                                        .h(px(uncached_h))
                                                        .rounded_t(px(3.0))
                                                        .bg(t.warning),
                                                )
                                                .child(
                                                    div().w_full().h(px(cache_h)).bg(t.success),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(10.0))
                                                .font_weight(if is_active {
                                                    FontWeight::BOLD
                                                } else {
                                                    FontWeight::NORMAL
                                                })
                                                .text_color(if is_active {
                                                    t.text_primary
                                                } else {
                                                    t.text_muted
                                                })
                                                .child(short_day),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(10.0))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(t.text_secondary)
                                                .child(format!("{:.0}%", d.cache_hit_rate)),
                                        )
                                }))
                                // Horizontal Daily Average Reference Line (rendered over bars cleanly)
                                .when(avg_daily_in > 0, |plot| {
                                    let bottom_px = 36.0 + avg_y;
                                    plot.child(
                                        div()
                                            .absolute()
                                            .left_0()
                                            .right_0()
                                            .bottom(px(bottom_px))
                                            .h(px(1.5))
                                            .bg(t.accent_border),
                                    )
                                }),
                        )
                        .into_any_element()
                }),
        )
        // By Model Table
        .child(
            card(t)
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(section_title(
                    t,
                    if is_ja {
                        "モデル別トークン集計"
                    } else {
                        "Usage by Model"
                    },
                ))
                .child(table_row_5(
                    t,
                    true,
                    "Agent / Model",
                    "Turns",
                    "Uncached",
                    "Cache Read",
                    "Hit %",
                ))
                .children(prof.by_model.iter().take(10).map(|m| {
                    table_row_5(
                        t,
                        false,
                        format!("[{}] {}", m.agent.display_name(), truncate_chars(&m.model, 34)),
                        fmt_num(m.totals.turns),
                        fmt_num(m.totals.uncached_input),
                        fmt_num(m.totals.cache_read),
                        format!("{:.1}%", m.cache_hit_rate),
                    )
                })),
        )
        // Bloated Tool Outputs TOP 10 (profile.by_tool)
        .child(render_tool_outputs_card(t, &prof.by_tool, is_ja))
        // Worst Sessions & Cache Expiry Events
        .child(
            div()
                .flex()
                .flex_row()
                .gap(px(12.0))
                .child(
                    card(t)
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(section_title(
                            t,
                            if is_ja {
                                "ワーストセッション TOP 8"
                            } else {
                                "Heaviest Sessions TOP 8"
                            },
                        ))
                        .children(prof.worst_sessions.iter().take(8).map(|s| {
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap(px(8.0))
                                .py(px(4.0))
                                .border_b_1()
                                .border_color(t.border_subtle)
                                .text_size(px(12.0))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_color(t.text_primary)
                                        .child(format!(
                                            "[{}] {} ({})",
                                            s.agent.display_name(),
                                            truncate_chars(&s.session_id, 14),
                                            truncate_chars(&s.primary_model, 18)
                                        )),
                                )
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(6.0))
                                        .when_some(s.first_turn_input_tokens, |el, ft_tok| {
                                            el.child(pill_badge(
                                                if is_ja {
                                                    format!("初回 {}", fmt_compact_k(ft_tok))
                                                } else {
                                                    format!("Cold {}", fmt_compact_k(ft_tok))
                                                },
                                                t.accent,
                                                t.accent_soft,
                                            ))
                                        })
                                        .child(
                                            div()
                                                .text_color(t.warning)
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .child(format!(
                                                    "{}t • {:.0}%",
                                                    fmt_num(s.totals.uncached_input),
                                                    s.cache_hit_rate
                                                )),
                                        ),
                                )
                        })),
                )
                .child(
                    card(t)
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(section_title(
                            t,
                            if is_ja {
                                format!(
                                    "キャッシュ失効イベント ({} 件)",
                                    prof.cache_expiries.len()
                                )
                            } else {
                                format!("Cache Expiry Events ({})", prof.cache_expiries.len())
                            },
                        ))
                        .children(if prof.cache_expiries.is_empty() {
                            vec![
                                div()
                                    .text_size(px(12.0))
                                    .text_color(t.text_muted)
                                    .child(if is_ja {
                                        "キャッシュ失効は検出されませんでした。"
                                    } else {
                                        "No cache expiry events detected."
                                    })
                                    .into_any_element(),
                            ]
                        } else {
                            prof.cache_expiries
                                .iter()
                                .take(8)
                                .map(|ev| {
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(8.0))
                                        .py(px(4.0))
                                        .border_b_1()
                                        .border_color(t.border_subtle)
                                        .text_size(px(12.0))
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .text_color(t.text_secondary)
                                                .child(format!(
                                                    "{} [{}] {} ({}s idle)",
                                                    ev.timestamp.format("%m-%d %H:%M"),
                                                    ev.agent.display_name(),
                                                    truncate_chars(&ev.model, 16),
                                                    ev.idle_seconds
                                                )),
                                        )
                                        .child(
                                            div()
                                                .flex_shrink_0()
                                                .text_color(t.danger)
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .child(format!(
                                                    "+{} tok",
                                                    fmt_num(ev.recharged_tokens)
                                                )),
                                        )
                                        .into_any_element()
                                })
                                .collect()
                        }),
                ),
        )
}

// ============================================================================
// Tab 4: Presets & Compare
// ============================================================================
pub fn render_presets_compare(
    view: &MieruTokView,
    cx: &mut Context<MieruTokView>,
) -> impl IntoElement {
    let t = view.theme;
    let is_ja = view.lang == Lang::Ja;
    let ordered_presets = ordered_preset_names(&view.presets);

    div()
        .id("tab-scroll-presets")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .p(px(18.0))
        .flex()
        .flex_col()
        .gap(px(14.0))
        // Section 1: Safe Preset Switcher (Dry-Run -> Confirm Modal -> Apply / Restore)
        .child(
            card(t)
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(section_title(
                            t,
                            if is_ja {
                                "安全プリセット切替 (Dry-Run プレビュー → 確認モーダル付き適用)"
                            } else {
                                "Safe Preset Switcher (Dry-Run Preview → Confirmed Apply)"
                            },
                        ))
                        .child(pill_badge(
                            if is_ja {
                                "自動バックアップ・1クリック Undo 対応"
                            } else {
                                "Auto-Backup & 1-Click Undo"
                            }
                            .to_string(),
                            t.success,
                            t.success_bg,
                        )),
                )
                // Preset selector cards (built-in + all custom presets from presets.toml)
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap(px(8.0))
                        .children(ordered_presets.into_iter().filter_map(|(pname, is_custom)| {
                            let def = view.presets.presets.get(&pname)?;
                            let active = view.selected_preset == pname;
                            let name_owned = pname.clone();
                            Some(
                                div()
                                    .id(SharedString::from(format!("preset-btn-{pname}")))
                                    .flex_1()
                                    .min_w(px(210.0))
                                    .p(px(10.0))
                                    .rounded(px(8.0))
                                    .bg(if active {
                                        t.accent_soft
                                    } else {
                                        t.card_elevated
                                    })
                                    .border_1()
                                    .border_color(if active {
                                        t.accent
                                    } else {
                                        t.border
                                    })
                                    .hover(|s| s.bg(t.card_hover))
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.select_preset_dry_run(name_owned.clone(), cx);
                                    }))
                                    .flex()
                                    .flex_col()
                                    .gap(px(3.0))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .justify_between()
                                            .gap(px(6.0))
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .gap(px(6.0))
                                                    .child(
                                                        div()
                                                            .text_size(px(14.0))
                                                            .font_weight(FontWeight::BOLD)
                                                            .text_color(if active {
                                                                t.accent
                                                            } else {
                                                                t.text_primary
                                                            })
                                                            .child(pname),
                                                    )
                                                    .when(is_custom, |el| {
                                                        el.child(pill_badge(
                                                            if is_ja {
                                                                "カスタム".to_string()
                                                            } else {
                                                                "Custom".to_string()
                                                            },
                                                            t.purple,
                                                            t.purple_bg,
                                                        ))
                                                    }),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(10.0))
                                                    .text_color(t.text_muted)
                                                    .child("Dry-Run"),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.0))
                                            .text_color(t.text_muted)
                                            .child(truncate_chars(&def.description, 48)),
                                    ),
                            )
                        })),
                )
                // Dry-Run Preview Box
                .child(render_dry_run_panel(view, cx))
                // Backup Restore Bar
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .pt(px(8.0))
                        .border_t_1()
                        .border_color(t.border_subtle)
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .flex_wrap()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(t.text_secondary)
                                        .child(if is_ja {
                                            "バックアップ復元:"
                                        } else {
                                            "Backups:"
                                        }),
                                )
                                .children(if view.backups.is_empty() {
                                    vec![
                                        div()
                                            .text_size(px(12.0))
                                            .text_color(t.text_muted)
                                            .child(if is_ja {
                                                "なし（初回適用時に自動作成）"
                                            } else {
                                                "None yet (created on first apply)"
                                            })
                                            .into_any_element(),
                                    ]
                                } else {
                                    view.backups
                                        .iter()
                                        .take(5)
                                        .map(|b| {
                                            let selected = view.selected_backup.as_deref() == Some(b.as_str());
                                            let b_owned = b.clone();
                                            filter_pill(
                                                t,
                                                SharedString::from(format!("bkp-{b}")),
                                                b.clone(),
                                                selected,
                                                cx.listener(move |this, _, _, cx| {
                                                    this.selected_backup = Some(b_owned.clone());
                                                    cx.notify();
                                                }),
                                            )
                                            .into_any_element()
                                        })
                                        .collect()
                                }),
                        )
                        .child(
                            div()
                                .id("btn-restore-backup")
                                .flex_shrink_0()
                                .px(px(12.0))
                                .py(px(6.0))
                                .rounded(px(6.0))
                                .bg(t.card_elevated)
                                .border_1()
                                .border_color(t.border)
                                .text_size(px(12.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(if view.selected_backup.is_some() {
                                    t.text_primary
                                } else {
                                    t.text_muted
                                })
                                .hover(|s| s.bg(t.card_hover))
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.request_restore_confirm(cx);
                                }))
                                .child(if is_ja { "選択復元..." } else { "Restore..." }),
                        ),
                ),
        )
        // Section 2: Snapshots & Before/After Compare
        .child(
            card(t)
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .child(section_title(
                            t,
                            if is_ja {
                                "スナップショット保存 ＆ Before/After 比較"
                            } else {
                                "Snapshots & Before/After Compare"
                            },
                        ))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(div().w(px(210.0)).child(view.snapshot_name_input.clone()))
                                .child(
                                    div()
                                        .id("btn-save-snapshot")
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
                                            this.save_current_snapshot(cx);
                                        }))
                                        .child(if is_ja {
                                            "スナップショット保存"
                                        } else {
                                            "Save Snapshot"
                                        }),
                                ),
                        ),
                )
                // Before / After Pickers (After includes unsaved Live state)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(snapshot_picker_row(
                            t,
                            "Before:",
                            "before",
                            &view.snapshots,
                            view.before_snapshot.as_deref(),
                            None,
                            is_ja,
                            cx,
                        ))
                        .child(snapshot_picker_row(
                            t,
                            "After:",
                            "after",
                            &view.snapshots,
                            view.after_snapshot.as_deref(),
                            view.report
                                .as_ref()
                                .map(|r| r.audit.total_estimated_tokens),
                            is_ja,
                            cx,
                        )),
                )
                // Compare Diff View
                .child(render_compare_panel(view)),
        )
        // Section 3: Self-Contained HTML Export & Open
        .child(
            card(t)
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(section_title(
                            t,
                            if is_ja {
                                "自己完結 HTML レポート出力"
                            } else {
                                "Self-Contained HTML Export"
                            },
                        ))
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(t.text_muted)
                                .child(if is_ja {
                                    "外部 CDN ゼロ・インライン SVG グラフ付きの単一 HTML を書き出し、そのままブラウザで閲覧できます。"
                                } else {
                                    "Exports a single offline HTML file with inline SVG charts and opens it in your browser."
                                }),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .flex_shrink_0()
                        .child(action_btn(
                            t,
                            "btn-export-report-html",
                            if is_ja { "総合レポート HTML 保存" } else { "Export Report HTML" },
                            false,
                            cx.listener(|this, _, _, cx| {
                                this.export_html_dialog(false, true, cx);
                            }),
                        ))
                        .child(action_btn(
                            t,
                            "btn-export-diff-html",
                            if is_ja { "Before/After 差分 HTML 保存" } else { "Export Diff HTML" },
                            false,
                            cx.listener(|this, _, _, cx| {
                                this.export_html_dialog(true, true, cx);
                            }),
                        ))
                        .when(view.last_exported_html.is_some(), |el| {
                            el.child(action_btn(
                                t,
                                "btn-open-browser",
                                if is_ja { "ブラウザで開く" } else { "Open in Browser" },
                                true,
                                cx.listener(|this, _, _, cx| {
                                    this.open_last_html(cx);
                                }),
                            ))
                        }),
                ),
        )
}

fn render_dry_run_panel(
    view: &MieruTokView,
    cx: &mut Context<MieruTokView>,
) -> impl IntoElement {
    let t = view.theme;
    let is_ja = view.lang == Lang::Ja;
    let Some(plan) = &view.preset_plan else {
        return div()
            .p(px(12.0))
            .rounded(px(8.0))
            .bg(t.card_elevated)
            .text_size(px(12.0))
            .text_color(t.text_muted)
            .child(if is_ja {
                "プリセットをクリックすると Dry-Run 差分をここに表示します。"
            } else {
                "Click a preset above to preview its Dry-Run diff."
            })
            .into_any_element();
    };

    let has_changes = !plan.changes.is_empty();
    let delta_color = if plan.estimated_fixed_delta < 0 {
        t.success
    } else if plan.estimated_fixed_delta > 0 {
        t.warning
    } else {
        t.text_muted
    };

    div()
        .p(px(12.0))
        .rounded(px(8.0))
        .bg(t.card_elevated)
        .border_1()
        .border_color(t.border_subtle)
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(px(13.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(t.text_primary)
                                .child(format!(
                                    "[DRY-RUN] {} — {} → {} tok ({} tok) | Lazy: {} tok",
                                    plan.preset_name,
                                    fmt_num(plan.current_fixed_tokens),
                                    fmt_num(plan.projected_fixed_tokens),
                                    fmt_signed(plan.estimated_fixed_delta),
                                    fmt_signed(plan.estimated_lazy_delta),
                                )),
                        )
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(delta_color)
                                .child(if has_changes {
                                    if is_ja {
                                        format!(
                                            "{} 件の変更予定（まだファイルは書き換えられていません）",
                                            plan.changes.len()
                                        )
                                    } else {
                                        format!(
                                            "{} planned changes (no files modified yet)",
                                            plan.changes.len()
                                        )
                                    }
                                } else if is_ja {
                                    "現在の設定はすでにこのプリセットと一致しています（変更なし）".to_string()
                                } else {
                                    "Current configuration already matches this preset".to_string()
                                }),
                        ),
                )
                .child(
                    div()
                        .id("btn-apply-preset")
                        .flex_shrink_0()
                        .px(px(14.0))
                        .py(px(7.0))
                        .rounded(px(6.0))
                        .bg(if has_changes { t.accent } else { t.track_bg })
                        .text_size(px(12.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(if has_changes {
                            t.accent_text
                        } else {
                            t.text_muted
                        })
                        .when(has_changes, |el| {
                            el.cursor_pointer().on_click(cx.listener(|this, _, _, cx| {
                                this.request_apply_confirm(cx);
                            }))
                        })
                        .child(if is_ja {
                            format!("'{}' を適用...", plan.preset_name)
                        } else {
                            format!("Apply '{}'...", plan.preset_name)
                        }),
                ),
        )
        .children(plan.changes.iter().map(|ch| {
            let turning_off = !ch.after_enabled;
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .py(px(3.0))
                .text_size(px(12.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(pill_badge(ch.kind.clone(), t.text_secondary, t.card_bg))
                        .child(
                            div()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.text_primary)
                                .child(ch.name.clone()),
                        )
                        .child(pill_badge(
                            if turning_off { "ON → OFF" } else { "OFF → ON" }.to_string(),
                            if turning_off { t.success } else { t.warning },
                            if turning_off {
                                t.success_bg
                            } else {
                                t.warning_bg
                            },
                        )),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .text_color(if ch.estimated_fixed_delta <= 0 {
                            t.success
                        } else {
                            t.warning
                        })
                        .child(format!(
                            "fixed {} tok{}",
                            fmt_signed(ch.estimated_fixed_delta),
                            if ch.estimated_lazy_delta != 0 {
                                format!(", lazy {} tok", fmt_signed(ch.estimated_lazy_delta))
                            } else {
                                String::new()
                            }
                        )),
                )
        }))
        .into_any_element()
}

fn render_compare_panel(view: &MieruTokView) -> impl IntoElement {
    let t = view.theme;
    let is_ja = view.lang == Lang::Ja;
    let Some(cmp) = &view.compare_report else {
        return div()
            .p(px(14.0))
            .rounded(px(8.0))
            .bg(t.card_elevated)
            .text_size(px(12.0))
            .text_color(t.text_muted)
            .child(if is_ja {
                "比較する Before / After スナップショットを 2 点選択してください。"
            } else {
                "Select Before and After snapshots above to view their delta."
            })
            .into_any_element();
    };

    let is_live_after = view.after_snapshot.as_deref() == Some(LIVE_AFTER_KEY);
    let fixed_before = cmp.fixed_tokens.before.max(0) as u64;
    let fixed_after = cmp.fixed_tokens.after.max(0) as u64;
    let fixed_max = fixed_before.max(fixed_after).max(1) as f32;
    let fixed_badge_fg = if cmp.fixed_tokens.delta <= 0 {
        t.success
    } else {
        t.danger
    };
    let fixed_badge_bg = if cmp.fixed_tokens.delta <= 0 {
        t.success_bg
    } else {
        t.danger_bg
    };

    div()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(px(13.5))
                                .font_weight(FontWeight::BOLD)
                                .text_color(t.accent)
                                .child(format!("{}  →  {}", cmp.before_label, cmp.after_label)),
                        )
                        .when(is_live_after, |el| {
                            el.child(pill_badge(
                                if is_ja { "LIVE 比較中" } else { "LIVE COMPARE" }.to_string(),
                                t.success,
                                t.success_bg,
                            ))
                        }),
                )
                .child(
                    div()
                        .px(px(10.0))
                        .py(px(3.0))
                        .rounded(px(999.0))
                        .bg(fixed_badge_bg)
                        .border_1()
                        .border_color(fixed_badge_fg)
                        .text_size(px(12.5))
                        .font_weight(FontWeight::BOLD)
                        .text_color(fixed_badge_fg)
                        .child(format!(
                            "{:+.1}% ({} tok)",
                            cmp.fixed_tokens.delta_pct,
                            fmt_signed(cmp.fixed_tokens.delta)
                        )),
                ),
        )
        // Visual Before vs After Horizontal Bar Comparison
        .child(
            div()
                .p(px(12.0))
                .rounded(px(8.0))
                .bg(t.card_elevated)
                .border_1()
                .border_color(t.border_subtle)
                .flex()
                .flex_col()
                .gap(px(7.0))
                .child(compare_bar_row(
                    t,
                    "Before",
                    &cmp.before_label,
                    fixed_before,
                    fixed_max,
                    t.warning,
                ))
                .child(compare_bar_row(
                    t,
                    "After",
                    &cmp.after_label,
                    fixed_after,
                    fixed_max,
                    if cmp.fixed_tokens.delta <= 0 {
                        t.success
                    } else {
                        t.danger
                    },
                )),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .gap(px(10.0))
                .child(kpi_card(
                    t,
                    if is_ja { "確定固定費 差分" } else { "Fixed Cost Delta" },
                    format!(
                        "{} tok ({:+.1}%)",
                        fmt_signed(cmp.fixed_tokens.delta),
                        cmp.fixed_tokens.delta_pct
                    ),
                    format!(
                        "{} → {} tok",
                        fmt_num(cmp.fixed_tokens.before.max(0) as u64),
                        fmt_num(cmp.fixed_tokens.after.max(0) as u64)
                    ),
                    if cmp.fixed_tokens.delta <= 0 {
                        t.success
                    } else {
                        t.danger
                    },
                ))
                .child(kpi_card(
                    t,
                    if is_ja { "Lazy ポテンシャル" } else { "Lazy Potential" },
                    format!(
                        "{} tok ({:+.1}%)",
                        fmt_signed(cmp.lazy_potential_tokens.delta),
                        cmp.lazy_potential_tokens.delta_pct
                    ),
                    format!(
                        "{} → {} tok",
                        fmt_num(cmp.lazy_potential_tokens.before.max(0) as u64),
                        fmt_num(cmp.lazy_potential_tokens.after.max(0) as u64)
                    ),
                    if cmp.lazy_potential_tokens.delta <= 0 {
                        t.success
                    } else {
                        t.warning
                    },
                ))
                .child(kpi_card(
                    t,
                    if is_ja { "キャッシュ率 変化" } else { "Cache Hit Rate" },
                    format!("{:+.1} pt", cmp.cache_hit_rate_delta_pts),
                    format!(
                        "{:.1}% → {:.1}%",
                        cmp.cache_hit_rate_before, cmp.cache_hit_rate_after
                    ),
                    if cmp.cache_hit_rate_delta_pts >= 0.0 {
                        t.success
                    } else {
                        t.danger
                    },
                ))
                .child(kpi_card(
                    t,
                    if is_ja { "キャッシュ失効" } else { "Cache Expiries" },
                    format!("{} events", fmt_signed(cmp.cache_expiry_count.delta)),
                    format!(
                        "{} → {} ({} tok)",
                        cmp.cache_expiry_count.before,
                        cmp.cache_expiry_count.after,
                        fmt_signed(cmp.recharged_tokens.delta)
                    ),
                    if cmp.cache_expiry_count.delta <= 0 {
                        t.success
                    } else {
                        t.danger
                    },
                )),
        )
        // Measured First-Turn Before/After Block
        .child(render_first_turn_compare_block(t, &cmp.first_turn, is_ja))
        .child(
            div()
                .flex()
                .flex_row()
                .gap(px(12.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .p(px(10.0))
                        .rounded(px(8.0))
                        .bg(t.card_elevated)
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(
                            div()
                                .text_size(px(12.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.text_secondary)
                                .child(if is_ja {
                                    "カテゴリ別差分"
                                } else {
                                    "Delta by Category"
                                }),
                        )
                        .children(cmp.by_category.iter().map(|c| {
                            delta_row(
                                t,
                                c.name.clone(),
                                c.before_tokens,
                                c.after_tokens,
                                c.delta_tokens,
                            )
                        })),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .p(px(10.0))
                        .rounded(px(8.0))
                        .bg(t.card_elevated)
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(
                            div()
                                .text_size(px(12.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.text_secondary)
                                .child(if is_ja {
                                    "増減アイテム TOP 10"
                                } else {
                                    "Top 10 Changed Items"
                                }),
                        )
                        .children(if cmp.changed_items.is_empty() {
                            vec![
                                div()
                                    .text_size(px(12.0))
                                    .text_color(t.text_muted)
                                    .child(if is_ja {
                                        "差分アイテムはありません。"
                                    } else {
                                        "No item-level changes."
                                    })
                                    .into_any_element(),
                            ]
                        } else {
                            cmp.changed_items
                                .iter()
                                .take(10)
                                .map(|c| {
                                    delta_row(
                                        t,
                                        truncate_chars(&c.name, 36),
                                        c.before_tokens,
                                        c.after_tokens,
                                        c.delta_tokens,
                                    )
                                    .into_any_element()
                                })
                                .collect()
                        }),
                ),
        )
        .into_any_element()
}

// ============================================================================
// Shared UI Helpers
// ============================================================================
fn render_first_turn_compare_block(
    t: Theme,
    ft: &FirstTurnCompare,
    is_ja: bool,
) -> impl IntoElement {
    let header_title = if is_ja {
        "初回ターン実測 (Before 以前 vs After 以降)"
    } else {
        "First-Turn Measured (<= Before vs >= After)"
    };
    let count_badge = if is_ja {
        format!("Before {} 件 / After {} 件", ft.before.count, ft.after.count)
    } else {
        format!("Before {} / After {} sessions", ft.before.count, ft.after.count)
    };

    let mut box_el = div()
        .p(px(12.0))
        .rounded(px(8.0))
        .bg(t.card_elevated)
        .border_1()
        .border_color(t.border_subtle)
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(t.text_primary)
                        .child(header_title),
                )
                .child(pill_badge(count_badge, t.accent, t.accent_soft)),
        );

    if ft.before.count == 0 && ft.after.count == 0 {
        box_el = box_el.child(
            div()
                .text_size(px(12.0))
                .text_color(t.text_muted)
                .child(if is_ja {
                    "該当期間のセッション実測データがありません (0件)。"
                } else {
                    "No measured first-turn session data in these windows (0)."
                }),
        );
    } else {
        box_el = box_el.child(
            div()
                .flex()
                .flex_row()
                .gap(px(10.0))
                .child(first_turn_metric_tile(
                    t,
                    if is_ja { "中央値 (Median)" } else { "Median" },
                    ft.before.count,
                    ft.before.median,
                    ft.after.count,
                    ft.after.median,
                    ft.median_delta.as_ref(),
                    is_ja,
                ))
                .child(first_turn_metric_tile(
                    t,
                    if is_ja { "平均値 (Avg)" } else { "Average" },
                    ft.before.count,
                    ft.before.avg,
                    ft.after.count,
                    ft.after.avg,
                    ft.avg_delta.as_ref(),
                    is_ja,
                ))
                .child(first_turn_metric_tile(
                    t,
                    if is_ja { "最小値 (Min)" } else { "Minimum" },
                    ft.before.count,
                    ft.before.min,
                    ft.after.count,
                    ft.after.min,
                    ft.min_delta.as_ref(),
                    is_ja,
                )),
        );
    }
    box_el
}

#[allow(clippy::too_many_arguments)]
fn first_turn_metric_tile(
    t: Theme,
    label: &'static str,
    before_count: usize,
    before_val: u64,
    after_count: usize,
    after_val: u64,
    delta: Option<&MetricDelta>,
    is_ja: bool,
) -> impl IntoElement {
    let fmt_side = |cnt: usize, v: u64| -> String {
        if cnt > 0 {
            format!("{} tok", fmt_num(v))
        } else if is_ja {
            "データなし (0件)".to_string()
        } else {
            "No data (0)".to_string()
        }
    };
    let (delta_text, delta_color) = match delta {
        Some(m) => (
            format!("{} tok ({:+.1}%)", fmt_signed(m.delta), m.delta_pct),
            if m.delta <= 0 { t.success } else { t.danger },
        ),
        None => (
            if is_ja {
                "比較データ不足".to_string()
            } else {
                "Insufficient data".to_string()
            },
            t.text_muted,
        ),
    };

    div()
        .flex_1()
        .min_w_0()
        .p(px(10.0))
        .rounded(px(6.0))
        .bg(t.card_bg)
        .border_1()
        .border_color(t.border_subtle)
        .flex()
        .flex_col()
        .gap(px(3.0))
        .child(div().text_size(px(11.0)).text_color(t.text_muted).child(label))
        .child(
            div()
                .text_size(px(15.0))
                .font_weight(FontWeight::BOLD)
                .text_color(delta_color)
                .child(delta_text),
        )
        .child(
            div()
                .text_size(px(11.0))
                .text_color(t.text_secondary)
                .child(format!(
                    "{} → {}",
                    fmt_side(before_count, before_val),
                    fmt_side(after_count, after_val)
                )),
        )
}

fn card(t: Theme) -> gpui::Div {
    div()
        .p(px(14.0))
        .rounded(px(10.0))
        .bg(t.card_bg)
        .border_1()
        .border_color(t.border)
}

fn section_title(t: Theme, text: impl Into<SharedString>) -> impl IntoElement {
    div()
        .text_size(px(14.0))
        .font_weight(FontWeight::BOLD)
        .text_color(t.text_primary)
        .child(text.into())
}

fn kpi_card(
    t: Theme,
    label: &'static str,
    value: String,
    sub: String,
    accent: Hsla,
) -> impl IntoElement {
    card(t)
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(div().text_size(px(11.0)).text_color(t.text_muted).child(label))
        .child(
            div()
                .text_size(px(20.0))
                .font_weight(FontWeight::BOLD)
                .text_color(accent)
                .child(value),
        )
        .child(div().text_size(px(11.0)).text_color(t.text_muted).child(sub))
}

fn bar_chart_card(
    t: Theme,
    title: &'static str,
    groups: &[GroupCostSummary],
    total: u64,
    bar_color: Hsla,
) -> impl IntoElement {
    let denom = total.max(1) as f32;
    card(t)
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(section_title(t, title))
        .children(groups.iter().take(6).map(|g| {
            let ratio = (g.estimated_tokens as f32 / denom).clamp(0.0, 1.0);
            let pct = ratio * 100.0;
            div()
                .flex()
                .flex_col()
                .gap(px(3.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .text_size(px(12.0))
                        .child(
                            div()
                                .text_color(t.text_secondary)
                                .child(format!("{} ({})", g.name, g.count)),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.text_primary)
                                .child(format!(
                                    "{} tok ({:.0}%)",
                                    fmt_num(g.estimated_tokens),
                                    pct
                                )),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .h(px(8.0))
                        .rounded(px(4.0))
                        .bg(t.track_bg)
                        .child(
                            div()
                                .h_full()
                                .w(gpui::relative(ratio.max(0.01)))
                                .rounded(px(4.0))
                                .bg(bar_color),
                        ),
                )
        }))
}

fn pill_badge(text: String, fg: Hsla, bg: Hsla) -> impl IntoElement {
    div()
        .flex_shrink_0()
        .px(px(6.0))
        .py(px(1.0))
        .rounded(px(999.0))
        .bg(bg)
        .text_size(px(10.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(fg)
        .child(text)
}

fn filter_pill(
    t: Theme,
    id: impl Into<SharedString>,
    label: String,
    active: bool,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .id(id.into())
        .flex_shrink_0()
        .px(px(9.0))
        .py(px(4.0))
        .rounded(px(999.0))
        .bg(if active { t.accent_soft } else { t.card_elevated })
        .border_1()
        .border_color(if active { t.accent } else { t.border })
        .text_size(px(11.0))
        .font_weight(if active {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::NORMAL
        })
        .text_color(if active { t.accent } else { t.text_secondary })
        .hover(|s| s.bg(t.card_hover))
        .cursor_pointer()
        .on_click(on_click)
        .child(label)
}

fn action_btn(
    t: Theme,
    id: &'static str,
    label: &'static str,
    primary: bool,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .flex_shrink_0()
        .px(px(12.0))
        .py(px(7.0))
        .rounded(px(6.0))
        .bg(if primary { t.accent } else { t.card_elevated })
        .border_1()
        .border_color(if primary { t.accent } else { t.border })
        .text_size(px(12.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(if primary {
            t.accent_text
        } else {
            t.text_primary
        })
        .hover(|s| if primary { s } else { s.bg(t.card_hover) })
        .cursor_pointer()
        .on_click(on_click)
        .child(label)
}

fn agent_filter_btn(
    t: Theme,
    target: Option<AgentKind>,
    label: &'static str,
    current: Option<AgentKind>,
    cx: &mut Context<MieruTokView>,
) -> impl IntoElement {
    filter_pill(
        t,
        SharedString::from(format!("ag-{label}")),
        label.to_string(),
        current == target,
        cx.listener(move |this, _, _, cx| {
            this.filter_agent = target;
            cx.notify();
        }),
    )
}

fn cat_filter_btn(
    t: Theme,
    target: Option<CostCategory>,
    label: &'static str,
    current: Option<CostCategory>,
    cx: &mut Context<MieruTokView>,
) -> impl IntoElement {
    filter_pill(
        t,
        SharedString::from(format!("cat-{label}")),
        label.to_string(),
        current == target,
        cx.listener(move |this, _, _, cx| {
            this.filter_category = target;
            cx.notify();
        }),
    )
}

#[allow(clippy::too_many_arguments)]
fn render_profiler_hover_strip(
    t: Theme,
    stats: Option<&mierutok::core::models::DailyStats>,
    mode_badge: &'static str,
    baseline_tok: u64,
    snap_labels: &[String],
    is_pinned: bool,
    is_ja: bool,
    cx: &mut Context<MieruTokView>,
) -> impl IntoElement {
    let Some(d) = stats else {
        return div()
            .px(px(10.0))
            .py(px(7.0))
            .rounded(px(6.0))
            .bg(t.card_elevated)
            .text_size(px(11.5))
            .text_color(t.text_muted)
            .child(if is_ja {
                "バーにマウスを合わせると日別の詳細指標（初回ターン実測・セッション数・ベースライン比）を表示します"
            } else {
                "Hover or click any bar to inspect daily first-turn tokens, session count, and baseline ratio"
            })
            .into_any_element();
    };

    let dft = &d.first_turn_stats;
    let ratio_text = if dft.count > 0 {
        match baseline_ratio(dft.median, baseline_tok) {
            Some(r) => {
                let diff = dft.median as i64 - baseline_tok as i64;
                format!("{:.2}x ({} tok)", r, fmt_signed(diff))
            }
            None => "-".to_string(),
        }
    } else {
        "-".to_string()
    };

    div()
        .px(px(10.0))
        .py(px(7.0))
        .rounded(px(7.0))
        .bg(t.card_elevated)
        .border_1()
        .border_color(t.border_subtle)
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .flex_wrap()
        .gap(px(10.0))
        .text_size(px(11.5))
        .child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(12.0))
                .child(pill_badge(mode_badge.to_string(), t.accent, t.accent_soft))
                .child(
                    div()
                        .font_weight(FontWeight::BOLD)
                        .text_color(t.text_primary)
                        .child(d.date.clone()),
                )
                .child(stat_inline(
                    t,
                    if is_ja { "初回中央値:" } else { "1st-Turn Med:" },
                    if dft.count > 0 {
                        format!(
                            "{} tok (min {} / max {})",
                            fmt_num(dft.median),
                            fmt_compact_k(dft.min),
                            fmt_compact_k(dft.max)
                        )
                    } else {
                        "-".to_string()
                    },
                    t.accent,
                ))
                .child(stat_inline(
                    t,
                    if is_ja { "セッション:" } else { "Sessions:" },
                    format!("{}", dft.count),
                    t.text_primary,
                ))
                .child(stat_inline(
                    t,
                    if is_ja { "ベースライン比:" } else { "vs Baseline:" },
                    ratio_text,
                    t.warning,
                ))
                .child(stat_inline(
                    t,
                    if is_ja { "キャッシュ率:" } else { "Cache Hit:" },
                    format!("{:.1}% ({}t)", d.cache_hit_rate, fmt_compact_k(d.totals.total_input())),
                    t.success,
                ))
                .when(!snap_labels.is_empty(), |row| {
                    row.child(pill_badge(
                        format!("◆ {}", snap_labels.join(", ")),
                        t.purple,
                        t.purple_bg,
                    ))
                }),
        )
        .when(is_pinned, |row| {
            row.child(
                div()
                    .id("btn-profiler-unpin")
                    .px(px(7.0))
                    .py(px(2.0))
                    .rounded(px(4.0))
                    .bg(t.card_bg)
                    .border_1()
                    .border_color(t.border)
                    .text_size(px(10.5))
                    .text_color(t.text_secondary)
                    .hover(|s| s.bg(t.card_hover))
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.pinned_profiler_day = None;
                        cx.notify();
                    }))
                    .child(if is_ja { "ピン解除" } else { "Unpin" }),
            )
        })
        .into_any_element()
}

fn compare_bar_row(
    t: Theme,
    side: &'static str,
    label: &str,
    tokens: u64,
    max_tokens: f32,
    color: Hsla,
) -> impl IntoElement {
    let frac = (tokens as f32 / max_tokens).clamp(0.01, 1.0);
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(10.0))
        .child(
            div()
                .w(px(150.0))
                .flex_shrink_0()
                .text_size(px(11.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.text_secondary)
                .child(format!("{side}: {}", truncate_chars(label, 14))),
        )
        .child(
            div()
                .flex_1()
                .h(px(14.0))
                .rounded(px(4.0))
                .bg(t.track_bg)
                .overflow_hidden()
                .child(
                    div()
                        .h_full()
                        .w(gpui::relative(frac))
                        .rounded(px(4.0))
                        .bg(color),
                ),
        )
        .child(
            div()
                .w(px(110.0))
                .flex_shrink_0()
                .text_right()
                .text_size(px(12.0))
                .font_weight(FontWeight::BOLD)
                .text_color(color)
                .child(format!("{} tok", fmt_num(tokens))),
        )
}

#[allow(clippy::too_many_arguments)]
fn snapshot_picker_row(
    t: Theme,
    title: &'static str,
    side: &'static str,
    snapshots: &[mierutok::core::snapshot::SnapshotMeta],
    selected: Option<&str>,
    live_fixed_tokens: Option<u64>,
    is_ja: bool,
    cx: &mut Context<MieruTokView>,
) -> impl IntoElement {
    let is_before = side == "before";
    let live_active = selected == Some(LIVE_AFTER_KEY);
    div()
        .flex()
        .flex_row()
        .items_center()
        .flex_wrap()
        .gap(px(6.0))
        .child(
            div()
                .w(px(52.0))
                .flex_shrink_0()
                .text_size(px(12.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.text_secondary)
                .child(title),
        )
        .when(!is_before, |row| {
            let live_label = match live_fixed_tokens {
                Some(tok) => {
                    if is_ja {
                        format!("● 現在 (Live: {}t)", fmt_num(tok))
                    } else {
                        format!("● Current (Live: {}t)", fmt_num(tok))
                    }
                }
                None => {
                    if is_ja {
                        "● 現在 (Live)".to_string()
                    } else {
                        "● Current (Live)".to_string()
                    }
                }
            };
            row.child(
                div()
                    .id("snap-after-live")
                    .flex_shrink_0()
                    .px(px(10.0))
                    .py(px(4.0))
                    .rounded(px(999.0))
                    .bg(if live_active {
                        t.success_bg
                    } else {
                        t.card_elevated
                    })
                    .border_1()
                    .border_color(if live_active { t.success } else { t.border })
                    .text_size(px(11.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(if live_active {
                        t.success
                    } else {
                        t.text_primary
                    })
                    .hover(|s| s.bg(t.card_hover))
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.select_compare_pair(None, Some(LIVE_AFTER_KEY.to_string()), cx);
                    }))
                    .child(live_label),
            )
        })
        .children(snapshots.iter().take(10).map(|s| {
            let active = selected == Some(s.label.as_str());
            let label = s.label.clone();
            filter_pill(
                t,
                SharedString::from(format!("snap-{side}-{}", s.label)),
                format!("{} ({}t)", s.label, fmt_num(s.fixed_tokens)),
                active,
                cx.listener(move |this, _, _, cx| {
                    if is_before {
                        this.select_compare_pair(Some(label.clone()), None, cx);
                    } else {
                        this.select_compare_pair(None, Some(label.clone()), cx);
                    }
                }),
            )
        }))
}

fn delta_row(t: Theme, name: String, before: u64, after: u64, delta: i64) -> impl IntoElement {
    let delta_color = if delta < 0 {
        t.success
    } else if delta > 0 {
        t.danger
    } else {
        t.text_muted
    };
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .py(px(3.0))
        .border_b_1()
        .border_color(t.border_subtle)
        .text_size(px(11.0))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_color(t.text_primary)
                .child(name),
        )
        .child(
            div()
                .flex_shrink_0()
                .text_color(t.text_muted)
                .child(format!("{} → {}", fmt_num(before), fmt_num(after))),
        )
        .child(
            div()
                .w(px(72.0))
                .flex_shrink_0()
                .text_right()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(delta_color)
                .child(fmt_signed(delta)),
        )
}

fn table_row_5(
    t: Theme,
    is_header: bool,
    c1: impl Into<SharedString>,
    c2: impl Into<SharedString>,
    c3: impl Into<SharedString>,
    c4: impl Into<SharedString>,
    c5: impl Into<SharedString>,
) -> impl IntoElement {
    let color = if is_header {
        t.text_muted
    } else {
        t.text_primary
    };
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .py(px(4.0))
        .border_b_1()
        .border_color(if is_header {
            t.border
        } else {
            t.border_subtle
        })
        .text_size(if is_header { px(11.0) } else { px(12.0) })
        .font_weight(if is_header {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::NORMAL
        })
        .text_color(color)
        .child(div().flex_1().min_w_0().child(c1.into()))
        .child(div().w(px(64.0)).flex_shrink_0().text_right().child(c2.into()))
        .child(div().w(px(105.0)).flex_shrink_0().text_right().child(c3.into()))
        .child(div().w(px(110.0)).flex_shrink_0().text_right().child(c4.into()))
        .child(div().w(px(68.0)).flex_shrink_0().text_right().child(c5.into()))
}

fn stat_inline(t: Theme, label: &'static str, val: String, color: Hsla) -> impl IntoElement {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(5.0))
        .child(div().text_color(t.text_muted).child(label))
        .child(
            div()
                .font_weight(FontWeight::BOLD)
                .text_color(color)
                .child(val),
        )
}

fn legend_dot(color: Hsla, label: &'static str) -> impl IntoElement {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(5.0))
        .child(div().w(px(9.0)).h(px(9.0)).rounded(px(2.0)).bg(color))
        .child(label)
}

fn legend_dot_owned(color: Hsla, label: String) -> impl IntoElement {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(5.0))
        .child(div().w(px(9.0)).h(px(9.0)).rounded(px(2.0)).bg(color))
        .child(label)
}

fn render_tool_outputs_card(
    t: Theme,
    tools: &[mierutok::core::models::ToolStats],
    is_ja: bool,
) -> impl IntoElement {
    let max_chars = tools
        .iter()
        .take(10)
        .map(|tool| tool.total_output_chars)
        .max()
        .unwrap_or(1)
        .max(1) as f32;

    let mut c = card(t)
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(section_title(
                    t,
                    if is_ja {
                        format!("ツール出力肥大 TOP 10 (全 {} ツール)", tools.len())
                    } else {
                        format!("Bloated Tool Outputs TOP 10 ({} total)", tools.len())
                    },
                ))
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(t.text_muted)
                        .child(if is_ja {
                            "推定履歴膨張 = 合計文字数 ÷ 4"
                        } else {
                            "Est. history bloat = total chars / 4"
                        }),
                ),
        );

    if tools.is_empty() {
        c = c.child(
            div()
                .text_size(px(12.0))
                .text_color(t.text_muted)
                .child(if is_ja {
                    "対象期間のツール出力ログがありません。"
                } else {
                    "No tool output records in the selected window."
                }),
        );
        return c;
    }

    c = c
        .child(table_row_5(
            t,
            true,
            if is_ja { "ツール名" } else { "Tool" },
            if is_ja { "回数" } else { "Calls" },
            if is_ja { "平均文字" } else { "Avg Chars" },
            if is_ja { "最大文字" } else { "Max Chars" },
            if is_ja { "推定 tok" } else { "Est. Tok" },
        ))
        .children(tools.iter().take(10).map(|tool| {
            let est_tok = tool.total_output_chars / 4;
            let is_bloated = tool.total_output_chars >= 40_000 || tool.avg_output_chars >= 4_000;
            let ratio = (tool.total_output_chars as f32 / max_chars).clamp(0.01, 1.0);
            let bar_color = if est_tok >= 100_000 {
                t.danger
            } else if is_bloated {
                t.warning
            } else {
                t.accent
            };

            div()
                .flex()
                .flex_col()
                .gap(px(3.0))
                .py(px(4.0))
                .border_b_1()
                .border_color(t.border_subtle)
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .text_size(px(12.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(t.text_primary)
                                        .child(truncate_chars(&tool.name, 34)),
                                )
                                .when(is_bloated, |el| {
                                    el.child(pill_badge(
                                        if is_ja { "肥大" } else { "Heavy" }.to_string(),
                                        bar_color,
                                        if est_tok >= 100_000 {
                                            t.danger_bg
                                        } else {
                                            t.warning_bg
                                        },
                                    ))
                                }),
                        )
                        .child(
                            div()
                                .w(px(64.0))
                                .flex_shrink_0()
                                .text_right()
                                .text_color(t.text_secondary)
                                .child(fmt_num(tool.calls)),
                        )
                        .child(
                            div()
                                .w(px(105.0))
                                .flex_shrink_0()
                                .text_right()
                                .text_color(t.text_secondary)
                                .child(fmt_num(tool.avg_output_chars)),
                        )
                        .child(
                            div()
                                .w(px(110.0))
                                .flex_shrink_0()
                                .text_right()
                                .text_color(t.text_secondary)
                                .child(fmt_num(tool.max_output_chars)),
                        )
                        .child(
                            div()
                                .w(px(68.0))
                                .flex_shrink_0()
                                .text_right()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(bar_color)
                                .child(fmt_compact_k(est_tok)),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .h(px(4.0))
                        .rounded(px(2.0))
                        .bg(t.track_bg)
                        .child(
                            div()
                                .h_full()
                                .w(gpui::relative(ratio))
                                .rounded(px(2.0))
                                .bg(bar_color),
                        ),
                )
        }));
    c
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}
