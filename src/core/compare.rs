use crate::core::models::{
    CategoryDelta, CombinedReport, CompareReport, FirstTurnCompare, FirstTurnStats, Lang,
    MetricDelta, Snapshot,
};
use chrono::{DateTime, Utc};
use std::collections::{BTreeMap, BTreeSet};

/// Sentinel key used by the GUI to identify the unsaved live scan state in Compare pickers.
pub const LIVE_AFTER_KEY: &str = "__MIERUTOK_LIVE__";

/// Converts a live (unsaved) `CombinedReport` into an in-memory `Snapshot` for Before/After comparison.
pub fn snapshot_from_live_report(report: &CombinedReport, lang: Lang) -> Snapshot {
    let label = match lang {
        Lang::Ja => "現在 (Live)".to_string(),
        Lang::En => "Current (Live)".to_string(),
    };
    Snapshot {
        label,
        created_at: report.generated_at,
        days: report.days,
        redacted: report.redacted,
        audit: report.audit.clone(),
        profile: report.profile.clone(),
    }
}

/// Compares a saved `before` snapshot directly against the current unsaved live scan report.
/// First-turn measured sessions are partitioned at `before.created_at` (`<= before` vs `> before`).
pub fn compare_snapshot_with_live(
    before: &Snapshot,
    live: &CombinedReport,
    sessions: &[(DateTime<Utc>, u64)],
    lang: Lang,
) -> CompareReport {
    let after_snap = snapshot_from_live_report(live, lang);
    let before_samples: Vec<u64> = sessions
        .iter()
        .filter(|(ts, _)| *ts <= before.created_at)
        .map(|(_, tok)| *tok)
        .collect();
    let after_samples: Vec<u64> = sessions
        .iter()
        .filter(|(ts, _)| *ts > before.created_at)
        .map(|(_, tok)| *tok)
        .collect();
    let first_turn = FirstTurnCompare::from_stats(
        FirstTurnStats::from_samples(&before_samples),
        FirstTurnStats::from_samples(&after_samples),
    );
    compare_snapshots_internal(before, &after_snap, first_turn)
}

pub fn compare_snapshots(before: &Snapshot, after: &Snapshot) -> CompareReport {
    let first_turn = FirstTurnCompare::from_stats(
        before.profile.first_turn_stats.clone(),
        after.profile.first_turn_stats.clone(),
    );
    compare_snapshots_internal(before, after, first_turn)
}

/// Compares two snapshots and additionally measures actual first-turn (cold-start) `input_tokens`
/// across local sessions whose `started_at <= before.created_at` vs `started_at >= after.created_at`.
pub fn compare_snapshots_with_sessions(
    before: &Snapshot,
    after: &Snapshot,
    sessions: &[(DateTime<Utc>, u64)],
) -> CompareReport {
    let before_samples: Vec<u64> = sessions
        .iter()
        .filter(|(ts, _)| *ts <= before.created_at)
        .map(|(_, tok)| *tok)
        .collect();
    let after_samples: Vec<u64> = sessions
        .iter()
        .filter(|(ts, _)| *ts >= after.created_at)
        .map(|(_, tok)| *tok)
        .collect();
    let first_turn = FirstTurnCompare::from_stats(
        FirstTurnStats::from_samples(&before_samples),
        FirstTurnStats::from_samples(&after_samples),
    );
    compare_snapshots_internal(before, after, first_turn)
}

