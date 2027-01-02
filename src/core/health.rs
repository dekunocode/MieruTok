use crate::core::models::{AuditReport, CostCategory, Lang, McpLoadMode, ProfileReport};
use crate::core::prescribe::fmt_num;
use std::collections::HashSet;

/// Reference context window size used for proportional occupancy display (200k tokens).
pub const DEFAULT_CONTEXT_WINDOW_TOKENS: u64 = 200_000;
/// Assumed daily turns for monthly fixed-cost projection.
pub const MONTHLY_TURNS_PER_DAY: u64 = 50;
/// Assumed days per month for monthly fixed-cost projection.
pub const MONTHLY_DAYS: u64 = 30;
/// Local reference pricing: uncached input USD per 1M tokens.
pub const UNCACHED_USD_PER_1M: f64 = 3.00;
/// Local reference pricing: cached input read USD per 1M tokens (10% of base).
pub const CACHE_READ_USD_PER_1M: f64 = 0.30;
/// Local reference FX rate (JPY per USD) for offline cost indication.
pub const JPY_PER_USD: f64 = 150.0;
/// Default assumed prompt-cache hit rate when too few session turns are observed.
pub const DEFAULT_ASSUMED_CACHE_HIT_RATE: f64 = 80.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HealthGrade {
    S,
    A,
    B,
    C,
    D,
}

