use crate::core::models::{
    AuditReport, CombinedReport, CompareReport, Lang, PresetApplyResult, PresetPlan, ProfileReport,
};
use crate::core::prescribe::fmt_num;
use crate::core::preset::{PresetDef, PresetsFile};
use std::fmt::Write;

pub fn render_audit(report: &AuditReport, lang: Lang) -> String {
    let mut out = String::new();
    match lang {
        Lang::Ja => {
            let _ = writeln!(out, "=== MieruTok 固定費レントゲン (Audit) ===");
            let _ = writeln!(
                out,
                "有効アイテム: {} 件 (無効/旧キャッシュ: {} 件) | 毎ターン確定固定費: {} 文字 / 推定 {} tok/ターン",
                report.active_items,
                report.disabled_items,
                fmt_num(report.total_chars),
                fmt_num(report.total_estimated_tokens)
            );
            let _ = writeln!(
                out,
                "MCP内訳: Eager常駐 {} tok | Lazy一覧 {} tok | Lazy展開ポテンシャル(呼び出し時): {} tok\n",
                fmt_num(report.eager_mcp_tokens),
                fmt_num(report.lazy_mcp_catalog_tokens),
                fmt_num(report.total_lazy_potential_tokens)
            );
        }
        Lang::En => {
            let _ = writeln!(out, "=== MieruTok Fixed-Cost X-Ray (Audit) ===");
            let _ = writeln!(
                out,
                "Active items: {} (disabled/stale: {}) | Per-turn fixed cost: {} chars / ~{} tok/turn",
                report.active_items,
                report.disabled_items,
                fmt_num(report.total_chars),
                fmt_num(report.total_estimated_tokens)
            );
            let _ = writeln!(
                out,
                "MCP split: Eager {} tok | Lazy catalog {} tok | Lazy expansion potential (on-demand): {} tok\n",
                fmt_num(report.eager_mcp_tokens),
                fmt_num(report.lazy_mcp_catalog_tokens),
                fmt_num(report.total_lazy_potential_tokens)
            );
        }
    }

    if !report.by_agent.is_empty() {
        let _ = writeln!(
            out,
            "{}",
            if lang == Lang::Ja {
                "[エージェント別]"
            } else {
                "[By Agent]"
            }
        );
        for g in &report.by_agent {
            let _ = writeln!(
                out,
                "  {:<14} {:>4} items  {:>9} tok  ({})",
                g.name,
                g.count,
                fmt_num(g.estimated_tokens),
                bar(g.estimated_tokens, report.total_estimated_tokens, 16)
            );
        }
        let _ = writeln!(out);
    }

    if !report.by_category.is_empty() {
        let _ = writeln!(
            out,
            "{}",
            if lang == Lang::Ja {
                "[カテゴリ別]"
            } else {
                "[By Category]"
            }
        );
        for g in &report.by_category {
            let _ = writeln!(
                out,
                "  {:<14} {:>4} items  {:>9} tok  ({})",
                g.name,
                g.count,
                fmt_num(g.estimated_tokens),
                bar(g.estimated_tokens, report.total_estimated_tokens, 16)
            );
        }
        let _ = writeln!(out);
    }

    if !report.by_plugin.is_empty() {
        let _ = writeln!(
            out,
            "{}",
            if lang == Lang::Ja {
                "[プラグイン別 TOP 10]"
            } else {
                "[By Plugin TOP 10]"
            }
        );
        for g in report.by_plugin.iter().take(10) {
            let _ = writeln!(
                out,
                "  {:<24} {:>3} items  {:>8} tok",
                truncate(&g.name, 24),
                g.count,
                fmt_num(g.estimated_tokens)
            );
        }
        let _ = writeln!(out);
    }

    let _ = writeln!(
        out,
        "{}",
        if lang == Lang::Ja {
            "[固定費アイテム TOP 15]"
        } else {
            "[Top 15 Fixed-Cost Items]"
        }
    );
    for (idx, item) in report.items.iter().filter(|i| i.enabled).take(15).enumerate() {
        let mut tags = String::new();
        if let Some(m) = item.mcp_mode {
            if item.lazy_potential_tokens > 0 {
                let _ = write!(tags, " ({}, lazy +{} tok)", m.label(), fmt_num(item.lazy_potential_tokens));
            } else {
                let _ = write!(tags, " ({})", m.label());
            }
        }
        if item.is_duplicate {
            tags.push_str(" [DUP]");
        }
        if item.is_long_description {
            let _ = write!(tags, " [LONG-DESC:{}tok]", fmt_num(item.description_tokens));
        }
        let _ = writeln!(
            out,
            "  {:>2}. [{:<11} {:<6}] {:<24} {:>7} tok{}  {}",
            idx + 1,
            item.agent.display_name(),
            item.category.label(lang),
            truncate(&item.name, 24),
            fmt_num(item.estimated_tokens),
            tags,
            item.path
        );
    }

    if !report.duplicate_skills.is_empty() {
        let _ = writeln!(
            out,
            "\n{}",
            if lang == Lang::Ja {
                "[重複スキル検出]"
            } else {
                "[Duplicate Skills Detected]"
            }
        );
        for d in &report.duplicate_skills {
            let sources: Vec<String> = d
                .entries
                .iter()
                .map(|e| format!("{} ({})", e.group, e.path))
                .collect();
            let _ = writeln!(
                out,
                "  - [{}] {} (無駄消費 ~{} tok/turn): {}",
                d.agent.display_name(),
                d.name,
                fmt_num(d.wasted_tokens),
                sources.join(" | ")
            );
        }
    }

    if !report.long_description_skills.is_empty() {
        let _ = writeln!(
            out,
            "\n{}",
            if lang == Lang::Ja {
                "[長文 description スキル (>120 tok / 1行短縮で約70%削減可能)]"
            } else {
                "[Long Skill Descriptions (>120 tok / ~70% savable via 1-line summary)]"
            }
        );
        for s in report.long_description_skills.iter().take(10) {
            let _ = writeln!(
                out,
                "  - [{}] {:<24} desc ~{:>4} tok (save ~{} tok)  {}",
                s.agent.display_name(),
                truncate(&s.name, 24),
                fmt_num(s.description_tokens),
                fmt_num(s.estimated_savable_tokens),
                s.path
            );
        }
    }

    if !report.warnings.is_empty() {
        let _ = writeln!(out, "\nWarnings: {}", report.warnings.len());
    }
    out
}