fn compare_snapshots_internal(
    before: &Snapshot,
    after: &Snapshot,
    first_turn: FirstTurnCompare,
) -> CompareReport {
    let fixed_tokens = MetricDelta::from_u64(
        before.audit.total_estimated_tokens,
        after.audit.total_estimated_tokens,
    );
    let lazy_potential_tokens = MetricDelta::from_u64(
        before.audit.total_lazy_potential_tokens,
        after.audit.total_lazy_potential_tokens,
    );
    let uncached_input = MetricDelta::from_u64(
        before.profile.totals.uncached_input,
        after.profile.totals.uncached_input,
    );
    let cache_read = MetricDelta::from_u64(
        before.profile.totals.cache_read,
        after.profile.totals.cache_read,
    );
    let output_tokens = MetricDelta::from_u64(
        before.profile.totals.output,
        after.profile.totals.output,
    );
    let cache_expiry_count = MetricDelta::from_u64(
        before.profile.cache_expiries.len() as u64,
        after.profile.cache_expiries.len() as u64,
    );
    let recharged_tokens = MetricDelta::from_u64(
        before.profile.total_recharged_tokens,
        after.profile.total_recharged_tokens,
    );

    let cache_hit_rate_before = before.profile.cache_hit_rate;
    let cache_hit_rate_after = after.profile.cache_hit_rate;
    let cache_hit_rate_delta_pts = cache_hit_rate_after - cache_hit_rate_before;

    // Category breakdown delta
    let mut b_cats: BTreeMap<String, u64> = BTreeMap::new();
    for g in &before.audit.by_category {
        b_cats.insert(g.name.clone(), g.estimated_tokens);
    }
    let mut a_cats: BTreeMap<String, u64> = BTreeMap::new();
    for g in &after.audit.by_category {
        a_cats.insert(g.name.clone(), g.estimated_tokens);
    }
    let all_cats: BTreeSet<String> = b_cats.keys().chain(a_cats.keys()).cloned().collect();
    let mut by_category: Vec<CategoryDelta> = all_cats
        .into_iter()
        .map(|name| {
            let bt = *b_cats.get(&name).unwrap_or(&0);
            let at = *a_cats.get(&name).unwrap_or(&0);
            CategoryDelta {
                name,
                before_tokens: bt,
                after_tokens: at,
                delta_tokens: at as i64 - bt as i64,
            }
        })
        .collect();
    by_category.sort_by_key(|c| std::cmp::Reverse(c.delta_tokens.unsigned_abs()));

    // Per-item fixed-cost deltas (active items only)
    let mut b_items: BTreeMap<String, u64> = BTreeMap::new();
    for item in before.audit.items.iter().filter(|i| i.enabled) {
        let key = format!("[{}:{}] {}", item.agent, item.group, item.name);
        *b_items.entry(key).or_default() += item.estimated_tokens;
    }
    let mut a_items: BTreeMap<String, u64> = BTreeMap::new();
    for item in after.audit.items.iter().filter(|i| i.enabled) {
        let key = format!("[{}:{}] {}", item.agent, item.group, item.name);
        *a_items.entry(key).or_default() += item.estimated_tokens;
    }
    let all_items: BTreeSet<String> = b_items.keys().chain(a_items.keys()).cloned().collect();
    let mut changed_items: Vec<CategoryDelta> = all_items
        .into_iter()
        .filter_map(|name| {
            let bt = *b_items.get(&name).unwrap_or(&0);
            let at = *a_items.get(&name).unwrap_or(&0);
            if bt == at {
                None
            } else {
                Some(CategoryDelta {
                    name,
                    before_tokens: bt,
                    after_tokens: at,
                    delta_tokens: at as i64 - bt as i64,
                })
            }
        })
        .collect();
    changed_items.sort_by_key(|c| std::cmp::Reverse(c.delta_tokens.unsigned_abs()));
    changed_items.truncate(20);

    CompareReport {
        before_label: before.label.clone(),
        after_label: after.label.clone(),
        before_at: before.created_at,
        after_at: after.created_at,
        fixed_tokens,
        lazy_potential_tokens,
        uncached_input,
        cache_read,
        output_tokens,
        cache_hit_rate_before,
        cache_hit_rate_after,
        cache_hit_rate_delta_pts,
        cache_expiry_count,
        recharged_tokens,
        first_turn,
        by_category,
        changed_items,
    }
}
