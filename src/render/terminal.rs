use crate::core::models::{AuditReport, CombinedReport, Lang, ProfileReport};
use crate::core::prescribe::fmt_num;
use std::fmt::Write;

pub fn render_audit(report: &AuditReport, lang: Lang) -> String {
    let mut out = String::new();
    match lang {
        Lang::Ja => {
            let _ = writeln!(out, "=== TokenLens 固定費レントゲン (Audit) ===");
            let _ = writeln!(
                out,
                "有効アイテム: {} 件 (無効: {} 件) | 合計: {} 文字 / 推定 {} tok/ターン\n",
                report.active_items,
                report.disabled_items,
                fmt_num(report.total_chars),
                fmt_num(report.total_estimated_tokens)
            );
        }
        Lang::En => {
            let _ = writeln!(out, "=== TokenLens Fixed-Cost X-Ray (Audit) ===");
            let _ = writeln!(
                out,
                "Active items: {} (disabled: {}) | Total: {} chars / ~{} tok/turn\n",
                report.active_items,
                report.disabled_items,
                fmt_num(report.total_chars),
                fmt_num(report.total_estimated_tokens)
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
        let _ = writeln!(
            out,
            "  {:>2}. [{:<11} {:<6}] {:<26} {:>7} tok  {}",
            idx + 1,
            item.agent.display_name(),
            item.category.label(lang),
            truncate(&item.name, 26),
            fmt_num(item.estimated_tokens),
            item.path
        );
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
                "=== TokenLens 実測ログ解析 (直近 {} 日 | {}ms) ===",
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
                "キャッシュ失効検出: {} 件 (再課金計: {} tok)\n",
                report.cache_expiries.len(),
                fmt_num(report.total_recharged_tokens)
            );
        }
        Lang::En => {
            let _ = writeln!(
                out,
                "=== TokenLens Usage Profile (Last {} days | {}ms) ===",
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
                "Cache expiry events: {} (re-billed total: {} tok)\n",
                report.cache_expiries.len(),
                fmt_num(report.total_recharged_tokens)
            );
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
            let _ = writeln!(
                out,
                "  {}  turns:{:>4}  uncached:{:>10}  cache:{:>11}  hit:{:>5.1}%  exp:{}",
                d.date,
                d.totals.turns,
                fmt_num(d.totals.uncached_input),
                fmt_num(d.totals.cache_read),
                d.cache_hit_rate,
                d.cache_expiry_count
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
            let _ = writeln!(
                out,
                "  {:<11} {:<16} {:<20} uncached:{:>9}  hit:{:>5.1}%  exp:{}",
                s.agent.display_name(),
                truncate(&s.session_id, 16),
                truncate(&s.primary_model, 20),
                fmt_num(s.totals.uncached_input),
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
                "=== TokenLens サマリー (直近 {} 日 | {}ms) ===",
                report.days, report.total_elapsed_ms
            );
            let _ = writeln!(
                out,
                "固定費: 推定 {} tok/ターン ({} 件) | 実測: 新規 {} / キャッシュ {} / 出力 {} (キャッシュ率 {:.1}%)",
                fmt_num(report.audit.total_estimated_tokens),
                report.audit.active_items,
                fmt_num(report.profile.totals.uncached_input),
                fmt_num(report.profile.totals.cache_read),
                fmt_num(report.profile.totals.output),
                report.profile.cache_hit_rate
            );
            let _ = writeln!(
                out,
                "セッション: {} 件 ({} ターン) | キャッシュ失効: {} 件 (再課金 {} tok)\n",
                report.profile.sessions_in_window,
                fmt_num(report.profile.totals.turns),
                report.profile.cache_expiries.len(),
                fmt_num(report.profile.total_recharged_tokens)
            );
        }
        Lang::En => {
            let _ = writeln!(
                out,
                "=== TokenLens Summary (Last {} days | {}ms) ===",
                report.days, report.total_elapsed_ms
            );
            let _ = writeln!(
                out,
                "Fixed cost: ~{} tok/turn ({} items) | Usage: uncached {} / cache {} / out {} (hit {:.1}%)",
                fmt_num(report.audit.total_estimated_tokens),
                report.audit.active_items,
                fmt_num(report.profile.totals.uncached_input),
                fmt_num(report.profile.totals.cache_read),
                fmt_num(report.profile.totals.output),
                report.profile.cache_hit_rate
            );
            let _ = writeln!(
                out,
                "Sessions: {} ({} turns) | Cache expiries: {} (re-billed {} tok)\n",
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

    out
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