pub fn render_profile(report: &ProfileReport, lang: Lang) -> String {
    let mut out = String::new();
    match lang {
        Lang::Ja => {
            let _ = writeln!(
                out,
                "=== MieruTok 実測ログ解析 (直近 {} 日 | {}ms) ===",
                report.days, report.elapsed_ms
            );
            let _ = writeln!(
                out,
                "走査セッション: {} (対象内: {}) | 総ターン: {} | 破損行スキップ: {}",
                report.sessions_scanned,
                report.sessions_in_window,
                fmt_num(report.totals.turns),
                report.parse_warnings
            );
            let _ = writeln!(
                out,
                "新規入力(非キャッシュ): {} tok | キャッシュ読込: {} tok | 出力: {} tok | キャッシュ率: {:.1}%",
                fmt_num(report.totals.uncached_input),
                fmt_num(report.totals.cache_read),
                fmt_num(report.totals.output),
                report.cache_hit_rate
            );
            let _ = writeln!(
                out,
                "キャッシュ失効検出: {} 件 (再課金計: {} tok)",
                report.cache_expiries.len(),
                fmt_num(report.total_recharged_tokens)
            );
            if report.first_turn_stats.count > 0 {
                let ft = &report.first_turn_stats;
                let _ = writeln!(
                    out,
                    "初回ターン実測 (コールドスタート): 中央値 {} tok | 平均 {} tok | 最小 {} tok | 最大 {} tok ({} セッション)\n",
                    fmt_num(ft.median),
                    fmt_num(ft.avg),
                    fmt_num(ft.min),
                    fmt_num(ft.max),
                    ft.count
                );
            } else {
                let _ = writeln!(out, "初回ターン実測 (コールドスタート): データなし (0件)\n");
            }
        }
        Lang::En => {
            let _ = writeln!(
                out,
                "=== MieruTok Usage Profile (Last {} days | {}ms) ===",
                report.days, report.elapsed_ms
            );
            let _ = writeln!(
                out,
                "Sessions scanned: {} (in window: {}) | Turns: {} | Skipped malformed lines: {}",
                report.sessions_scanned,
                report.sessions_in_window,
                fmt_num(report.totals.turns),
                report.parse_warnings
            );
            let _ = writeln!(
                out,
                "Uncached input: {} tok | Cache read: {} tok | Output: {} tok | Cache hit: {:.1}%",
                fmt_num(report.totals.uncached_input),
                fmt_num(report.totals.cache_read),
                fmt_num(report.totals.output),
                report.cache_hit_rate
            );
            let _ = writeln!(
                out,
                "Cache expiry events: {} (re-billed total: {} tok)",
                report.cache_expiries.len(),
                fmt_num(report.total_recharged_tokens)
            );
            if report.first_turn_stats.count > 0 {
                let ft = &report.first_turn_stats;
                let _ = writeln!(
                    out,
                    "First-turn measured (cold start): median {} tok | avg {} tok | min {} tok | max {} tok ({} sessions)\n",
                    fmt_num(ft.median),
                    fmt_num(ft.avg),
                    fmt_num(ft.min),
                    fmt_num(ft.max),
                    ft.count
                );
            } else {
                let _ = writeln!(out, "First-turn measured (cold start): No data (0)\n");
            }
        }
    }

    if !report.by_model.is_empty() {
        let _ = writeln!(
            out,
            "{}",
            if lang == Lang::Ja {
                "[モデル別 TOP 10]"
            } else {
                "[By Model TOP 10]"
            }
        );
        for m in report.by_model.iter().take(10) {
            let _ = writeln!(
                out,
                "  {:<11} {:<24} turns:{:>5}  uncached:{:>10}  cache:{:>11}  hit:{:>5.1}%",
                m.agent.display_name(),
                truncate(&m.model, 24),
                m.totals.turns,
                fmt_num(m.totals.uncached_input),
                fmt_num(m.totals.cache_read),
                m.cache_hit_rate
            );
        }
        let _ = writeln!(out);
    }

    if !report.by_day.is_empty() {
        let _ = writeln!(
            out,
            "{}",
            if lang == Lang::Ja {
                "[日別推移]"
            } else {
                "[Daily Trend]"
            }
        );
        for d in report.by_day.iter().rev().take(14).rev() {
            let cold = if d.first_turn_stats.count > 0 {
                format!(
                    "{} (n={})",
                    fmt_compact_k(d.first_turn_stats.median),
                    d.first_turn_stats.count
                )
            } else {
                "-".to_string()
            };
            let _ = writeln!(
                out,
                "  {}  turns:{:>4}  uncached:{:>10}  cache:{:>11}  hit:{:>5.1}%  exp:{:<2}  cold: {}",
                d.date,
                d.totals.turns,
                fmt_num(d.totals.uncached_input),
                fmt_num(d.totals.cache_read),
                d.cache_hit_rate,
                d.cache_expiry_count,
                cold
            );
        }
        let _ = writeln!(out);
    }

    if !report.by_tool.is_empty() {
        let _ = writeln!(
            out,
            "{}",
            if lang == Lang::Ja {
                "[ツール出力サイズ TOP 10]"
            } else {
                "[Top 10 Tools by Output Size]"
            }
        );
        for t in report.by_tool.iter().take(10) {
            let _ = writeln!(
                out,
                "  {:<26} calls:{:>5}  total:{:>10} ch  avg:{:>6} ch  max:{:>7} ch",
                truncate(&t.name, 26),
                t.calls,
                fmt_num(t.total_output_chars),
                fmt_num(t.avg_output_chars),
                fmt_num(t.max_output_chars)
            );
        }
        let _ = writeln!(out);
    }

    if !report.worst_sessions.is_empty() {
        let _ = writeln!(
            out,
            "{}",
            if lang == Lang::Ja {
                "[消費ワーストセッション TOP 5]"
            } else {
                "[Top 5 Heaviest Sessions]"
            }
        );
        for s in report.worst_sessions.iter().take(5) {
            let cold = s
                .first_turn_input_tokens
                .map(fmt_compact_k)
                .unwrap_or_else(|| "-".to_string());
            let _ = writeln!(
                out,
                "  {:<11} {:<16} {:<20} uncached:{:>9}  cold:{:>6}  hit:{:>5.1}%  exp:{}",
                s.agent.display_name(),
                truncate(&s.session_id, 16),
                truncate(&s.primary_model, 20),
                fmt_num(s.totals.uncached_input),
                cold,
                s.cache_hit_rate,
                s.cache_expiry_count
            );
        }
    }

    out
}

