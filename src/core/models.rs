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
    pub active_items: usize,
    pub disabled_items: usize,
    pub by_agent: Vec<GroupCostSummary>,
    pub by_category: Vec<GroupCostSummary>,
    pub by_plugin: Vec<GroupCostSummary>,
    pub items: Vec<FixedCostItem>,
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DailyStats {
    pub date: String,
    pub totals: TokenTotals,
    pub cache_hit_rate: f64,
    pub cache_expiry_count: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelStats {
    pub agent: AgentKind,
    pub model: String,
    pub totals: TokenTotals,
    pub cache_hit_rate: f64,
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
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfileReport {
    pub days: u32,
    pub sessions_scanned: usize,
    pub sessions_in_window: usize,
    pub totals: TokenTotals,
    pub cache_hit_rate: f64,
    pub by_agent: Vec<ModelStats>,
    pub by_model: Vec<ModelStats>,
    pub by_day: Vec<DailyStats>,
    pub by_tool: Vec<ToolStats>,
    pub cache_expiries: Vec<CacheExpiryEvent>,
    pub total_recharged_tokens: u64,
    pub worst_sessions: Vec<SessionSummary>,
    pub used_skills: BTreeSet<String>,
    pub parse_warnings: u64,
    pub elapsed_ms: u64,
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
