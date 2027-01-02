use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentKind {
    Antigravity,
    Codex,
    ClaudeCode,
}

impl AgentKind {
    pub fn display_name(self) -> &'static str {
        match self {
            AgentKind::Antigravity => "Antigravity",
            AgentKind::Codex => "Codex",
            AgentKind::ClaudeCode => "Claude Code",
        }
    }
}

impl fmt::Display for AgentKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.display_name())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CostCategory {
    Rule,
    Skill,
    Plugin,
    Mcp,
}

impl CostCategory {
    pub fn label(self, lang: Lang) -> &'static str {
        match (self, lang) {
            (CostCategory::Rule, Lang::Ja) => "Rules",
            (CostCategory::Skill, Lang::Ja) => "スキル",
            (CostCategory::Plugin, Lang::Ja) => "プラグイン",
            (CostCategory::Mcp, Lang::Ja) => "MCP",
            (CostCategory::Rule, Lang::En) => "Rules",
            (CostCategory::Skill, Lang::En) => "Skill",
            (CostCategory::Plugin, Lang::En) => "Plugin",
            (CostCategory::Mcp, Lang::En) => "MCP",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lang {
    Ja,
    En,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum McpLoadMode {
    Eager,
    Lazy,
    Mixed,
}

impl McpLoadMode {
    pub fn label(self) -> &'static str {
        match self {
            McpLoadMode::Eager => "eager",
            McpLoadMode::Lazy => "lazy",
            McpLoadMode::Mixed => "mixed",
        }
    }
}

fn is_zero_usize(v: &usize) -> bool {
    *v == 0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FixedCostItem {
    pub agent: AgentKind,
    pub category: CostCategory,
    pub name: String,
    pub group: String,
    pub path: String,
    pub chars: u64,
    pub estimated_tokens: u64,
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mcp_mode: Option<McpLoadMode>,
    #[serde(default)]
    pub lazy_potential_chars: u64,
    #[serde(default)]
    pub lazy_potential_tokens: u64,
    #[serde(default)]
    pub is_duplicate: bool,
    #[serde(default)]
    pub is_long_description: bool,
    #[serde(default)]
    pub description_tokens: u64,
    #[serde(default, skip_serializing_if = "is_zero_usize")]
    pub eager_tool_count: usize,
    #[serde(default, skip_serializing_if = "is_zero_usize")]
    pub lazy_tool_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DuplicateSkillEntry {
    pub group: String,
    pub path: String,
    pub estimated_tokens: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DuplicateSkillGroup {
    pub agent: AgentKind,
    pub name: String,
    pub total_tokens: u64,
    pub wasted_tokens: u64,
    pub entries: Vec<DuplicateSkillEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LongDescriptionSkill {
    pub agent: AgentKind,
    pub name: String,
    pub group: String,
    pub path: String,
    pub description_tokens: u64,
    pub estimated_savable_tokens: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GroupCostSummary {
    pub name: String,
    pub count: usize,
    pub chars: u64,
    pub estimated_tokens: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditReport {
    pub total_chars: u64,
    pub total_estimated_tokens: u64,
    #[serde(default)]
    pub eager_mcp_tokens: u64,
    #[serde(default)]
    pub lazy_mcp_catalog_tokens: u64,
    #[serde(default)]
    pub total_lazy_potential_chars: u64,
    #[serde(default)]
    pub total_lazy_potential_tokens: u64,
    pub active_items: usize,
    pub disabled_items: usize,
    pub by_agent: Vec<GroupCostSummary>,
    pub by_category: Vec<GroupCostSummary>,
    pub by_plugin: Vec<GroupCostSummary>,
    pub items: Vec<FixedCostItem>,
    #[serde(default)]
    pub duplicate_skills: Vec<DuplicateSkillGroup>,
    #[serde(default)]
    pub long_description_skills: Vec<LongDescriptionSkill>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TokenTotals {
    pub turns: u64,
    pub uncached_input: u64,
    pub cache_read: u64,
    pub output: u64,
}

impl TokenTotals {
    pub fn total_input(&self) -> u64 {
        self.uncached_input.saturating_add(self.cache_read)
    }

    pub fn total_tokens(&self) -> u64 {
        self.total_input().saturating_add(self.output)
    }

    pub fn cache_hit_rate(&self) -> f64 {
        let total_in = self.total_input();
        if total_in == 0 {
            0.0
        } else {
            (self.cache_read as f64 / total_in as f64) * 100.0
        }
    }

    pub fn add_turn(&mut self, uncached: u64, cache_read: u64, output: u64) {
        self.turns += 1;
        self.uncached_input = self.uncached_input.saturating_add(uncached);
        self.cache_read = self.cache_read.saturating_add(cache_read);
        self.output = self.output.saturating_add(output);
    }

    pub fn merge(&mut self, other: &TokenTotals) {
        self.turns = self.turns.saturating_add(other.turns);
        self.uncached_input = self.uncached_input.saturating_add(other.uncached_input);
        self.cache_read = self.cache_read.saturating_add(other.cache_read);
        self.output = self.output.saturating_add(other.output);
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FirstTurnStats {
    pub count: usize,
    pub median: u64,
    pub avg: u64,
    pub min: u64,
    pub max: u64,
}

impl FirstTurnStats {
    pub fn from_samples(samples: &[u64]) -> Self {
        if samples.is_empty() {
            return Self::default();
        }
        let mut sorted = samples.to_vec();
        sorted.sort_unstable();
        let count = sorted.len();
        let min = sorted[0];
        let max = sorted[count - 1];
        let sum: u128 = sorted.iter().map(|&v| u128::from(v)).sum();
        let avg = ((sum + (count as u128 / 2)) / count as u128) as u64;
        let median = if count % 2 == 1 {
            sorted[count / 2]
        } else {
            let a = u128::from(sorted[count / 2 - 1]);
            let b = u128::from(sorted[count / 2]);
            ((a + b) / 2) as u64
        };
        Self {
            count,
            median,
            avg,
            min,
            max,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DailyStats {
    pub date: String,
    pub totals: TokenTotals,
    pub cache_hit_rate: f64,
    pub cache_expiry_count: u64,
    #[serde(default)]
    pub first_turn_stats: FirstTurnStats,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelStats {
    pub agent: AgentKind,
    pub model: String,
    pub totals: TokenTotals,
    pub cache_hit_rate: f64,
    #[serde(default)]
    pub first_turn_stats: FirstTurnStats,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolStats {
    pub name: String,
    pub calls: u64,
    pub total_output_chars: u64,
    pub max_output_chars: u64,
    pub avg_output_chars: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CacheExpiryEvent {
    pub agent: AgentKind,
    pub session_id: String,
    pub model: String,
    pub timestamp: DateTime<Utc>,
    pub idle_seconds: i64,
    pub recharged_tokens: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionSummary {
    pub agent: AgentKind,
    pub session_id: String,
    pub path: String,
    pub started_at: Option<DateTime<Utc>>,
    pub ended_at: Option<DateTime<Utc>>,
    pub primary_model: String,
    pub totals: TokenTotals,
    pub cache_hit_rate: f64,
    pub cache_expiry_count: u64,
    pub recharged_tokens: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_turn_input_tokens: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfileReport {
    pub days: u32,
    pub sessions_scanned: usize,
    pub sessions_in_window: usize,
    pub totals: TokenTotals,
    pub cache_hit_rate: f64,
    #[serde(default)]
    pub first_turn_stats: FirstTurnStats,
    pub by_agent: Vec<ModelStats>,
    pub by_model: Vec<ModelStats>,
    pub by_day: Vec<DailyStats>,
    pub by_tool: Vec<ToolStats>,
    pub cache_expiries: Vec<CacheExpiryEvent>,
    pub total_recharged_tokens: u64,
    pub worst_sessions: Vec<SessionSummary>,
    #[serde(default)]
    pub recent_sessions: Vec<SessionSummary>,
    pub used_skills: BTreeSet<String>,
    pub parse_warnings: u64,
    pub elapsed_ms: u64,
}

impl ProfileReport {
    /// Creates an empty placeholder `ProfileReport` used during Stage 1 of the
    /// 2-stage streaming scan before background session profiling finishes.
    pub fn empty(days: u32) -> Self {
        Self {
            days,
            sessions_scanned: 0,
            sessions_in_window: 0,
            totals: TokenTotals::default(),
            cache_hit_rate: 0.0,
            first_turn_stats: FirstTurnStats::default(),
            by_agent: Vec::new(),
            by_model: Vec::new(),
            by_day: Vec::new(),
            by_tool: Vec::new(),
            cache_expiries: Vec::new(),
            total_recharged_tokens: 0,
            worst_sessions: Vec::new(),
            recent_sessions: Vec::new(),
            used_skills: BTreeSet::new(),
            parse_warnings: 0,
            elapsed_ms: 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    High,
    Medium,
    Low,
}

impl Severity {
    pub fn label(self, lang: Lang) -> &'static str {
        match (self, lang) {
            (Severity::High, Lang::Ja) => "高",
            (Severity::Medium, Lang::Ja) => "中",
            (Severity::Low, Lang::Ja) => "低",
            (Severity::High, Lang::En) => "HIGH",
            (Severity::Medium, Lang::En) => "MED",
            (Severity::Low, Lang::En) => "LOW",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Prescription {
    pub id: String,
    pub severity: Severity,
    pub category: String,
    pub title: String,
    pub detail: String,
    pub estimated_impact_tokens: u64,
    pub action: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggested_preset: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filter_query: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cli_command: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CombinedReport {
    pub generated_at: DateTime<Utc>,
    pub days: u32,
    pub redacted: bool,
    pub audit: AuditReport,
    pub profile: ProfileReport,
    pub prescriptions: Vec<Prescription>,
    pub total_elapsed_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Snapshot {
    pub label: String,
    pub created_at: DateTime<Utc>,
    pub days: u32,
    pub redacted: bool,
    pub audit: AuditReport,
    pub profile: ProfileReport,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MetricDelta {
    pub before: i64,
    pub after: i64,
    pub delta: i64,
    pub delta_pct: f64,
}

impl MetricDelta {
    pub fn from_u64(before: u64, after: u64) -> Self {
        let b = before as i64;
        let a = after as i64;
        let delta = a - b;
        let delta_pct = if before == 0 {
            if after == 0 { 0.0 } else { 100.0 }
        } else {
            (delta as f64 / before as f64) * 100.0
        };
        Self {
            before: b,
            after: a,
            delta,
            delta_pct,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CategoryDelta {
    pub name: String,
    pub before_tokens: u64,
    pub after_tokens: u64,
    pub delta_tokens: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FirstTurnCompare {
    pub before: FirstTurnStats,
    pub after: FirstTurnStats,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub median_delta: Option<MetricDelta>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avg_delta: Option<MetricDelta>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_delta: Option<MetricDelta>,
}

impl FirstTurnCompare {
    pub fn from_stats(before: FirstTurnStats, after: FirstTurnStats) -> Self {
        if before.count > 0 && after.count > 0 {
            let median_delta = Some(MetricDelta::from_u64(before.median, after.median));
            let avg_delta = Some(MetricDelta::from_u64(before.avg, after.avg));
            let min_delta = Some(MetricDelta::from_u64(before.min, after.min));
            Self {
                before,
                after,
                median_delta,
                avg_delta,
                min_delta,
            }
        } else {
            Self {
                before,
                after,
                median_delta: None,
                avg_delta: None,
                min_delta: None,
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompareReport {
    pub before_label: String,
    pub after_label: String,
    pub before_at: DateTime<Utc>,
    pub after_at: DateTime<Utc>,
    pub fixed_tokens: MetricDelta,
    pub lazy_potential_tokens: MetricDelta,
    pub uncached_input: MetricDelta,
    pub cache_read: MetricDelta,
    pub output_tokens: MetricDelta,
    pub cache_hit_rate_before: f64,
    pub cache_hit_rate_after: f64,
    pub cache_hit_rate_delta_pts: f64,
    pub cache_expiry_count: MetricDelta,
    pub recharged_tokens: MetricDelta,
    #[serde(default)]
    pub first_turn: FirstTurnCompare,
    pub by_category: Vec<CategoryDelta>,
    pub changed_items: Vec<CategoryDelta>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PresetChange {
    pub kind: String,
    pub name: String,
    pub before_enabled: bool,
    pub after_enabled: bool,
    pub estimated_fixed_delta: i64,
    pub estimated_lazy_delta: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PresetPlan {
    pub preset_name: String,
    pub description: String,
    pub changes: Vec<PresetChange>,
    pub estimated_fixed_delta: i64,
    pub estimated_lazy_delta: i64,
    pub current_fixed_tokens: u64,
    pub projected_fixed_tokens: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PresetApplyResult {
    pub preset_name: String,
    pub dry_run: bool,
    pub applied_changes: usize,
    pub backup_name: Option<String>,
    pub initial_backup_created: bool,
    pub plan: PresetPlan,
}