pub fn render_summary(report: &CombinedReport, lang: Lang) -> String {
    let mut out = String::new();
    match lang {
        Lang::Ja => {
            let _ = writeln!(
                out,
                "=== MieruTok サマリー (直近 {} 日 | {}ms) ===",
                report.days, report.total_elapsed_ms
            );
            let _ = writeln!(
                out,
                "確定固定費: 推定 {} tok/ターン ({} 件, Lazy展開候補 {} tok) | 実測: 新規 {} / キャッシュ {} / 出力 {} (キャッシュ率 {:.1}%)",
                fmt_num(report.audit.total_estimated_tokens),
                report.audit.active_items,
                fmt_num(report.audit.total_lazy_potential_tokens),
                fmt_num(report.profile.totals.uncached_input),
                fmt_num(report.profile.totals.cache_read),
                fmt_num(report.profile.totals.output),
                report.profile.cache_hit_rate
            );
            let ft_line = if report.profile.first_turn_stats.count > 0 {
                let ft = &report.profile.first_turn_stats;
                format!(
                    "初回ターン実測: 中央値 {} / 平均 {} / 最小 {} tok ({} 件)",
                    fmt_num(ft.median),
                    fmt_num(ft.avg),
                    fmt_num(ft.min),
                    ft.count
                )
            } else {
                "初回ターン実測: データなし (0件)".to_string()
            };
            let _ = writeln!(
                out,
                "セッション: {} 件 ({} ターン) | キャッシュ失効: {} 件 (再課金 {} tok) | {ft_line}\n",
                report.profile.sessions_in_window,
                fmt_num(report.profile.totals.turns),
                report.profile.cache_expiries.len(),
                fmt_num(report.profile.total_recharged_tokens)
            );
        }
        Lang::En => {
            let _ = writeln!(
                out,
                "=== MieruTok Summary (Last {} days | {}ms) ===",
                report.days, report.total_elapsed_ms
            );
            let _ = writeln!(
                out,
                "Fixed cost: ~{} tok/turn ({} items, lazy potential {} tok) | Usage: uncached {} / cache {} / out {} (hit {:.1}%)",
                fmt_num(report.audit.total_estimated_tokens),
                report.audit.active_items,
                fmt_num(report.audit.total_lazy_potential_tokens),
                fmt_num(report.profile.totals.uncached_input),
                fmt_num(report.profile.totals.cache_read),
                fmt_num(report.profile.totals.output),
                report.profile.cache_hit_rate
            );
            let ft_line = if report.profile.first_turn_stats.count > 0 {
                let ft = &report.profile.first_turn_stats;
                format!(
                    "First-turn: median {} / avg {} / min {} tok ({} sessions)",
                    fmt_num(ft.median),
                    fmt_num(ft.avg),
                    fmt_num(ft.min),
                    ft.count
                )
            } else {
                "First-turn: No data (0)".to_string()
            };
            let _ = writeln!(
                out,
                "Sessions: {} ({} turns) | Cache expiries: {} (re-billed {} tok) | {ft_line}\n",
                report.profile.sessions_in_window,
                fmt_num(report.profile.totals.turns),
                report.profile.cache_expiries.len(),
                fmt_num(report.profile.total_recharged_tokens)
            );
        }
    }

    let _ = writeln!(
        out,
        "{}",
        if lang == Lang::Ja {
            "[固定費 TOP 5]"
        } else {
            "[Fixed Cost TOP 5]"
        }
    );
    for (idx, item) in report
        .audit
        .items
        .iter()
        .filter(|i| i.enabled)
        .take(5)
        .enumerate()
    {
        let _ = writeln!(
            out,
            "  {}. [{:<11} {:<6}] {:<24} ~{:>7} tok/turn",
            idx + 1,
            item.agent.display_name(),
            item.category.label(lang),
            truncate(&item.name, 24),
            fmt_num(item.estimated_tokens)
        );
    }

    let _ = writeln!(
        out,
        "\n{}",
        if lang == Lang::Ja {
            "[ダイエット処方箋 TOP 5]"
        } else {
            "[Diet Prescriptions TOP 5]"
        }
    );
    if report.prescriptions.is_empty() {
        let _ = writeln!(
            out,
            "  {}",
            if lang == Lang::Ja {
                "大きなボトルネックは検出されませんでした。"
            } else {
                "No major bottlenecks detected."
            }
        );
    } else {
        for (idx, p) in report.prescriptions.iter().take(5).enumerate() {
            let _ = writeln!(out, "  {}. [{}] {}", idx + 1, p.severity.label(lang), p.title);
            let _ = writeln!(out, "     -> {}", p.action);
        }
    }

    let _ = writeln!(
        out,
        "\n{}",
        if lang == Lang::Ja {
            "ヒント: `mierutok preset apply dev --dry-run` / `minimal --dry-run` でプロファイル切替の削減見込を安全にプレビューできます。"
        } else {
            "Tip: Preview safe profile switching with `mierutok preset apply dev --dry-run` or `minimal --dry-run`."
        }
    );

    out
}

