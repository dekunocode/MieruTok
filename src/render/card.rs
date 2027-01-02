use crate::core::health::{HealthGrade, HealthSummary, evaluate_health};
use crate::core::models::{CombinedReport, CostCategory, Lang};
use crate::core::prescribe::fmt_num;
use crate::core::redact::redact_text;
use crate::render::terminal::fmt_compact_k;
use crate::updater::CURRENT_VERSION;
use resvg::usvg;
use std::path::Path;
use std::sync::{Arc, OnceLock};

pub const CARD_WIDTH: u32 = 1200;
pub const CARD_HEIGHT: u32 = 630;

static SYSTEM_FONTDB: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();

fn shared_fontdb() -> Arc<usvg::fontdb::Database> {
    Arc::clone(SYSTEM_FONTDB.get_or_init(|| {
        let mut db = usvg::fontdb::Database::new();
        db.load_system_fonts();
        Arc::new(db)
    }))
}

#[derive(Debug, Clone)]
struct CardBottleneck {
    rank: usize,
    tag: String,
    label: String,
    tokens: u64,
    pct: f64,
}

#[derive(Debug, Clone)]
struct CardData {
    health: HealthSummary,
    redacted: bool,
    timestamp_utc: String,
    cache_hit_rate: f64,
    total_turns: u64,
    first_turn_median: Option<u64>,
    duplicate_count: usize,
    long_desc_count: usize,
    bottlenecks: Vec<CardBottleneck>,
}

/// Sanitizes arbitrary display text for diagnosis cards when `redact` is enabled.
/// Masks home directory prefixes, standard `/Users/<name>` & `/home/<name>` paths,
/// and any remaining standalone occurrences of the OS username derived from `home_dir`.
pub fn sanitize_card_text(input: &str, home_dir: Option<&Path>, redact: bool) -> String {
    if !redact {
        return input.to_string();
    }
    let mut out = redact_text(input, home_dir, true);
    if let Some(username) = home_dir
        .and_then(|h| h.file_name())
        .and_then(|s| s.to_str())
        .map(str::trim)
        .filter(|s| s.len() >= 2)
    {
        out = replace_ci(&out, username, "<user>");
    }
    out
}

fn replace_ci(haystack: &str, needle: &str, replacement: &str) -> String {
    if needle.is_empty() {
        return haystack.to_string();
    }
    let lower_h = haystack.to_ascii_lowercase();
    let lower_n = needle.to_ascii_lowercase();
    if lower_h.len() != haystack.len() {
        // Fallback for non-ASCII case changes: exact replace
        return haystack.replace(needle, replacement);
    }
    let mut result = String::with_capacity(haystack.len());
    let mut last = 0;
    for (idx, _) in lower_h.match_indices(&lower_n) {
        result.push_str(&haystack[last..idx]);
        result.push_str(replacement);
        last = idx + needle.len();
    }
    result.push_str(&haystack[last..]);
    result
}

fn build_card_data(
    report: &CombinedReport,
    lang: Lang,
    home_dir: Option<&Path>,
    redact: bool,
) -> CardData {
    let effective_redact = redact || report.redacted;
    let mut health = evaluate_health(&report.audit, &report.profile, lang);
    health.diagnosis = sanitize_card_text(&health.diagnosis, home_dir, effective_redact);
    health.cost_basis_note =
        sanitize_card_text(&health.cost_basis_note, home_dir, effective_redact);

    let total_fixed = report.audit.total_estimated_tokens.max(1);
    let mut active_items: Vec<_> = report
        .audit
        .items
        .iter()
        .filter(|item| item.enabled && item.estimated_tokens > 0)
        .collect();
    active_items.sort_by(|a, b| {
        b.estimated_tokens
            .cmp(&a.estimated_tokens)
            .then_with(|| a.name.cmp(&b.name))
    });

    let bottlenecks: Vec<CardBottleneck> = active_items
        .into_iter()
        .take(5)
        .enumerate()
        .map(|(idx, item)| {
            let tag = match item.category {
                CostCategory::Rule => "RULE",
                CostCategory::Skill => "SKILL",
                CostCategory::Plugin => "PLUGIN",
                CostCategory::Mcp => "MCP",
            }
            .to_string();

            let raw_label = if effective_redact {
                // In redacted mode, avoid leaking machine-specific folder paths or usernames.
                // Keep concise sanitized item name + agent label only.
                let safe_name = sanitize_card_text(&item.name, home_dir, true);
                format!("[{}] {}", item.agent.display_name(), safe_name)
            } else {
                format!("[{}] {} ({})", item.agent.display_name(), item.name, item.group)
            };
            let pct = (item.estimated_tokens as f64 / total_fixed as f64) * 100.0;
            CardBottleneck {
                rank: idx + 1,
                tag,
                label: truncate_chars(&raw_label, 48),
                tokens: item.estimated_tokens,
                pct,
            }
        })
        .collect();

    let first_turn_median = if report.profile.first_turn_stats.count > 0 {
        Some(report.profile.first_turn_stats.median)
    } else {
        None
    };

    CardData {
        health,
        redacted: effective_redact,
        timestamp_utc: report.generated_at.format("%Y-%m-%d %H:%M UTC").to_string(),
        cache_hit_rate: report.profile.cache_hit_rate,
        total_turns: report.profile.totals.turns,
        first_turn_median,
        duplicate_count: report.audit.duplicate_skills.len(),
        long_desc_count: report.audit.long_description_skills.len(),
        bottlenecks,
    }
}

