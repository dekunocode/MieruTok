use crate::core::models::{CombinedReport, CompareReport, Lang, Severity};
use crate::core::prescribe::fmt_num;
use crate::render::terminal::{fmt_compact_k, fmt_signed};
use std::fmt::Write;

pub fn render_html(report: &CombinedReport, lang: Lang) -> String {
    let is_ja = lang == Lang::Ja;
    let title = if is_ja {
        "MieruTok 診断レポート"
    } else {
        "MieruTok Diagnostic Report"
    };

    let fixed_bars_svg = build_fixed_cost_svg(report);
    let daily_chart_svg = build_daily_chart_svg(report, is_ja);
    let cold_start_svg = build_daily_first_turn_svg(report, is_ja);

    let mut rx_cards = String::new();
    if report.prescriptions.is_empty() {
        let msg = if is_ja {
            "大きなボトルネックは検出されませんでした。"
        } else {
            "No major bottlenecks detected."
        };
        let _ = writeln!(rx_cards, r#"<p class="muted">{msg}</p>"#);
    } else {
        for p in &report.prescriptions {
            let sev_class = match p.severity {
                Severity::High => "sev-high",
                Severity::Medium => "sev-med",
                Severity::Low => "sev-low",
            };
            let _ = writeln!(
                rx_cards,
                r#"<div class="rx-card">
  <div class="rx-head"><span class="pill {sev_class}">{}</span><strong>{}</strong></div>
  <p class="rx-detail">{}</p>
  <p class="rx-action">{}</p>
</div>"#,
                esc(p.severity.label(lang)),
                esc(&p.title),
                esc(&p.detail),
                esc(&p.action)
            );
        }
    }

    let mut top_fixed_rows = String::new();
    for item in report.audit.items.iter().filter(|i| i.enabled).take(15) {
        let mut badges = String::new();
        if let Some(m) = item.mcp_mode {
            let _ = write!(badges, r#" <span class="badge">{}</span>"#, m.label());
        }
        if item.is_duplicate {
            badges.push_str(r#" <span class="pill sev-high">DUP</span>"#);
        }
        if item.is_long_description {
            let _ = write!(
                badges,
                r#" <span class="pill sev-med">DESC {}t</span>"#,
                fmt_num(item.description_tokens)
            );
        }
        let lazy_col = if item.lazy_potential_tokens > 0 {
            format!("+{}", fmt_num(item.lazy_potential_tokens))
        } else {
            "-".to_string()
        };
        let _ = writeln!(
            top_fixed_rows,
            "<tr><td>{}</td><td>{}{}</td><td>{}</td><td class=\"num\">{}</td><td class=\"num\">{}</td><td class=\"num\">{}</td><td class=\"mono\">{}</td></tr>",
            esc(item.agent.display_name()),
            esc(item.category.label(lang)),
            badges,
            esc(&item.name),
            fmt_num(item.chars),
            fmt_num(item.estimated_tokens),
            lazy_col,
            esc(&item.path)
        );
    }

    let mut model_rows = String::new();
    for m in report.profile.by_model.iter().take(12) {
        let _ = writeln!(
            model_rows,
            "<tr><td>{}</td><td class=\"mono\">{}</td><td class=\"num\">{}</td><td class=\"num\">{}</td><td class=\"num\">{}</td><td class=\"num\">{}</td><td class=\"num\">{:.1}%</td></tr>",
            esc(m.agent.display_name()),
            esc(&m.model),
            fmt_num(m.totals.turns),
            fmt_num(m.totals.uncached_input),
            fmt_num(m.totals.cache_read),
            fmt_num(m.totals.output),
            m.cache_hit_rate
        );
    }

    let mut tool_rows = String::new();
    for t in report.profile.by_tool.iter().take(12) {
        let _ = writeln!(
            tool_rows,
            "<tr><td class=\"mono\">{}</td><td class=\"num\">{}</td><td class=\"num\">{}</td><td class=\"num\">{}</td><td class=\"num\">{}</td></tr>",
            esc(&t.name),
            fmt_num(t.calls),
            fmt_num(t.total_output_chars),
            fmt_num(t.avg_output_chars),
            fmt_num(t.max_output_chars)
        );
    }

    let mut session_rows = String::new();
    for s in report.profile.worst_sessions.iter().take(15) {
        let cold_str = s
            .first_turn_input_tokens
            .map(fmt_compact_k)
            .unwrap_or_else(|| "-".to_string());
        let _ = writeln!(
            session_rows,
            "<tr><td>{}</td><td class=\"mono\">{}</td><td class=\"mono\">{}</td><td class=\"num\">{}</td><td class=\"num\">{}</td><td class=\"num\">{}</td><td class=\"num\">{:.1}%</td><td class=\"num\">{}</td><td class=\"num\">{}</td></tr>",
            esc(s.agent.display_name()),
            esc(&short_id(&s.session_id)),
            esc(&s.primary_model),
            fmt_num(s.totals.turns),
            fmt_num(s.totals.uncached_input),
            esc(&cold_str),
            s.cache_hit_rate,
            s.cache_expiry_count,
            fmt_num(s.recharged_tokens)
        );
    }

    let (ft_val, ft_sub) = if report.profile.first_turn_stats.count > 0 {
        let ft = &report.profile.first_turn_stats;
        (
            format!("{} tok", fmt_num(ft.median)),
            if is_ja {
                format!(
                    "平均 {} / 最小 {} ({} 件)",
                    fmt_compact_k(ft.avg),
                    fmt_compact_k(ft.min),
                    ft.count
                )
            } else {
                format!(
                    "Avg {} / Min {} ({} sessions)",
                    fmt_compact_k(ft.avg),
                    fmt_compact_k(ft.min),
                    ft.count
                )
            },
        )
    } else {
        (
            if is_ja {
                "データなし (0件)".to_string()
            } else {
                "No data (0)".to_string()
            },
            "-".to_string(),
        )
    };

    let gen_ts = report.generated_at.format("%Y-%m-%d %H:%M UTC");
    let redact_badge = if report.redacted {
        if is_ja { "パス匿名化: ON" } else { "Redacted: ON" }
    } else if is_ja {
        "パス匿名化: OFF"
    } else {
        "Redacted: OFF"
    };

    let (
        k_fixed,
        k_uncached,
        k_hit,
        k_expiry,
        s_rx,
        s_fixed,
        s_daily,
        s_models,
        s_tools,
        s_sessions,
    ) = if is_ja {
        (
            "毎ターン固定費 (推定)",
            "新規入力 (非キャッシュ)",
            "キャッシュヒット率",
            "キャッシュ失効再課金",
            "ダイエット処方箋",
            "固定費内訳 (Rules / Skills / MCP)",
            "日別トークン推移・キャッシュ効率",
            "モデル別トークン集計",
            "ツール出力サイズ TOP 12",
            "消費ワーストセッション TOP 15",
        )
    } else {
        (
            "Per-Turn Fixed Cost (Est.)",
            "Uncached Input Tokens",
            "Cache Hit Rate",
            "Cache Expiry Re-billed",
            "Diet Prescriptions",
            "Fixed-Cost Breakdown (Rules / Skills / MCP)",
            "Daily Token Usage & Cache Efficiency",
            "Usage by Model",
            "Top 12 Tools by Output Size",
            "Top 15 Heaviest Sessions",
        )
    };

    format!(
        r#"<!DOCTYPE html>
<html lang="{html_lang}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title}</title>
<style>
:root {{
  --bg: #f6f8fa; --card: #ffffff; --fg: #1f2328; --muted: #59636e;
  --border: #d0d7de; --accent: #0969da; --cache: #2da44e; --uncached: #d97706;
  --high-bg: #ffebe9; --high-fg: #cf222e; --med-bg: #fff8c5; --med-fg: #9a6700;
  --low-bg: #ddf4ff; --low-fg: #0969da; --bar-bg: #eaeef2;
}}
@media (prefers-color-scheme: dark) {{
  :root {{
    --bg: #0d1117; --card: #161b22; --fg: #e6edf3; --muted: #8b949e;
    --border: #30363d; --accent: #58a6ff; --cache: #3fb950; --uncached: #f0883e;
    --high-bg: #3c1618; --high-fg: #ff7b72; --med-bg: #3b2e10; --med-fg: #d29922;
    --low-bg: #12263a; --low-fg: #58a6ff; --bar-bg: #21262d;
  }}
}}
* {{ box-sizing: border-box; }}
body {{
  margin: 0; padding: 24px; background: var(--bg); color: var(--fg);
  font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", "Noto Sans JP", sans-serif;
  line-height: 1.5;
}}
.wrap {{ max-width: 1180px; margin: 0 auto; }}
header {{ display: flex; flex-wrap: wrap; justify-content: space-between; align-items: baseline; gap: 12px; margin-bottom: 20px; }}
h1 {{ margin: 0; font-size: 1.55rem; }}
.meta {{ color: var(--muted); font-size: 0.88rem; display: flex; gap: 12px; flex-wrap: wrap; }}
.badge {{ background: var(--card); border: 1px solid var(--border); padding: 2px 10px; border-radius: 999px; font-size: 0.8rem; }}
.grid {{ display: grid; grid-template-columns: repeat(auto-fit, minmax(220px, 1fr)); gap: 14px; margin-bottom: 22px; }}
.card {{ background: var(--card); border: 1px solid var(--border); border-radius: 10px; padding: 16px; }}
.kpi-label {{ color: var(--muted); font-size: 0.82rem; margin-bottom: 4px; }}
.kpi-val {{ font-size: 1.55rem; font-weight: 700; letter-spacing: -0.02em; }}
.kpi-sub {{ color: var(--muted); font-size: 0.8rem; margin-top: 4px; }}
section {{ background: var(--card); border: 1px solid var(--border); border-radius: 10px; padding: 18px; margin-bottom: 18px; }}
h2 {{ margin: 0 0 12px 0; font-size: 1.1rem; }}
.rx-card {{ border: 1px solid var(--border); border-radius: 8px; padding: 12px 14px; margin-bottom: 10px; }}
.rx-head {{ display: flex; align-items: center; gap: 8px; margin-bottom: 4px; }}
.rx-detail {{ margin: 4px 0; font-size: 0.9rem; color: var(--muted); }}
.rx-action {{ margin: 4px 0 0 0; font-size: 0.9rem; font-weight: 500; }}
.pill {{ display: inline-block; padding: 1px 8px; border-radius: 999px; font-size: 0.75rem; font-weight: 700; }}
.sev-high {{ background: var(--high-bg); color: var(--high-fg); }}
.sev-med {{ background: var(--med-bg); color: var(--med-fg); }}
.sev-low {{ background: var(--low-bg); color: var(--low-fg); }}
.table-wrap {{ overflow-x: auto; }}
table {{ width: 100%; border-collapse: collapse; font-size: 0.86rem; }}
th, td {{ text-align: left; padding: 8px 10px; border-bottom: 1px solid var(--border); white-space: nowrap; }}
th {{ color: var(--muted); font-weight: 600; font-size: 0.8rem; }}
td.num, th.num {{ text-align: right; font-variant-numeric: tabular-nums; }}
td.mono {{ font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace; font-size: 0.8rem; }}
.muted {{ color: var(--muted); }}
svg {{ width: 100%; height: auto; display: block; }}
footer {{ text-align: center; color: var(--muted); font-size: 0.78rem; margin-top: 24px; }}
</style>
</head>
<body>
<div class="wrap">
  <header>
    <h1>{title}</h1>
    <div class="meta">
      <span class="badge">Window: {days}d</span>
      <span class="badge">{redact_badge}</span>
      <span class="badge">{elapsed} ms</span>
      <span>{gen_ts}</span>
    </div>
  </header>

  <div class="grid">
    <div class="card">
      <div class="kpi-label">{k_fixed}</div>
      <div class="kpi-val">~{fixed_tok} tok</div>
      <div class="kpi-sub">{active_items} active | Lazy potential: {lazy_pot_tok} tok</div>
    </div>
    <div class="card">
      <div class="kpi-label">{k_uncached}</div>
      <div class="kpi-val">{uncached_tok}</div>
      <div class="kpi-sub">Cache read: {cache_tok} | Out: {out_tok}</div>
    </div>
    <div class="card">
      <div class="kpi-label">{k_hit}</div>
      <div class="kpi-val">{hit_rate:.1}%</div>
      <div class="kpi-sub">{sessions} sessions / {turns} turns</div>
    </div>
    <div class="card">
      <div class="kpi-label">{k_expiry}</div>
      <div class="kpi-val">{recharged_tok}</div>
      <div class="kpi-sub">{expiry_count} events | {warnings} skipped lines</div>
    </div>
    <div class="card">
      <div class="kpi-label">{k_cold}</div>
      <div class="kpi-val">{ft_val}</div>
      <div class="kpi-sub">{ft_sub}</div>
    </div>
  </div>

  <section>
    <h2>{s_rx}</h2>
    {rx_cards}
    <div class="rx-card" style="background:var(--bar-bg);">
      <strong>{preset_tip_title}</strong>
      <p class="rx-detail"><code>mierutok preset apply dev --dry-run</code> / <code>mierutok preset apply minimal --dry-run</code></p>
    </div>
  </section>

  <section>
    <h2>{s_fixed}</h2>
    {fixed_bars_svg}
    <div class="table-wrap" style="margin-top:14px;">
      <table>
        <thead><tr><th>Agent</th><th>Category</th><th>Name</th><th class="num">Chars</th><th class="num">Fixed Tok</th><th class="num">Lazy Pot.</th><th>Path</th></tr></thead>
        <tbody>{top_fixed_rows}</tbody>
      </table>
    </div>
  </section>

  <section>
    <h2>{s_daily}</h2>
    {daily_chart_svg}
  </section>

  <section>
    <h2>{s_cold}</h2>
    {cold_start_svg}
  </section>

  <section>
    <h2>{s_models}</h2>
    <div class="table-wrap">
      <table>
        <thead><tr><th>Agent</th><th>Model</th><th class="num">Turns</th><th class="num">Uncached</th><th class="num">Cache Read</th><th class="num">Output</th><th class="num">Cache Hit</th></tr></thead>
        <tbody>{model_rows}</tbody>
      </table>
    </div>
  </section>

  <section>
    <h2>{s_tools}</h2>
    <div class="table-wrap">
      <table>
        <thead><tr><th>Tool</th><th class="num">Calls</th><th class="num">Total Chars</th><th class="num">Avg Chars</th><th class="num">Max Chars</th></tr></thead>
        <tbody>{tool_rows}</tbody>
      </table>
    </div>
  </section>

  <section>
    <h2>{s_sessions}</h2>
    <div class="table-wrap">
      <table>
        <thead><tr><th>Agent</th><th>Session</th><th>Model</th><th class="num">Turns</th><th class="num">Uncached</th><th class="num">First Turn</th><th class="num">Cache Hit</th><th class="num">Expiries</th><th class="num">Re-billed</th></tr></thead>
        <tbody>{session_rows}</tbody>
      </table>
    </div>
  </section>

  <footer>Generated locally by MieruTok (offline, read-only, zero external assets).</footer>
</div>
</body>
</html>
"#,
        html_lang = if is_ja { "ja" } else { "en" },
        days = report.days,
        elapsed = report.total_elapsed_ms,
        fixed_tok = fmt_num(report.audit.total_estimated_tokens),
        active_items = report.audit.active_items,
        lazy_pot_tok = fmt_num(report.audit.total_lazy_potential_tokens),
        preset_tip_title = if is_ja {
            "安全なプロファイル切替プレビュー（自動バックアップ・復元対応）"
        } else {
            "Preview Safe Profile Switching (with automatic backup & restore)"
        },
        uncached_tok = fmt_num(report.profile.totals.uncached_input),
        cache_tok = fmt_num(report.profile.totals.cache_read),
        out_tok = fmt_num(report.profile.totals.output),
        hit_rate = report.profile.cache_hit_rate,
        sessions = report.profile.sessions_in_window,
        turns = fmt_num(report.profile.totals.turns),
        recharged_tok = fmt_num(report.profile.total_recharged_tokens),
        expiry_count = report.profile.cache_expiries.len(),
        warnings = report.profile.parse_warnings,
        k_cold = if is_ja {
            "初回ターン実測 (中央値)"
        } else {
            "First-Turn Measured (Median)"
        },
        s_cold = if is_ja {
            "初回ターン (コールドスタート) 日別推移"
        } else {
            "Daily First-Turn (Cold-Start) Input Trend"
        },
    )
}

fn build_fixed_cost_svg(report: &CombinedReport) -> String {
    if report.audit.by_category.is_empty() || report.audit.total_estimated_tokens == 0 {
        return r#"<p class="muted">No fixed-cost items found.</p>"#.to_string();
    }
    let width = 760;
    let row_h = 30;
    let height = report.audit.by_category.len() * row_h + 12;
    let bar_x = 130;
    let max_bar_w = 480.0;
    let total = report.audit.total_estimated_tokens as f64;

    let mut body = String::new();
    for (idx, cat) in report.audit.by_category.iter().enumerate() {
        let y = 8 + idx * row_h;
        let pct = (cat.estimated_tokens as f64 / total).clamp(0.0, 1.0);
        let w = (pct * max_bar_w).max(2.0);
        let _ = writeln!(
            body,
            r#"<text x="0" y="{ty}" fill="currentColor" font-size="13">{name} ({cnt})</text>
<rect x="{bar_x}" y="{ry}" width="{max_bar_w}" height="16" rx="4" fill="var(--bar-bg)"/>
<rect x="{bar_x}" y="{ry}" width="{w:.1}" height="16" rx="4" fill="var(--accent)"/>
<text x="{vx}" y="{ty}" fill="currentColor" font-size="12">{tok} tok ({pct_num:.0}%)</text>"#,
            ty = y + 13,
            ry = y + 1,
            name = esc(&cat.name),
            cnt = cat.count,
            vx = bar_x + 492,
            tok = fmt_num(cat.estimated_tokens),
            pct_num = pct * 100.0
        );
    }

    format!(
        r#"<svg viewBox="0 0 {width} {height}" role="img" aria-label="Fixed cost breakdown">{body}</svg>"#
    )
}

fn build_daily_chart_svg(report: &CombinedReport, is_ja: bool) -> String {
    let days: Vec<_> = report.profile.by_day.iter().rev().take(14).rev().collect();
    if days.is_empty() {
        return format!(
            r#"<p class="muted">{}</p>"#,
            if is_ja {
                "対象期間内のログデータがありません。"
            } else {
                "No session logs in the selected window."
            }
        );
    }

    let width = 820.0;
    let height = 220.0;
    let pad_l = 44.0;
    let pad_r = 20.0;
    let pad_t = 24.0;
    let pad_b = 44.0;
    let plot_w = width - pad_l - pad_r;
    let plot_h = height - pad_t - pad_b;

    let max_in = days
        .iter()
        .map(|d| d.totals.total_input())
        .max()
        .unwrap_or(1)
        .max(1) as f64;

    let n = days.len() as f64;
    let slot_w = plot_w / n;
    let bar_w = (slot_w * 0.62).clamp(10.0, 44.0);

    let mut body = String::new();
    // Legend
    let _ = writeln!(
        body,
        r#"<rect x="{pad_l}" y="4" width="10" height="10" rx="2" fill="var(--cache)"/>
<text x="{lx1}" y="13" fill="currentColor" font-size="11">Cache Read</text>
<rect x="{lx2}" y="4" width="10" height="10" rx="2" fill="var(--uncached)"/>
<text x="{lx3}" y="13" fill="currentColor" font-size="11">Uncached Input</text>"#,
        lx1 = pad_l + 15.0,
        lx2 = pad_l + 96.0,
        lx3 = pad_l + 111.0
    );

    // Baseline
    let base_y = pad_t + plot_h;
    let _ = writeln!(
        body,
        r#"<line x1="{pad_l}" y1="{base_y}" x2="{x2}" y2="{base_y}" stroke="var(--border)" stroke-width="1"/>"#,
        x2 = width - pad_r
    );

    for (i, d) in days.iter().enumerate() {
        let cx = pad_l + slot_w * (i as f64 + 0.5);
        let x = cx - bar_w / 2.0;
        let cache_h = (d.totals.cache_read as f64 / max_in) * plot_h;
        let uncached_h = (d.totals.uncached_input as f64 / max_in) * plot_h;

        let cache_y = base_y - cache_h;
        let uncached_y = cache_y - uncached_h;

        let _ = writeln!(
            body,
            r#"<rect x="{x:.1}" y="{cache_y:.1}" width="{bar_w:.1}" height="{cache_h:.1}" fill="var(--cache)"><title>{date}: cache {c} / uncached {u} ({hit:.1}%)</title></rect>
<rect x="{x:.1}" y="{uncached_y:.1}" width="{bar_w:.1}" height="{uncached_h:.1}" fill="var(--uncached)"><title>{date}: cache {c} / uncached {u} ({hit:.1}%)</title></rect>
<text x="{cx:.1}" y="{ly}" text-anchor="middle" fill="var(--muted)" font-size="10">{short_date}</text>
<text x="{cx:.1}" y="{hy}" text-anchor="middle" fill="currentColor" font-size="9">{hit:.0}%</text>"#,
            date = esc(&d.date),
            c = fmt_num(d.totals.cache_read),
            u = fmt_num(d.totals.uncached_input),
            hit = d.cache_hit_rate,
            ly = base_y + 15.0,
            short_date = esc(d.date.get(5..).unwrap_or(&d.date)),
            hy = base_y + 29.0
        );
    }

    format!(
        r#"<svg viewBox="0 0 {width} {height}" role="img" aria-label="Daily token usage">{body}</svg>"#
    )
}

fn build_daily_first_turn_svg(report: &CombinedReport, is_ja: bool) -> String {
    let mut days: Vec<_> = report
        .profile
        .by_day
        .iter()
        .filter(|d| d.first_turn_stats.count > 0)
        .rev()
        .take(14)
        .collect();
    days.reverse();
    if days.is_empty() {
        return format!(
            r#"<p class="muted">{}</p>"#,
            if is_ja {
                "初回ターン実測データがありません (0件)。"
            } else {
                "No first-turn measured data (0)."
            }
        );
    }

    let width: f64 = 820.0;
    let height: f64 = 210.0;
    let pad_l = 44.0;
    let pad_r = 20.0;
    let pad_t = 24.0;
    let pad_b = 44.0;
    let plot_w = width - pad_l - pad_r;
    let plot_h = height - pad_t - pad_b;

    let max_med = days
        .iter()
        .map(|d| d.first_turn_stats.median)
        .max()
        .unwrap_or(1)
        .max(1) as f64;

    let n = days.len() as f64;
    let slot_w = plot_w / n;
    let bar_w = (slot_w * 0.56).clamp(10.0, 44.0);
    let base_y = pad_t + plot_h;

    let mut body = String::new();
    let _ = writeln!(
        body,
        r#"<rect x="{pad_l}" y="4" width="10" height="10" rx="2" fill="var(--accent)"/>
<text x="{lx}" y="13" fill="currentColor" font-size="11">{lbl}</text>
<line x1="{pad_l}" y1="{base_y}" x2="{x2}" y2="{base_y}" stroke="var(--border)" stroke-width="1"/>"#,
        lx = pad_l + 15.0,
        lbl = if is_ja {
            "初回ターン中央値 (input_tokens)"
        } else {
            "First-Turn Median (input_tokens)"
        },
        x2 = width - pad_r
    );

    for (i, d) in days.iter().enumerate() {
        let ft = &d.first_turn_stats;
        let cx = pad_l + slot_w * (i as f64 + 0.5);
        let x = cx - bar_w / 2.0;
        let h = ((ft.median as f64 / max_med) * plot_h).max(2.0);
        let y = base_y - h;
        let _ = writeln!(
            body,
            r#"<rect x="{x:.1}" y="{y:.1}" width="{bar_w:.1}" height="{h:.1}" rx="3" fill="var(--accent)"><title>{date}: median {med} / avg {avg} / min {min} (n={cnt})</title></rect>
<text x="{cx:.1}" y="{vy:.1}" text-anchor="middle" fill="currentColor" font-size="9">{val}</text>
<text x="{cx:.1}" y="{ly:.1}" text-anchor="middle" fill="var(--muted)" font-size="10">{short_date}</text>
<text x="{cx:.1}" y="{ny:.1}" text-anchor="middle" fill="var(--muted)" font-size="9">n={cnt}</text>"#,
            date = esc(&d.date),
            med = fmt_num(ft.median),
            avg = fmt_num(ft.avg),
            min = fmt_num(ft.min),
            cnt = ft.count,
            vy = (y - 4.0).max(16.0),
            val = esc(&fmt_compact_k(ft.median)),
            ly = base_y + 15.0,
            short_date = esc(d.date.get(5..).unwrap_or(&d.date)),
            ny = base_y + 29.0
        );
    }

    format!(
        r#"<svg viewBox="0 0 {width} {height}" role="img" aria-label="Daily first-turn cold-start tokens">{body}</svg>"#
    )
}

fn short_id(id: &str) -> String {
    if id.len() > 14 {
        format!("{}…", &id[..13])
    } else {
        id.to_string()
    }
}

fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

pub fn render_compare_html(cmp: &CompareReport, lang: Lang) -> String {
    let is_ja = lang == Lang::Ja;
    let title = if is_ja {
        format!("MieruTok Before/After 比較 ({} → {})", cmp.before_label, cmp.after_label)
    } else {
        format!("MieruTok Comparison ({} → {})", cmp.before_label, cmp.after_label)
    };

    let mut cat_rows = String::new();
    for c in &cmp.by_category {
        let cls = if c.delta_tokens < 0 {
            "good"
        } else if c.delta_tokens > 0 {
            "bad"
        } else {
            ""
        };
        let _ = writeln!(
            cat_rows,
            "<tr><td>{}</td><td class=\"num\">{}</td><td class=\"num\">{}</td><td class=\"num {cls}\">{}</td></tr>",
            esc(&c.name),
            fmt_num(c.before_tokens),
            fmt_num(c.after_tokens),
            esc(&fmt_signed(c.delta_tokens))
        );
    }

    let mut item_rows = String::new();
    for c in &cmp.changed_items {
        let cls = if c.delta_tokens < 0 { "good" } else { "bad" };
        let _ = writeln!(
            item_rows,
            "<tr><td class=\"mono\">{}</td><td class=\"num\">{}</td><td class=\"num\">{}</td><td class=\"num {cls}\">{}</td></tr>",
            esc(&c.name),
            fmt_num(c.before_tokens),
            fmt_num(c.after_tokens),
            esc(&fmt_signed(c.delta_tokens))
        );
    }

    let ft = &cmp.first_turn;
    let ft_section = {
        let heading = if is_ja {
            format!(
                "初回ターン実測 (コールドスタート: Before 以前 {} 件 vs After 以降 {} 件)",
                ft.before.count, ft.after.count
            )
        } else {
            format!(
                "First-Turn Measured (Cold Start: <= Before {} vs >= After {} sessions)",
                ft.before.count, ft.after.count
            )
        };
        if ft.before.count == 0 && ft.after.count == 0 {
            let empty_msg = if is_ja { "データなし (0件)" } else { "No data (0)" };
            format!(r#"<section><h2>{}</h2><p class="kpi-sub">{empty_msg}</p></section>"#, esc(&heading))
        } else {
            let fmt_side = |count: usize, v: u64| -> String {
                if count > 0 {
                    format!("{} tok", fmt_num(v))
                } else if is_ja {
                    "データなし (0件)".to_string()
                } else {
                    "No data (0)".to_string()
                }
            };
            let fmt_d = |d: Option<&crate::core::models::MetricDelta>| -> (&'static str, String) {
                match d {
                    Some(m) => (
                        if m.delta <= 0 { "good" } else { "bad" },
                        format!("{} tok ({:+.1}%)", fmt_signed(m.delta), m.delta_pct),
                    ),
                    None => ("", "-".to_string()),
                }
            };
            let (mc, md) = fmt_d(ft.median_delta.as_ref());
            let (ac, ad) = fmt_d(ft.avg_delta.as_ref());
            let (nc, nd) = fmt_d(ft.min_delta.as_ref());
            let (l_med, l_avg, l_min) = if is_ja {
                ("中央値 (Median)", "平均値 (Avg)", "最小値 (Min)")
            } else {
                ("Median", "Average", "Minimum")
            };
            format!(
                r#"<section>
    <h2>{heading}</h2>
    <table>
      <thead><tr><th>Metric</th><th class="num">Before ({bc})</th><th class="num">After ({ac_cnt})</th><th class="num">Delta</th></tr></thead>
      <tbody>
        <tr><td>{l_med}</td><td class="num">{bm}</td><td class="num">{am}</td><td class="num {mc}">{md}</td></tr>
        <tr><td>{l_avg}</td><td class="num">{ba}</td><td class="num">{aa}</td><td class="num {ac}">{ad}</td></tr>
        <tr><td>{l_min}</td><td class="num">{bn}</td><td class="num">{an}</td><td class="num {nc}">{nd}</td></tr>
      </tbody>
    </table>
  </section>"#,
                heading = esc(&heading),
                bc = ft.before.count,
                ac_cnt = ft.after.count,
                bm = esc(&fmt_side(ft.before.count, ft.before.median)),
                am = esc(&fmt_side(ft.after.count, ft.after.median)),
                ba = esc(&fmt_side(ft.before.count, ft.before.avg)),
                aa = esc(&fmt_side(ft.after.count, ft.after.avg)),
                bn = esc(&fmt_side(ft.before.count, ft.before.min)),
                an = esc(&fmt_side(ft.after.count, ft.after.min)),
                md = esc(&md),
                ad = esc(&ad),
                nd = esc(&nd),
            )
        }
    };

    format!(
        r#"<!DOCTYPE html>
<html lang="{html_lang}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title}</title>
<style>
:root {{
  --bg: #f6f8fa; --card: #ffffff; --fg: #1f2328; --muted: #59636e;
  --border: #d0d7de; --good: #1a7f37; --bad: #cf222e;
}}
@media (prefers-color-scheme: dark) {{
  :root {{
    --bg: #0d1117; --card: #161b22; --fg: #e6edf3; --muted: #8b949e;
    --border: #30363d; --good: #3fb950; --bad: #ff7b72;
  }}
}}
body {{ margin: 0; padding: 24px; background: var(--bg); color: var(--fg); font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", "Noto Sans JP", sans-serif; }}
.wrap {{ max-width: 1020px; margin: 0 auto; }}
.grid {{ display: grid; grid-template-columns: repeat(auto-fit, minmax(220px, 1fr)); gap: 14px; margin: 18px 0; }}
.card, section {{ background: var(--card); border: 1px solid var(--border); border-radius: 10px; padding: 16px; margin-bottom: 16px; }}
.kpi-label {{ color: var(--muted); font-size: 0.82rem; }}
.kpi-val {{ font-size: 1.45rem; font-weight: 700; margin-top: 4px; }}
.kpi-sub {{ color: var(--muted); font-size: 0.82rem; margin-top: 4px; }}
.good {{ color: var(--good); font-weight: 600; }}
.bad {{ color: var(--bad); font-weight: 600; }}
table {{ width: 100%; border-collapse: collapse; font-size: 0.88rem; }}
th, td {{ text-align: left; padding: 8px 10px; border-bottom: 1px solid var(--border); }}
td.num, th.num {{ text-align: right; font-variant-numeric: tabular-nums; }}
td.mono {{ font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace; font-size: 0.8rem; }}
</style>
</head>
<body>
<div class="wrap">
  <h1>{title}</h1>
  <div class="grid">
    <div class="card">
      <div class="kpi-label">{k_fixed}</div>
      <div class="kpi-val {f_cls}">{f_delta} tok ({f_pct:+.1}%)</div>
      <div class="kpi-sub">{f_b} → {f_a} tok</div>
    </div>
    <div class="card">
      <div class="kpi-label">{k_hit}</div>
      <div class="kpi-val {h_cls}">{h_delta:+.1} pt</div>
      <div class="kpi-sub">{h_b:.1}% → {h_a:.1}%</div>
    </div>
    <div class="card">
      <div class="kpi-label">{k_uncached}</div>
      <div class="kpi-val {u_cls}">{u_delta} tok ({u_pct:+.1}%)</div>
      <div class="kpi-sub">{u_b} → {u_a} tok</div>
    </div>
    <div class="card">
      <div class="kpi-label">{k_exp}</div>
      <div class="kpi-val {e_cls}">{e_delta}</div>
      <div class="kpi-sub">{e_b} → {e_a} events</div>
    </div>
  </div>
  {ft_section}
  <section>
    <h2>{s_cat}</h2>
    <table><thead><tr><th>Category</th><th class="num">Before</th><th class="num">After</th><th class="num">Delta</th></tr></thead><tbody>{cat_rows}</tbody></table>
  </section>
  <section>
    <h2>{s_items}</h2>
    <table><thead><tr><th>Item</th><th class="num">Before</th><th class="num">After</th><th class="num">Delta</th></tr></thead><tbody>{item_rows}</tbody></table>
  </section>
</div>
</body>
</html>
"#,
        html_lang = if is_ja { "ja" } else { "en" },
        title = esc(&title),
        k_fixed = if is_ja { "毎ターン確定固定費" } else { "Per-Turn Fixed Cost" },
        f_cls = if cmp.fixed_tokens.delta <= 0 { "good" } else { "bad" },
        f_delta = esc(&fmt_signed(cmp.fixed_tokens.delta)),
        f_pct = cmp.fixed_tokens.delta_pct,
        f_b = fmt_num(cmp.fixed_tokens.before.max(0) as u64),
        f_a = fmt_num(cmp.fixed_tokens.after.max(0) as u64),
        k_hit = if is_ja { "キャッシュヒット率" } else { "Cache Hit Rate" },
        h_cls = if cmp.cache_hit_rate_delta_pts >= 0.0 { "good" } else { "bad" },
        h_delta = cmp.cache_hit_rate_delta_pts,
        h_b = cmp.cache_hit_rate_before,
        h_a = cmp.cache_hit_rate_after,
        k_uncached = if is_ja { "新規入力トークン" } else { "Uncached Input" },
        u_cls = if cmp.uncached_input.delta <= 0 { "good" } else { "bad" },
        u_delta = esc(&fmt_signed(cmp.uncached_input.delta)),
        u_pct = cmp.uncached_input.delta_pct,
        u_b = fmt_num(cmp.uncached_input.before.max(0) as u64),
        u_a = fmt_num(cmp.uncached_input.after.max(0) as u64),
        k_exp = if is_ja { "キャッシュ失効件数" } else { "Cache Expiries" },
        e_cls = if cmp.cache_expiry_count.delta <= 0 { "good" } else { "bad" },
        e_delta = esc(&fmt_signed(cmp.cache_expiry_count.delta)),
        e_b = cmp.cache_expiry_count.before,
        e_a = cmp.cache_expiry_count.after,
        s_cat = if is_ja { "カテゴリ別固定費差分" } else { "Fixed-Cost Delta by Category" },
        s_items = if is_ja { "増減アイテム一覧" } else { "Changed Items" },
    )
}
