use crate::gui::theme::Theme;
use crate::gui::view::MieruTokView;
use gpui::{Context, FontWeight, Hsla, SharedString, div, prelude::*, px};
use mierutok::core::health::{HealthGrade, evaluate_health};
use mierutok::core::models::{
    AgentKind, CostCategory, FirstTurnCompare, GroupCostSummary, Lang, MetricDelta, Severity,
};
use mierutok::core::prescribe::fmt_num;
use mierutok::core::preset::ordered_preset_names;
use mierutok::render::terminal::{fmt_compact_k, fmt_signed};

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

    div()
        .id("tab-scroll-overview")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .p(px(18.0))
        .flex()
        .flex_col()
        .gap(px(16.0))
        // Row 0: Fixed-Cost X-Ray Health Bar
        .child(render_health_xray_card(t, &health, view.lang))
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
                    format!("{:.1}%", prof.cache_hit_rate),
                    format!(
                        "{}d • {} sessions / {} turns",
                        prof.days,
                        prof.sessions_in_window,
                        fmt_num(prof.totals.turns)
                    ),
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

fn render_health_xray_card(
    t: Theme,
    health: &mierutok::core::health::HealthSummary,
    lang: Lang,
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
                                        )),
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
// Tab 2: Context Audit
// ============================================================================
pub fn render_audit(view: &MieruTokView, cx: &mut Context<MieruTokView>) -> impl IntoElement {
    let t = view.theme;
    let is_ja = view.lang == Lang::Ja;
    let report = view.report.as_ref().expect("report checked by caller");
    let audit = &report.audit;
    let query = view.search_input.read(cx).text().trim().to_ascii_lowercase();

    let filtered: Vec<_> = audit
        .items
        .iter()
        .filter(|item| {
            if !view.show_disabled && !item.enabled {
                return false;
            }
            if let Some(a) = view.filter_agent
                && item.agent != a
            {
                return false;
            }
            if let Some(c) = view.filter_category
                && item.category != c
            {
                return false;
            }
            if view.issues_only && !item.is_duplicate && !item.is_long_description {
                return false;
            }
            if !query.is_empty() {
                let hit = item.name.to_ascii_lowercase().contains(&query)
                    || item.group.to_ascii_lowercase().contains(&query)
                    || item.path.to_ascii_lowercase().contains(&query);
                if !hit {
                    return false;
                }
            }
            true
        })
        .collect();

    let filtered_tok: u64 = filtered
        .iter()
        .filter(|i| i.enabled)
        .map(|i| i.estimated_tokens)
        .sum();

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
                                .flex_1()
                                .text_right()
                                .text_size(px(12.0))
                                .text_color(t.text_muted)
                                .child(format!(
                                    "{} items • ~{} tok",
                                    filtered.len(),
                                    fmt_num(filtered_tok)
                                )),
                        ),
                )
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
                        .child(div().w(px(14.0)))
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
                ),
        )
        // Table Container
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
                        .child(div().w(px(95.0)).flex_shrink_0().child("Agent"))
                        .child(div().w(px(130.0)).flex_shrink_0().child("Category / Tags"))
                        .child(div().w(px(210.0)).flex_shrink_0().child("Name"))
                        .child(div().flex_1().min_w_0().child("Path"))
                        .child(
                            div()
                                .w(px(95.0))
                                .flex_shrink_0()
                                .text_right()
                                .child("Fixed Tok"),
                        )
                        .child(
                            div()
                                .w(px(95.0))
                                .flex_shrink_0()
                                .text_right()
                                .child("Lazy Pot."),
                        ),
                )
                .child(
                    div()
                        .id("audit-items-scroll")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .children(filtered.into_iter().take(200).map(|item| {
                            let row_dim = !item.enabled;
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .py(px(6.0))
                                .px(px(4.0))
                                .rounded(px(4.0))
                                .border_b_1()
                                .border_color(t.border_subtle)
                                .hover(|s| s.bg(t.card_elevated))
                                .text_size(px(12.0))
                                .child(
                                    div()
                                        .w(px(95.0))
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
                                        .w(px(130.0))
                                        .flex_shrink_0()
                                        .flex()
                                        .flex_row()
                                        .flex_wrap()
                                        .gap(px(4.0))
                                        .child(pill_badge(
                                            item.category.label(view.lang).to_string(),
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
                                        .text_size(px(11.0))
                                        .text_color(t.text_muted)
                                        .child(truncate_chars(&item.path, 58)),
                                )
                                .child(
                                    div()
                                        .w(px(95.0))
                                        .flex_shrink_0()
                                        .text_right()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(if row_dim {
                                            t.text_muted
                                        } else {
                                            t.text_primary
                                        })
                                        .child(format!("{} tok", fmt_num(item.estimated_tokens))),
                                )
                                .child(
                                    div()
                                        .w(px(95.0))
                                        .flex_shrink_0()
                                        .text_right()
                                        .text_color(if item.lazy_potential_tokens > 0 {
                                            t.warning
                                        } else {
                                            t.text_muted
                                        })
                                        .child(if item.lazy_potential_tokens > 0 {
                                            format!("+{} tok", fmt_num(item.lazy_potential_tokens))
                                        } else {
                                            "-".to_string()
                                        }),
                                )
                        })),
                ),
        )
}