/// Generates a shareable Markdown X-Ray Diagnosis Card suitable for pasting into SNS, blogs, or PRs.
/// Strictly honors `redact` so usernames, home paths, and personal identifiers are masked.
pub fn render_diagnosis_card_markdown(
    report: &CombinedReport,
    lang: Lang,
    home_dir: Option<&Path>,
    redact: bool,
) -> String {
    let data = build_card_data(report, lang, home_dir, redact);
    let h = &data.health;
    let seg = &h.segments;
    let total_seg = seg.total().max(1) as f64;
    let is_ja = lang == Lang::Ja;

    let mut md = String::new();
    if is_ja {
        let privacy = if data.redacted { " (匿名化済)" } else { "" };
        md.push_str(&format!(
            "## MieruTok 固定費レントゲン診断カード{privacy}\n\n"
        ));
        md.push_str(&format!(
            "- **健全度ランク**: **{} ({})** — {}\n",
            h.grade.as_str(),
            h.grade.label(lang),
            h.diagnosis
        ));
        md.push_str(&format!(
            "- **毎ターン確定固定費**: `~{} tok` (200k コンテキスト枠の **{:.1}%**)\n",
            fmt_num(h.total_fixed_tokens),
            h.context_pct
        ));
        md.push_str(&format!(
            "- **今すぐ削れる推定余地**: `-{} tok (-{:.0}%)` (月間削減目安: `-${:.2}` / 約 `-¥{}`)\n",
            fmt_num(h.savable_tokens),
            h.savable_pct,
            h.cost.savable_monthly_usd,
            fmt_num(h.cost.savable_monthly_jpy.round() as u64)
        ));
        md.push_str(&format!(
            "- **月間固定費コスト目安**: `${:.2}` / 約 `¥{}` ({} tok/月)\n",
            h.cost.monthly_usd,
            fmt_num(h.cost.monthly_jpy.round() as u64),
            fmt_compact_k(h.cost.monthly_tokens)
        ));
        if data.total_turns > 0 {
            let ft_str = data
                .first_turn_median
                .map(|m| format!(" / 初回ターン中央値 `{} tok`", fmt_num(m)))
                .unwrap_or_default();
            md.push_str(&format!(
                "- **セッション実測**: キャッシュヒット率 **{:.1}%** ({} ターン){ft_str}\n",
                data.cache_hit_rate,
                fmt_num(data.total_turns)
            ));
        }

        md.push_str("\n### カテゴリ内訳\n\n");
        md.push_str("| カテゴリ | トークン | 構成比 | バー |\n");
        md.push_str("|---|---:|---:|---|\n");
        for (label, tok) in [
            ("Rules", seg.rules_tokens),
            ("スキル", seg.skills_tokens),
            ("Eager MCP", seg.eager_mcp_tokens),
            ("Lazy カタログ", seg.lazy_catalog_tokens),
            ("その他", seg.other_tokens),
        ] {
            if tok == 0 {
                continue;
            }
            let pct = (tok as f64 / total_seg) * 100.0;
            md.push_str(&format!(
                "| {label} | {} tok | {:.1}% | `{}` |\n",
                fmt_num(tok),
                pct,
                ascii_bar(pct, 16)
            ));
        }

        if !data.bottlenecks.is_empty() {
            md.push_str("\n### 上位ボトルネック\n\n");
            for b in &data.bottlenecks {
                md.push_str(&format!(
                    "{}. `[{}]` {} — **{} tok** ({:.1}%)\n",
                    b.rank,
                    b.tag,
                    b.label,
                    fmt_num(b.tokens),
                    b.pct
                ));
            }
        }
        md.push_str(&format!(
            "\n> {}  \n> Generated locally by MieruTok v{} ({})\n",
            h.cost_basis_note, CURRENT_VERSION, data.timestamp_utc
        ));
    } else {
        let privacy = if data.redacted { " (Redacted)" } else { "" };
        md.push_str(&format!(
            "## MieruTok Fixed-Cost X-Ray Card{privacy}\n\n"
        ));
        md.push_str(&format!(
            "- **Health Grade**: **{} ({})** — {}\n",
            h.grade.as_str(),
            h.grade.label(lang),
            h.diagnosis
        ));
        md.push_str(&format!(
            "- **Per-Turn Fixed Cost**: `~{} tok` (**{:.1}%** of 200k context window)\n",
            fmt_num(h.total_fixed_tokens),
            h.context_pct
        ));
        md.push_str(&format!(
            "- **Est. Immediate Savings**: `-{} tok (-{:.0}%)` (Est. `-${:.2}/mo` / `~-¥{}`)\n",
            fmt_num(h.savable_tokens),
            h.savable_pct,
            h.cost.savable_monthly_usd,
            fmt_num(h.cost.savable_monthly_jpy.round() as u64)
        ));
        md.push_str(&format!(
            "- **Est. Monthly Fixed Cost**: `${:.2}` / `~¥{}` ({} tok/mo)\n",
            h.cost.monthly_usd,
            fmt_num(h.cost.monthly_jpy.round() as u64),
            fmt_compact_k(h.cost.monthly_tokens)
        ));
        if data.total_turns > 0 {
            let ft_str = data
                .first_turn_median
                .map(|m| format!(" / First-turn median `{} tok`", fmt_num(m)))
                .unwrap_or_default();
            md.push_str(&format!(
                "- **Measured Sessions**: **{:.1}%** cache hit ({} turns){ft_str}\n",
                data.cache_hit_rate,
                fmt_num(data.total_turns)
            ));
        }

        md.push_str("\n### Category Breakdown\n\n");
        md.push_str("| Category | Tokens | Share | Bar |\n");
        md.push_str("|---|---:|---:|---|\n");
        for (label, tok) in [
            ("Rules", seg.rules_tokens),
            ("Skills", seg.skills_tokens),
            ("Eager MCP", seg.eager_mcp_tokens),
            ("Lazy Catalog", seg.lazy_catalog_tokens),
            ("Other", seg.other_tokens),
        ] {
            if tok == 0 {
                continue;
            }
            let pct = (tok as f64 / total_seg) * 100.0;
            md.push_str(&format!(
                "| {label} | {} tok | {:.1}% | `{}` |\n",
                fmt_num(tok),
                pct,
                ascii_bar(pct, 16)
            ));
        }

        if !data.bottlenecks.is_empty() {
            md.push_str("\n### Top Bottlenecks\n\n");
            for b in &data.bottlenecks {
                md.push_str(&format!(
                    "{}. `[{}]` {} — **{} tok** ({:.1}%)\n",
                    b.rank,
                    b.tag,
                    b.label,
                    fmt_num(b.tokens),
                    b.pct
                ));
            }
        }
        md.push_str(&format!(
            "\n> {}  \n> Generated locally by MieruTok v{} ({})\n",
            h.cost_basis_note, CURRENT_VERSION, data.timestamp_utc
        ));
    }

    md
}