impl HealthGrade {
    pub fn as_str(self) -> &'static str {
        match self {
            HealthGrade::S => "S",
            HealthGrade::A => "A",
            HealthGrade::B => "B",
            HealthGrade::C => "C",
            HealthGrade::D => "D",
        }
    }

    pub fn label(self, lang: Lang) -> &'static str {
        match (self, lang) {
            (HealthGrade::S, Lang::Ja) => "超軽量",
            (HealthGrade::A, Lang::Ja) => "良好",
            (HealthGrade::B, Lang::Ja) => "やや重め",
            (HealthGrade::C, Lang::Ja) => "要ダイエット",
            (HealthGrade::D, Lang::Ja) => "過負荷",
            (HealthGrade::S, Lang::En) => "Featherweight",
            (HealthGrade::A, Lang::En) => "Healthy",
            (HealthGrade::B, Lang::En) => "Moderate",
            (HealthGrade::C, Lang::En) => "Heavy",
            (HealthGrade::D, Lang::En) => "Overloaded",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FixedCostSegments {
    pub rules_tokens: u64,
    pub skills_tokens: u64,
    pub eager_mcp_tokens: u64,
    pub lazy_catalog_tokens: u64,
    pub other_tokens: u64,
}

impl FixedCostSegments {
    pub fn total(&self) -> u64 {
        self.rules_tokens
            .saturating_add(self.skills_tokens)
            .saturating_add(self.eager_mcp_tokens)
            .saturating_add(self.lazy_catalog_tokens)
            .saturating_add(self.other_tokens)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct MonthlyCostEstimate {
    pub monthly_tokens: u64,
    pub monthly_usd: f64,
    pub monthly_jpy: f64,
    pub savable_monthly_usd: f64,
    pub savable_monthly_jpy: f64,
    pub effective_cache_hit_rate: f64,
    pub used_observed_hit_rate: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HealthSummary {
    pub context_window_tokens: u64,
    pub total_fixed_tokens: u64,
    pub context_pct: f64,
    pub grade: HealthGrade,
    pub diagnosis: String,
    pub segments: FixedCostSegments,
    pub savable_tokens: u64,
    pub savable_pct: f64,
    pub cost: MonthlyCostEstimate,
    pub cost_basis_note: String,
}

/// Evaluates fixed-cost X-Ray health grade, category breakdown, immediate savable headroom,
/// and offline monthly cost estimate with explicit localized basis text.
pub fn evaluate_health(
    audit: &AuditReport,
    profile: &ProfileReport,
    lang: Lang,
) -> HealthSummary {
    let mut segments = FixedCostSegments::default();
    for item in audit.items.iter().filter(|i| i.enabled) {
        match item.category {
            CostCategory::Rule => {
                segments.rules_tokens = segments.rules_tokens.saturating_add(item.estimated_tokens);
            }
            CostCategory::Skill => {
                segments.skills_tokens = segments.skills_tokens.saturating_add(item.estimated_tokens);
            }
            CostCategory::Mcp => match item.mcp_mode {
                Some(McpLoadMode::Lazy) => {
                    segments.lazy_catalog_tokens =
                        segments.lazy_catalog_tokens.saturating_add(item.estimated_tokens);
                }
                Some(McpLoadMode::Eager) | Some(McpLoadMode::Mixed) | None => {
                    segments.eager_mcp_tokens =
                        segments.eager_mcp_tokens.saturating_add(item.estimated_tokens);
                }
            },
            CostCategory::Plugin => {
                segments.other_tokens = segments.other_tokens.saturating_add(item.estimated_tokens);
            }
        }
    }

    let total_fixed = audit.total_estimated_tokens;
    let context_pct = (total_fixed as f64 / DEFAULT_CONTEXT_WINDOW_TOKENS as f64) * 100.0;

    let grade = match total_fixed {
        0..=3_000 => HealthGrade::S,
        3_001..=7_000 => HealthGrade::A,
        7_001..=14_000 => HealthGrade::B,
        14_001..=25_000 => HealthGrade::C,
        _ => HealthGrade::D,
    };

    let savable_tokens = estimate_savable_tokens(audit, profile).min(total_fixed);
    let savable_pct = if total_fixed == 0 {
        0.0
    } else {
        (savable_tokens as f64 / total_fixed as f64) * 100.0
    };

    let used_observed_hit_rate = profile.totals.turns >= 5 && profile.totals.total_input() > 0;
    let effective_hit_rate = if used_observed_hit_rate {
        profile.cache_hit_rate.clamp(0.0, 100.0)
    } else {
        DEFAULT_ASSUMED_CACHE_HIT_RATE
    };
    let hit_ratio = effective_hit_rate / 100.0;
    let blended_usd_per_1m =
        (1.0 - hit_ratio) * UNCACHED_USD_PER_1M + hit_ratio * CACHE_READ_USD_PER_1M;

    let monthly_turns = MONTHLY_TURNS_PER_DAY * MONTHLY_DAYS;
    let monthly_tokens = total_fixed.saturating_mul(monthly_turns);
    let monthly_usd = (monthly_tokens as f64 / 1_000_000.0) * blended_usd_per_1m;
    let monthly_jpy = monthly_usd * JPY_PER_USD;

    let savable_monthly_tokens = savable_tokens.saturating_mul(monthly_turns);
    let savable_monthly_usd = (savable_monthly_tokens as f64 / 1_000_000.0) * blended_usd_per_1m;
    let savable_monthly_jpy = savable_monthly_usd * JPY_PER_USD;

    let diagnosis = build_diagnosis(
        grade,
        context_pct,
        &segments,
        audit,
        savable_tokens,
        lang,
    );

    let cost_basis_note = match lang {
        Lang::Ja => {
            let hit_src = if used_observed_hit_rate {
                format!("実測キャッシュ率 {:.0}%", effective_hit_rate)
            } else {
                format!("キャッシュ率 {:.0}%想定", effective_hit_rate)
            };
            format!(
                "算出前提: {}ターン/日×{}日 ({}ターン/月) • 入力 ${:.0}/1M / キャッシュ ${:.2}/1M ({}) • 1$={:.0}円",
                MONTHLY_TURNS_PER_DAY,
                MONTHLY_DAYS,
                fmt_num(monthly_turns),
                UNCACHED_USD_PER_1M,
                CACHE_READ_USD_PER_1M,
                hit_src,
                JPY_PER_USD
            )
        }
        Lang::En => {
            let hit_src = if used_observed_hit_rate {
                format!("{:.0}% observed cache hit", effective_hit_rate)
            } else {
                format!("{:.0}% assumed cache hit", effective_hit_rate)
            };
            format!(
                "Basis: {} turns/day × {}d ({}/mo) • ${:.0}/1M uncached, ${:.2}/1M cached ({}) • ¥{:.0}/$",
                MONTHLY_TURNS_PER_DAY,
                MONTHLY_DAYS,
                fmt_num(monthly_turns),
                UNCACHED_USD_PER_1M,
                CACHE_READ_USD_PER_1M,
                hit_src,
                JPY_PER_USD
            )
        }
    };

    HealthSummary {
        context_window_tokens: DEFAULT_CONTEXT_WINDOW_TOKENS,
        total_fixed_tokens: total_fixed,
        context_pct,
        grade,
        diagnosis,
        segments,
        savable_tokens,
        savable_pct,
        cost: MonthlyCostEstimate {
            monthly_tokens,
            monthly_usd,
            monthly_jpy,
            savable_monthly_usd,
            savable_monthly_jpy,
            effective_cache_hit_rate: effective_hit_rate,
            used_observed_hit_rate,
        },
        cost_basis_note,
    }
}

/// Estimates immediate per-turn token reduction headroom without double-counting items.
fn estimate_savable_tokens(audit: &AuditReport, profile: &ProfileReport) -> u64 {
    let mut savable = 0u64;
    let has_usage_logs = profile.totals.turns > 0;

    // Track skills that are fully counted as unused so duplicate/long-desc doesn't double-count them.
    let mut fully_counted_unused_paths: HashSet<&str> = HashSet::new();

    for item in audit.items.iter().filter(|i| i.enabled) {
        match item.category {
            CostCategory::Rule => {
                if item.estimated_tokens >= 800 {
                    // Conservative 35% trim by moving conditional procedures to on-demand skills
                    savable = savable.saturating_add((item.estimated_tokens * 35) / 100);
                }
            }
            CostCategory::Mcp => {
                if item.mcp_mode != Some(McpLoadMode::Lazy) && item.estimated_tokens >= 1_000 {
                    // Converting heavy eager MCP to lazy leaves ~10% catalog overhead
                    savable = savable.saturating_add((item.estimated_tokens * 90) / 100);
                }
            }
            CostCategory::Skill => {
                let is_unused = if has_usage_logs {
                    let key_lower = item.name.to_ascii_lowercase();
                    let dir_key = item
                        .path
                        .rsplit('/')
                        .nth(1)
                        .map(|s| s.to_ascii_lowercase())
                        .unwrap_or_default();
                    !profile.used_skills.contains(&key_lower)
                        && (dir_key.is_empty() || !profile.used_skills.contains(&dir_key))
                } else {
                    false
                };

                if is_unused {
                    savable = savable.saturating_add(item.estimated_tokens);
                    fully_counted_unused_paths.insert(item.path.as_str());
                } else if item.is_long_description {
                    let trim = (item.description_tokens as f64 * 0.70).round() as u64;
                    savable = savable.saturating_add(trim.min(item.estimated_tokens));
                }
            }
            CostCategory::Plugin => {}
        }
    }

    // Add duplicate skill waste for groups not already fully counted as unused
    for dup in &audit.duplicate_skills {
        let unused_copies = dup
            .entries
            .iter()
            .filter(|e| fully_counted_unused_paths.contains(e.path.as_str()))
            .count();
        if unused_copies == 0 {
            savable = savable.saturating_add(dup.wasted_tokens);
        }
    }

    savable
}

fn build_diagnosis(
    grade: HealthGrade,
    context_pct: f64,
    segments: &FixedCostSegments,
    audit: &AuditReport,
    savable_tokens: u64,
    lang: Lang,
) -> String {
    let top_driver = [
        (segments.rules_tokens, if lang == Lang::Ja { "常駐 Rules" } else { "Rules" }),
        (segments.skills_tokens, if lang == Lang::Ja { "スキル一覧" } else { "Skills" }),
        (segments.eager_mcp_tokens, "Eager MCP"),
        (
            segments.lazy_catalog_tokens,
            if lang == Lang::Ja { "Lazy カタログ" } else { "Lazy Catalog" },
        ),
    ]
    .into_iter()
    .max_by_key(|(tok, _)| *tok);

    let issue_count = audit.duplicate_skills.len() + audit.long_description_skills.len();

    match lang {
        Lang::Ja => match grade {
            HealthGrade::S => format!(
                "200k 枠の {:.1}% と非常に軽快です。このスリムな構成を維持しましょう。",
                context_pct
            ),
            HealthGrade::A => {
                if savable_tokens >= 500 {
                    format!(
                        "200k 枠の {:.1}% で良好です。さらに約 {} tok/ターンの軽量化余地があります。",
                        context_pct,
                        fmt_num(savable_tokens)
                    )
                } else {
                    format!("200k 枠の {:.1}% でバランスの良い状態です。", context_pct)
                }
            }
            HealthGrade::B | HealthGrade::C | HealthGrade::D => {
                let driver_str = match top_driver {
                    Some((tok, name)) if tok > 0 => format!("最大要因は {} ({} tok)", name, fmt_num(tok)),
                    _ => "固定費の整理が有効です".to_string(),
                };
                if issue_count > 0 {
                    format!(
                        "200k 枠の {:.1}% を常時消費。{}・重複/長文スキル {} 件の見直しが効きます。",
                        context_pct, driver_str, issue_count
                    )
                } else {
                    format!(
                        "200k 枠の {:.1}% を常時消費。{}。下の処方箋から軽量化できます。",
                        context_pct, driver_str
                    )
                }
            }
        },
        Lang::En => match grade {
            HealthGrade::S => format!(
                "Only {:.1}% of a 200k context window — lean and fast.",
                context_pct
            ),
            HealthGrade::A => {
                if savable_tokens >= 500 {
                    format!(
                        "Healthy at {:.1}% of 200k window, with ~{} tok/turn optional headroom.",
                        context_pct,
                        fmt_num(savable_tokens)
                    )
                } else {
                    format!("Well-balanced at {:.1}% of a 200k window.", context_pct)
                }
            }
            HealthGrade::B | HealthGrade::C | HealthGrade::D => {
                let driver_str = match top_driver {
                    Some((tok, name)) if tok > 0 => format!("top driver: {} ({} tok)", name, fmt_num(tok)),
                    _ => "trimming overhead recommended".to_string(),
                };
                if issue_count > 0 {
                    format!(
                        "Using {:.1}% of 200k every turn ({}; {} dup/long skill issues).",
                        context_pct, driver_str, issue_count
                    )
                } else {
                    format!(
                        "Using {:.1}% of 200k every turn ({}). Use prescriptions below to trim.",
                        context_pct, driver_str
                    )
                }
            }
        },
    }
}