pub fn render_compare(cmp: &CompareReport, lang: Lang) -> String {
    let mut out = String::new();
    match lang {
        Lang::Ja => {
            let _ = writeln!(
                out,
                "=== MieruTok Before/After 比較 ({} -> {}) ===",
                cmp.before_label, cmp.after_label
            );
            let _ = writeln!(
                out,
                "毎ターン確定固定費: {} -> {} tok ({}, {:+.1}%)",
                fmt_num(cmp.fixed_tokens.before.max(0) as u64),
                fmt_num(cmp.fixed_tokens.after.max(0) as u64),
                fmt_signed(cmp.fixed_tokens.delta),
                cmp.fixed_tokens.delta_pct
            );
            let _ = writeln!(
                out,
                "Lazy展開ポテンシャル: {} -> {} tok ({}, {:+.1}%)",
                fmt_num(cmp.lazy_potential_tokens.before.max(0) as u64),
                fmt_num(cmp.lazy_potential_tokens.after.max(0) as u64),
                fmt_signed(cmp.lazy_potential_tokens.delta),
                cmp.lazy_potential_tokens.delta_pct
            );
            let _ = writeln!(
                out,
                "新規入力(非キャッシュ): {} -> {} tok ({}, {:+.1}%)",
                fmt_num(cmp.uncached_input.before.max(0) as u64),
                fmt_num(cmp.uncached_input.after.max(0) as u64),
                fmt_signed(cmp.uncached_input.delta),
                cmp.uncached_input.delta_pct
            );
            let _ = writeln!(
                out,
                "キャッシュヒット率: {:.1}% -> {:.1}% ({:+.1} pt)",
                cmp.cache_hit_rate_before,
                cmp.cache_hit_rate_after,
                cmp.cache_hit_rate_delta_pts
            );
            let _ = writeln!(
                out,
                "キャッシュ失効: {} -> {} 件 (再課金: {} -> {} tok, {})\n",
                cmp.cache_expiry_count.before,
                cmp.cache_expiry_count.after,
                fmt_num(cmp.recharged_tokens.before.max(0) as u64),
                fmt_num(cmp.recharged_tokens.after.max(0) as u64),
                fmt_signed(cmp.recharged_tokens.delta)
            );
        }
        Lang::En => {
            let _ = writeln!(
                out,
                "=== MieruTok Before/After Comparison ({} -> {}) ===",
                cmp.before_label, cmp.after_label
            );
            let _ = writeln!(
                out,
                "Per-turn fixed cost: {} -> {} tok ({}, {:+.1}%)",
                fmt_num(cmp.fixed_tokens.before.max(0) as u64),
                fmt_num(cmp.fixed_tokens.after.max(0) as u64),
                fmt_signed(cmp.fixed_tokens.delta),
                cmp.fixed_tokens.delta_pct
            );
            let _ = writeln!(
                out,
                "Lazy potential: {} -> {} tok ({}, {:+.1}%)",
                fmt_num(cmp.lazy_potential_tokens.before.max(0) as u64),
                fmt_num(cmp.lazy_potential_tokens.after.max(0) as u64),
                fmt_signed(cmp.lazy_potential_tokens.delta),
                cmp.lazy_potential_tokens.delta_pct
            );
            let _ = writeln!(
                out,
                "Uncached input: {} -> {} tok ({}, {:+.1}%)",
                fmt_num(cmp.uncached_input.before.max(0) as u64),
                fmt_num(cmp.uncached_input.after.max(0) as u64),
                fmt_signed(cmp.uncached_input.delta),
                cmp.uncached_input.delta_pct
            );
            let _ = writeln!(
                out,
                "Cache hit rate: {:.1}% -> {:.1}% ({:+.1} pt)",
                cmp.cache_hit_rate_before,
                cmp.cache_hit_rate_after,
                cmp.cache_hit_rate_delta_pts
            );
            let _ = writeln!(
                out,
                "Cache expiries: {} -> {} (re-billed: {} -> {} tok, {})\n",
                cmp.cache_expiry_count.before,
                cmp.cache_expiry_count.after,
                fmt_num(cmp.recharged_tokens.before.max(0) as u64),
                fmt_num(cmp.recharged_tokens.after.max(0) as u64),
                fmt_signed(cmp.recharged_tokens.delta)
            );
        }
    }

    let ft = &cmp.first_turn;
    match lang {
        Lang::Ja => {
            let _ = writeln!(
                out,
                "[初回ターン実測 (コールドスタート: Before 以前 {} 件 vs After 以降 {} 件)]",
                ft.before.count, ft.after.count
            );
            if ft.before.count == 0 && ft.after.count == 0 {
                let _ = writeln!(out, "  データなし (0件)\n");
            } else {
                let before_str = |v: u64| {
                    if ft.before.count > 0 {
                        format!("{} tok", fmt_num(v))
                    } else {
                        "データなし (0件)".to_string()
                    }
                };
                let after_str = |v: u64| {
                    if ft.after.count > 0 {
                        format!("{} tok", fmt_num(v))
                    } else {
                        "データなし (0件)".to_string()
                    }
                };
                let delta_str = |d: Option<&crate::core::models::MetricDelta>| match d {
                    Some(m) => format!(" ({}, {:+.1}%)", fmt_signed(m.delta), m.delta_pct),
                    None => String::new(),
                };
                let _ = writeln!(
                    out,
                    "  中央値: {} -> {}{}",
                    before_str(ft.before.median),
                    after_str(ft.after.median),
                    delta_str(ft.median_delta.as_ref())
                );
                let _ = writeln!(
                    out,
                    "  平均値: {} -> {}{}",
                    before_str(ft.before.avg),
                    after_str(ft.after.avg),
                    delta_str(ft.avg_delta.as_ref())
                );
                let _ = writeln!(
                    out,
                    "  最小値: {} -> {}{}\n",
                    before_str(ft.before.min),
                    after_str(ft.after.min),
                    delta_str(ft.min_delta.as_ref())
                );
            }
        }
        Lang::En => {
            let _ = writeln!(
                out,
                "[First-Turn Measured (Cold Start: <= Before {} sessions vs >= After {} sessions)]",
                ft.before.count, ft.after.count
            );
            if ft.before.count == 0 && ft.after.count == 0 {
                let _ = writeln!(out, "  No data (0)\n");
            } else {
                let before_str = |v: u64| {
                    if ft.before.count > 0 {
                        format!("{} tok", fmt_num(v))
                    } else {
                        "No data (0)".to_string()
                    }
                };
                let after_str = |v: u64| {
                    if ft.after.count > 0 {
                        format!("{} tok", fmt_num(v))
                    } else {
                        "No data (0)".to_string()
                    }
                };
                let delta_str = |d: Option<&crate::core::models::MetricDelta>| match d {
                    Some(m) => format!(" ({}, {:+.1}%)", fmt_signed(m.delta), m.delta_pct),
                    None => String::new(),
                };
                let _ = writeln!(
                    out,
                    "  Median: {} -> {}{}",
                    before_str(ft.before.median),
                    after_str(ft.after.median),
                    delta_str(ft.median_delta.as_ref())
                );
                let _ = writeln!(
                    out,
                    "  Avg:    {} -> {}{}",
                    before_str(ft.before.avg),
                    after_str(ft.after.avg),
                    delta_str(ft.avg_delta.as_ref())
                );
                let _ = writeln!(
                    out,
                    "  Min:    {} -> {}{}\n",
                    before_str(ft.before.min),
                    after_str(ft.after.min),
                    delta_str(ft.min_delta.as_ref())
                );
            }
        }
    }

    if !cmp.by_category.is_empty() {
        let _ = writeln!(
            out,
            "{}",
            if lang == Lang::Ja {
                "[カテゴリ別固定費差分]"
            } else {
                "[Fixed-Cost Delta by Category]"
            }
        );
        for c in &cmp.by_category {
            let _ = writeln!(
                out,
                "  {:<22} {:>8} -> {:>8} tok ({})",
                c.name,
                fmt_num(c.before_tokens),
                fmt_num(c.after_tokens),
                fmt_signed(c.delta_tokens)
            );
        }
        let _ = writeln!(out);
    }

    if !cmp.changed_items.is_empty() {
        let _ = writeln!(
            out,
            "{}",
            if lang == Lang::Ja {
                "[増減アイテム TOP 10]"
            } else {
                "[Top 10 Changed Items]"
            }
        );
        for c in cmp.changed_items.iter().take(10) {
            let _ = writeln!(
                out,
                "  {:<46} {:>7} -> {:>7} tok ({})",
                truncate(&c.name, 46),
                fmt_num(c.before_tokens),
                fmt_num(c.after_tokens),
                fmt_signed(c.delta_tokens)
            );
        }
    }

    out
}