// ============================================================================
// Tab 3: Session Profiler
// ============================================================================
pub fn render_profiler(view: &MieruTokView, cx: &mut Context<MieruTokView>) -> impl IntoElement {
    let t = view.theme;
    let is_ja = view.lang == Lang::Ja;
    let prof = &view.report.as_ref().expect("report checked by caller").profile;

    let daily_slice: Vec<_> = prof.by_day.iter().rev().take(14).rev().collect();
    let max_daily_in = daily_slice
        .iter()
        .map(|d| d.totals.total_input())
        .max()
        .unwrap_or(1)
        .max(1) as f32;

    let mut cold_daily_slice: Vec<_> = prof
        .by_day
        .iter()
        .filter(|d| d.first_turn_stats.count > 0)
        .rev()
        .take(14)
        .collect();
    cold_daily_slice.reverse();
    let max_cold_med = cold_daily_slice
        .iter()
        .map(|d| d.first_turn_stats.median)
        .max()
        .unwrap_or(1)
        .max(1) as f32;
    let ft = &prof.first_turn_stats;

    div()
        .id("tab-scroll-profiler")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .p(px(18.0))
        .flex()
        .flex_col()
        .gap(px(14.0))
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
                        .children([7u32, 14, 30].into_iter().map(|d| {
                            let active = view.days == d;
                            filter_pill(
                                t,
                                SharedString::from(format!("days-{d}")),
                                if is_ja {
                                    format!("直近 {d} 日")
                                } else {
                                    format!("Last {d}d")
                                },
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
        // Daily Cold-Start First-Turn Trend Bar Chart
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
                                )),
                        ),
                )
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
                    let chart_h = 112.0_f32;
                    div()
                        .h(px(168.0))
                        .pt(px(6.0))
                        .flex()
                        .flex_row()
                        .items_end()
                        .gap(px(8.0))
                        .children(cold_daily_slice.into_iter().map(|d| {
                            let dft = &d.first_turn_stats;
                            let bar_h =
                                ((dft.median as f32 / max_cold_med) * chart_h).max(4.0);
                            let short_day = d.date.get(5..).unwrap_or(&d.date).to_string();
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .items_center()
                                .gap(px(3.0))
                                .child(
                                    div()
                                        .text_size(px(10.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(t.accent)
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
                                                .bg(t.accent),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_size(px(10.0))
                                        .text_color(t.text_muted)
                                        .child(short_day),
                                )
                                .child(
                                    div()
                                        .text_size(px(9.0))
                                        .text_color(t.text_muted)
                                        .child(format!("n={}", dft.count)),
                                )
                        }))
                        .into_any_element()
                }),
        )
        // Daily Cache Efficiency Stacked Bar Chart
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
                                .child(legend_dot(t.warning, "Uncached Input")),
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
                    let chart_h = 136.0_f32;
                    div()
                        .h(px(184.0))
                        .pt(px(8.0))
                        .flex()
                        .flex_row()
                        .items_end()
                        .gap(px(8.0))
                        .children(daily_slice.into_iter().map(|d| {
                            let cache_h =
                                ((d.totals.cache_read as f32 / max_daily_in) * chart_h).max(2.0);
                            let uncached_h =
                                ((d.totals.uncached_input as f32 / max_daily_in) * chart_h)
                                    .max(if d.totals.uncached_input > 0 { 2.0 } else { 0.0 });
                            let short_day = d.date.get(5..).unwrap_or(&d.date).to_string();
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .items_center()
                                .gap(px(3.0))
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
                                        .text_color(t.text_muted)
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
                // Before / After Pickers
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
                            cx,
                        ))
                        .child(snapshot_picker_row(
                            t,
                            "After:",
                            "after",
                            &view.snapshots,
                            view.after_snapshot.as_deref(),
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

    div()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .text_size(px(13.0))
                .font_weight(FontWeight::BOLD)
                .text_color(t.accent)
                .child(format!("{}  →  {}", cmp.before_label, cmp.after_label)),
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

fn snapshot_picker_row(
    t: Theme,
    title: &'static str,
    side: &'static str,
    snapshots: &[mierutok::core::snapshot::SnapshotMeta],
    selected: Option<&str>,
    cx: &mut Context<MieruTokView>,
) -> impl IntoElement {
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
        .children(snapshots.iter().take(10).map(|s| {
            let active = selected == Some(s.label.as_str());
            let label = s.label.clone();
            let is_before = side == "before";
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