/// Generates the 1200x630 vector SVG for the shareable X-Ray Diagnosis Card.
pub fn render_diagnosis_card_svg(
    report: &CombinedReport,
    lang: Lang,
    home_dir: Option<&Path>,
    redact: bool,
) -> String {
    let data = build_card_data(report, lang, home_dir, redact);
    let h = &data.health;
    let seg = &h.segments;
    let is_ja = lang == Lang::Ja;

    let (grade_fg, grade_bg) = match h.grade {
        HealthGrade::S => ("#3fb950", "#123222"),
        HealthGrade::A => ("#38bdf8", "#102a3d"),
        HealthGrade::B | HealthGrade::C => ("#f0883e", "#352110"),
        HealthGrade::D => ("#f85149", "#381519"),
    };

    let font_stack = "Yu Gothic UI, Meiryo, Segoe UI, Noto Sans JP, sans-serif";
    let title = if is_ja {
        "MieruTok — AIエージェント固定費レントゲン診断"
    } else {
        "MieruTok — AI Agent Fixed-Cost X-Ray Card"
    };
    let privacy_badge = if data.redacted {
        if is_ja { "匿名化済 • LOCAL" } else { "REDACTED • LOCAL" }
    } else {
        "LOCAL ONLY"
    };

    let fixed_str = format!("~{} tok", fmt_num(h.total_fixed_tokens));
    let fixed_sub = if is_ja {
        format!("200k コンテキスト枠の {:.1}% を毎ターン消費", h.context_pct)
    } else {
        format!("{:.1}% of 200k context window every turn", h.context_pct)
    };

    let savable_str = if h.savable_tokens > 0 {
        format!("-{} tok (-{:.0}%)", fmt_num(h.savable_tokens), h.savable_pct)
    } else if is_ja {
        "削減余地なし".to_string()
    } else {
        "Already lean".to_string()
    };
    let savable_sub = if h.savable_tokens > 0 {
        if is_ja {
            format!(
                "月間削減目安 -${:.2} (約 -¥{})",
                h.cost.savable_monthly_usd,
                fmt_num(h.cost.savable_monthly_jpy.round() as u64)
            )
        } else {
            format!(
                "Est. savings -${:.2}/mo (~-¥{})",
                h.cost.savable_monthly_usd,
                fmt_num(h.cost.savable_monthly_jpy.round() as u64)
            )
        }
    } else if is_ja {
        "スリムな設定を維持中".to_string()
    } else {
        "Lean configuration maintained".to_string()
    };

    let monthly_str = format!(
        "${:.2} / ¥{}",
        h.cost.monthly_usd,
        fmt_num(h.cost.monthly_jpy.round() as u64)
    );
    let monthly_sub = if is_ja {
        format!("月間固定費 約 {} tok", fmt_compact_k(h.cost.monthly_tokens))
    } else {
        format!("~{} fixed tok/month", fmt_compact_k(h.cost.monthly_tokens))
    };

    let cache_str = if data.total_turns > 0 {
        format!("{:.1}%", data.cache_hit_rate)
    } else {
        "-".to_string()
    };
    let cache_sub = if let Some(med) = data.first_turn_median {
        if is_ja {
            format!("初回実測中央値 {} tok", fmt_compact_k(med))
        } else {
            format!("First-turn median {} tok", fmt_compact_k(med))
        }
    } else if is_ja {
        format!("重複 {} / 長文 {}", data.duplicate_count, data.long_desc_count)
    } else {
        format!("Dup {} / Long {}", data.duplicate_count, data.long_desc_count)
    };

    // Stacked bar geometry: x=44, y=286, w=1112, h=22
    let bar_x = 44.0_f64;
    let bar_y = 286.0_f64;
    let bar_w = 1112.0_f64;
    let bar_h = 22.0_f64;
    let seg_total = seg.total().max(1) as f64;
    let seg_defs: [(&str, u64, &str); 5] = [
        ("Rules", seg.rules_tokens, "#38bdf8"),
        (if is_ja { "スキル" } else { "Skills" }, seg.skills_tokens, "#a371f7"),
        ("Eager MCP", seg.eager_mcp_tokens, "#f0883e"),
        (if is_ja { "Lazy カタログ" } else { "Lazy Catalog" }, seg.lazy_catalog_tokens, "#3fb950"),
        (if is_ja { "その他" } else { "Other" }, seg.other_tokens, "#8b949e"),
    ];

    let mut seg_rects = String::new();
    let mut legend_items = String::new();
    let mut cur_x = bar_x;
    let mut leg_x = bar_x;
    for (label, tok, color) in seg_defs {
        if tok == 0 {
            continue;
        }
        let frac = tok as f64 / seg_total;
        let w = (frac * bar_w).max(4.0);
        let clamped_w = w.min((bar_x + bar_w - cur_x).max(0.0));
        if clamped_w > 0.0 {
            seg_rects.push_str(&format!(
                r#"<rect x="{cur_x:.1}" y="{bar_y:.1}" width="{clamped_w:.1}" height="{bar_h:.1}" fill="{color}"/>"#
            ));
            cur_x += clamped_w;
        }
        let pct = frac * 100.0;
        let leg_text = format!("{label}: {} tok ({pct:.0}%)", fmt_num(tok));
        legend_items.push_str(&format!(
            r##"<rect x="{leg_x:.1}" y="320" width="11" height="11" rx="2" fill="{color}"/>
<text x="{tx:.1}" y="330" fill="#c9d1d9" font-size="13" font-family="{font_stack}">{txt}</text>"##,
            tx = leg_x + 17.0,
            txt = xml_escape(&leg_text),
        ));
        leg_x += 220.0;
    }

    // Bottlenecks rows (y starts at 388, 36px per row, up to 5)
    let mut bn_rows = String::new();
    let max_bn = data
        .bottlenecks
        .first()
        .map(|b| b.tokens)
        .unwrap_or(1)
        .max(1) as f64;
    if data.bottlenecks.is_empty() {
        let empty_msg = if is_ja {
            "有効な固定費項目は検出されませんでした。"
        } else {
            "No active fixed-cost items detected."
        };
        bn_rows.push_str(&format!(
            r##"<text x="60" y="424" fill="#8b949e" font-size="15" font-family="{font_stack}">{msg}</text>"##,
            msg = xml_escape(empty_msg)
        ));
    } else {
        for (i, b) in data.bottlenecks.iter().enumerate() {
            let row_y = 388.0 + (i as f64 * 36.0);
            let mini_w = ((b.tokens as f64 / max_bn) * 210.0).max(8.0);
            let tag_color = match b.tag.as_str() {
                "RULE" => "#38bdf8",
                "SKILL" => "#a371f7",
                "MCP" => "#f0883e",
                _ => "#8b949e",
            };
            let tok_label = format!("{} tok ({:.1}%)", fmt_num(b.tokens), b.pct);
            bn_rows.push_str(&format!(
                r##"<rect x="44" y="{ry:.1}" width="1112" height="30" rx="6" fill="#1b2230"/>
<text x="58" y="{ty:.1}" fill="#8b949e" font-size="13" font-weight="700" font-family="{font_stack}">#{rank}</text>
<rect x="88" y="{by:.1}" width="64" height="20" rx="10" fill="#0d1117" stroke="{tag_color}" stroke-width="1"/>
<text x="120" y="{bty:.1}" text-anchor="middle" fill="{tag_color}" font-size="11" font-weight="700" font-family="{font_stack}">{tag}</text>
<text x="166" y="{ty:.1}" fill="#e6edf3" font-size="14" font-weight="600" font-family="{font_stack}">{lbl}</text>
<rect x="760" y="{my:.1}" width="210" height="8" rx="4" fill="#21262d"/>
<rect x="760" y="{my:.1}" width="{mini_w:.1}" height="8" rx="4" fill="{tag_color}"/>
<text x="1142" y="{ty:.1}" text-anchor="end" fill="#e6edf3" font-size="13" font-weight="700" font-family="{font_stack}">{tok_label}</text>"##,
                ry = row_y,
                ty = row_y + 20.0,
                by = row_y + 5.0,
                bty = row_y + 19.0,
                my = row_y + 11.0,
                rank = b.rank,
                tag = xml_escape(&b.tag),
                lbl = xml_escape(&truncate_chars(&b.label, if is_ja { 36 } else { 42 })),
                tok_label = xml_escape(&tok_label),
            ));
        }
    }

    let kpi1_lbl = if is_ja { "毎ターン確定固定費" } else { "Per-Turn Fixed Cost" };
    let kpi2_lbl = if is_ja { "今すぐ削れる推定余地" } else { "Est. Immediate Savings" };
    let kpi3_lbl = if is_ja { "月間固定費コスト目安" } else { "Est. Monthly Cost" };
    let kpi4_lbl = if is_ja { "キャッシュヒット率" } else { "Cache Hit Rate" };
    let breakdown_lbl = if is_ja {
        "固定費カテゴリ内訳 (100%)"
    } else {
        "Fixed-Cost Category Breakdown (100%)"
    };
    let bn_title = if is_ja {
        "上位ボトルネック TOP 5"
    } else {
        "Top 5 Fixed-Cost Bottlenecks"
    };
    let diag_line = truncate_chars(&h.diagnosis, if is_ja { 56 } else { 72 });
    let basis_line = truncate_chars(&h.cost_basis_note, if is_ja { 78 } else { 96 });
    let footer_right = format!("MieruTok v{} • {}", CURRENT_VERSION, data.timestamp_utc);

    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{CARD_WIDTH}" height="{CARD_HEIGHT}" viewBox="0 0 {CARD_WIDTH} {CARD_HEIGHT}">
  <defs>
    <clipPath id="bar-clip">
      <rect x="{bar_x:.1}" y="{bar_y:.1}" width="{bar_w:.1}" height="{bar_h:.1}" rx="11"/>
    </clipPath>
  </defs>
  <!-- Background -->
  <rect x="0" y="0" width="{CARD_WIDTH}" height="{CARD_HEIGHT}" fill="#0d1117"/>
  <rect x="18" y="18" width="1164" height="594" rx="18" fill="#161b22" stroke="#30363d" stroke-width="1.5"/>

  <!-- Top Header -->
  <circle cx="54" cy="56" r="8" fill="#38bdf8"/>
  <text x="72" y="63" fill="#e6edf3" font-size="22" font-weight="700" font-family="{font_stack}">{title}</text>
  <rect x="970" y="38" width="186" height="30" rx="15" fill="{priv_bg}" stroke="{priv_fg}" stroke-width="1.2"/>
  <text x="1063" y="58" text-anchor="middle" fill="{priv_fg}" font-size="12" font-weight="700" font-family="{font_stack}">{privacy_badge}</text>

  <!-- Grade Badge + Diagnosis -->
  <rect x="44" y="88" width="84" height="84" rx="14" fill="{grade_bg}" stroke="{grade_fg}" stroke-width="2"/>
  <text x="86" y="138" text-anchor="middle" fill="{grade_fg}" font-size="40" font-weight="800" font-family="{font_stack}">{grade}</text>
  <text x="86" y="160" text-anchor="middle" fill="{grade_fg}" font-size="13" font-weight="700" font-family="{font_stack}">{grade_label}</text>

  <text x="148" y="116" fill="#8b949e" font-size="13" font-weight="600" font-family="{font_stack}">{diag_hdr}</text>
  <text x="148" y="144" fill="#e6edf3" font-size="17" font-weight="600" font-family="{font_stack}">{diag_line}</text>
  <text x="148" y="168" fill="#8b949e" font-size="12" font-family="{font_stack}">{basis_line}</text>

  <!-- 4 KPI Cards -->
  <rect x="44" y="186" width="268" height="74" rx="10" fill="#1f2633" stroke="#30363d" stroke-width="1"/>
  <text x="60" y="207" fill="#8b949e" font-size="12" font-family="{font_stack}">{kpi1_lbl}</text>
  <text x="60" y="234" fill="#38bdf8" font-size="22" font-weight="700" font-family="{font_stack}">{fixed_str}</text>
  <text x="60" y="252" fill="#8b949e" font-size="11" font-family="{font_stack}">{fixed_sub}</text>

  <rect x="325" y="186" width="268" height="74" rx="10" fill="#12271e" stroke="#3fb950" stroke-width="1"/>
  <text x="341" y="207" fill="#8b949e" font-size="12" font-family="{font_stack}">{kpi2_lbl}</text>
  <text x="341" y="234" fill="#3fb950" font-size="21" font-weight="700" font-family="{font_stack}">{savable_str}</text>
  <text x="341" y="252" fill="#c9d1d9" font-size="11" font-family="{font_stack}">{savable_sub}</text>

  <rect x="606" y="186" width="268" height="74" rx="10" fill="#1f2633" stroke="#30363d" stroke-width="1"/>
  <text x="622" y="207" fill="#8b949e" font-size="12" font-family="{font_stack}">{kpi3_lbl}</text>
  <text x="622" y="234" fill="#e6edf3" font-size="22" font-weight="700" font-family="{font_stack}">{monthly_str}</text>
  <text x="622" y="252" fill="#8b949e" font-size="11" font-family="{font_stack}">{monthly_sub}</text>

  <rect x="887" y="186" width="269" height="74" rx="10" fill="#1f2633" stroke="#30363d" stroke-width="1"/>
  <text x="903" y="207" fill="#8b949e" font-size="12" font-family="{font_stack}">{kpi4_lbl}</text>
  <text x="903" y="234" fill="#3fb950" font-size="22" font-weight="700" font-family="{font_stack}">{cache_str}</text>
  <text x="903" y="252" fill="#8b949e" font-size="11" font-family="{font_stack}">{cache_sub}</text>

  <!-- Category Stacked Bar -->
  <text x="44" y="278" fill="#c9d1d9" font-size="13" font-weight="700" font-family="{font_stack}">{breakdown_lbl}</text>
  <rect x="{bar_x:.1}" y="{bar_y:.1}" width="{bar_w:.1}" height="{bar_h:.1}" rx="11" fill="#21262d"/>
  <g clip-path="url(#bar-clip)">{seg_rects}</g>
  {legend_items}

  <!-- Top Bottlenecks -->
  <text x="44" y="374" fill="#c9d1d9" font-size="14" font-weight="700" font-family="{font_stack}">{bn_title}</text>
  {bn_rows}

  <!-- Footer -->
  <line x1="44" y1="578" x2="1156" y2="578" stroke="#242b36" stroke-width="1"/>
  <text x="44" y="598" fill="#8b949e" font-size="12" font-family="{font_stack}">100% Local • Zero Telemetry • AI Coding Agent Token Diagnostics</text>
  <text x="1156" y="598" text-anchor="end" fill="#8b949e" font-size="12" font-family="{font_stack}">{footer_right}</text>
</svg>"##,
        title = xml_escape(title),
        priv_bg = if data.redacted { "#123222" } else { "#1f2633" },
        priv_fg = if data.redacted { "#3fb950" } else { "#8b949e" },
        privacy_badge = xml_escape(privacy_badge),
        grade = h.grade.as_str(),
        grade_label = xml_escape(h.grade.label(lang)),
        diag_hdr = if is_ja { "総合診断" } else { "DIAGNOSIS" },
        diag_line = xml_escape(&diag_line),
        basis_line = xml_escape(&basis_line),
        kpi1_lbl = xml_escape(kpi1_lbl),
        fixed_str = xml_escape(&fixed_str),
        fixed_sub = xml_escape(&fixed_sub),
        kpi2_lbl = xml_escape(kpi2_lbl),
        savable_str = xml_escape(&savable_str),
        savable_sub = xml_escape(&savable_sub),
        kpi3_lbl = xml_escape(kpi3_lbl),
        monthly_str = xml_escape(&monthly_str),
        monthly_sub = xml_escape(&monthly_sub),
        kpi4_lbl = xml_escape(kpi4_lbl),
        cache_str = xml_escape(&cache_str),
        cache_sub = xml_escape(&cache_sub),
        breakdown_lbl = xml_escape(breakdown_lbl),
        bn_title = xml_escape(bn_title),
        footer_right = xml_escape(&footer_right),
    )
}