pub fn render_preset_list(presets: &PresetsFile, lang: Lang) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "{}",
        if lang == Lang::Ja {
            "=== MieruTok プリセット一覧 ==="
        } else {
            "=== MieruTok Presets ==="
        }
    );
    for (name, def) in &presets.presets {
        let detail = if def.enable_all {
            "ALL plugins & MCPs".to_string()
        } else {
            format!("{} plugins, {} MCPs", def.plugins.len(), def.mcps.len())
        };
        let _ = writeln!(out, "  {:<10} [{}]  {}", name, detail, def.description);
    }
    out
}

pub fn render_preset_show(name: &str, def: &PresetDef, lang: Lang) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "=== Preset: {name} ===");
    let _ = writeln!(out, "{}\n", def.description);
    if def.enable_all {
        let _ = writeln!(
            out,
            "{}",
            if lang == Lang::Ja {
                "モード: すべてのプラグイン・退避済み MCP を有効化 (enable_all = true)"
            } else {
                "Mode: Enable all installed plugins and stashed MCP servers (enable_all = true)"
            }
        );
    } else {
        let _ = writeln!(out, "Plugins ON: {}", def.plugins.join(", "));
        let _ = writeln!(out, "MCPs ON:    {}", def.mcps.join(", "));
    }
    out
}

pub fn render_preset_plan(plan: &PresetPlan, dry_run: bool, lang: Lang) -> String {
    let mut out = String::new();
    let tag = if dry_run { " [DRY-RUN]" } else { "" };
    match lang {
        Lang::Ja => {
            let _ = writeln!(
                out,
                "=== MieruTok プリセット切替計画: {}{} ===",
                plan.preset_name, tag
            );
            let _ = writeln!(out, "{}", plan.description);
            let _ = writeln!(
                out,
                "変更対象: {} 件 | 毎ターン確定固定費: {} -> {} tok ({} tok) | Lazy展開ポテンシャル増減: {} tok\n",
                plan.changes.len(),
                fmt_num(plan.current_fixed_tokens),
                fmt_num(plan.projected_fixed_tokens),
                fmt_signed(plan.estimated_fixed_delta),
                fmt_signed(plan.estimated_lazy_delta)
            );
        }
        Lang::En => {
            let _ = writeln!(
                out,
                "=== MieruTok Preset Plan: {}{} ===",
                plan.preset_name, tag
            );
            let _ = writeln!(out, "{}", plan.description);
            let _ = writeln!(
                out,
                "Changes: {} | Per-turn fixed cost: {} -> {} tok ({} tok) | Lazy potential delta: {} tok\n",
                plan.changes.len(),
                fmt_num(plan.current_fixed_tokens),
                fmt_num(plan.projected_fixed_tokens),
                fmt_signed(plan.estimated_fixed_delta),
                fmt_signed(plan.estimated_lazy_delta)
            );
        }
    }

    if plan.changes.is_empty() {
        let _ = writeln!(
            out,
            "  {}",
            if lang == Lang::Ja {
                "現在の構成はすでにこのプリセットと一致しています（変更なし）。"
            } else {
                "Current configuration already matches this preset (no changes)."
            }
        );
    } else {
        for c in &plan.changes {
            let arrow = if c.after_enabled { "OFF -> ON " } else { "ON  -> OFF" };
            let lazy_note = if c.estimated_lazy_delta != 0 {
                format!(", lazy {} tok", fmt_signed(c.estimated_lazy_delta))
            } else {
                String::new()
            };
            let _ = writeln!(
                out,
                "  [{:<6}] {:<26} {}  (fixed {} tok{})",
                c.kind,
                c.name,
                arrow,
                fmt_signed(c.estimated_fixed_delta),
                lazy_note
            );
        }
    }

    if dry_run && !plan.changes.is_empty() {
        let _ = writeln!(
            out,
            "\n{}",
            if lang == Lang::Ja {
                "※ --dry-run のため設定ファイルは一切変更されていません。"
            } else {
                "Note: --dry-run active; no configuration files were modified."
            }
        );
    }
    out
}