/// Renders the shareable 1200x630 X-Ray Diagnosis Card to PNG bytes locally using `resvg` + `tiny-skia`.
pub fn render_diagnosis_card_png(
    report: &CombinedReport,
    lang: Lang,
    home_dir: Option<&Path>,
    redact: bool,
) -> Result<Vec<u8>, String> {
    let svg = render_diagnosis_card_svg(report, lang, home_dir, redact);
    let opt = usvg::Options {
        fontdb: shared_fontdb(),
        ..Default::default()
    };
    let tree = usvg::Tree::from_str(&svg, &opt)
        .map_err(|e| format!("Failed to parse diagnosis card SVG: {e}"))?;
    let size = tree.size().to_int_size();
    let mut pixmap = tiny_skia::Pixmap::new(size.width(), size.height())
        .ok_or_else(|| "Failed to allocate diagnosis card pixmap".to_string())?;
    resvg::render(&tree, tiny_skia::Transform::default(), &mut pixmap.as_mut());
    pixmap
        .encode_png()
        .map_err(|e| format!("Failed to encode diagnosis card PNG: {e}"))
}

fn ascii_bar(pct: f64, width: usize) -> String {
    let filled = ((pct / 100.0) * width as f64).round().clamp(0.0, width as f64) as usize;
    let empty = width.saturating_sub(filled);
    format!("{}{}", "#".repeat(filled), ".".repeat(empty))
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let count = s.chars().count();
    if count <= max_chars {
        s.to_string()
    } else {
        let head: String = s.chars().take(max_chars.saturating_sub(1)).collect();
        format!("{head}…")
    }
}

fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}