pub fn render_preset_apply(res: &PresetApplyResult, lang: Lang) -> String {
    let mut out = render_preset_plan(&res.plan, res.dry_run, lang);
    if !res.dry_run && res.applied_changes > 0 {
        let _ = writeln!(out);
        if res.initial_backup_created {
            let _ = writeln!(
                out,
                "{}",
                if lang == Lang::Ja {
                    "初回バックアップ `backup-initial` を自動作成しました。"
                } else {
                    "Created initial backup `backup-initial`."
                }
            );
        }
        if let Some(b) = &res.backup_name {
            let _ = writeln!(
                out,
                "{}",
                if lang == Lang::Ja {
                    format!("適用完了 ({} 件変更)。復元するには: `mierutok preset restore {b}`", res.applied_changes)
                } else {
                    format!("Applied {} changes. Restore anytime with: `mierutok preset restore {b}`", res.applied_changes)
                }
            );
        }
    }
    out
}

pub fn fmt_signed(n: i64) -> String {
    if n > 0 {
        format!("+{}", fmt_num(n as u64))
    } else if n < 0 {
        format!("-{}", fmt_num(n.unsigned_abs()))
    } else {
        "0".to_string()
    }
}

pub fn fmt_compact_k(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.2}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.1}k", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

fn bar(val: u64, total: u64, width: usize) -> String {
    if total == 0 {
        return " ".repeat(width);
    }
    let filled = ((val as f64 / total as f64) * width as f64).round() as usize;
    let filled = filled.min(width);
    format!("{}{}", "#".repeat(filled), "-".repeat(width - filled))
}

fn truncate(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}
