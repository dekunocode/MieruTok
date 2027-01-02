use crate::core::health::{HealthSummary, evaluate_health};
use crate::core::models::{
    AgentKind, AuditReport, CostCategory, DuplicateSkillEntry, DuplicateSkillGroup,
    GroupCostSummary, Lang, LongDescriptionSkill, McpLoadMode, ProfileReport,
};
use crate::core::preset::PresetsFile;
use std::collections::{BTreeMap, HashMap, HashSet};

/// Streaming scan lifecycle phase for 2-stage startup / rescan loading.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ScanPhase {
    #[default]
    Idle,
    /// Stage 1: scanning fast local configs (Rules / Skills / Plugins / MCP).
    ScanningAudit,
    /// Stage 2: Audit is already live; profiling session logs asynchronously.
    ScanningProfile { scanned: usize, total: usize },
    /// Both Audit and Profile have completed.
    Complete,
}

impl ScanPhase {
    pub fn is_scanning(self) -> bool {
        matches!(self, Self::ScanningAudit | Self::ScanningProfile { .. })
    }

    pub fn is_profiling(self) -> bool {
        matches!(self, Self::ScanningProfile { .. })
    }

    pub fn transition_start(self) -> Self {
        Self::ScanningAudit
    }

    pub fn transition_audit_ready(self) -> Self {
        Self::ScanningProfile {
            scanned: 0,
            total: 0,
        }
    }

    pub fn transition_profile_progress(self, scanned: usize, total: usize) -> Self {
        match self {
            Self::ScanningProfile { .. } | Self::ScanningAudit => {
                Self::ScanningProfile { scanned, total }
            }
            other => other,
        }
    }

    pub fn transition_complete(self) -> Self {
        Self::Complete
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SimToggleKind {
    Plugin,
    Mcp,
    Skill,
    Rule,
}

impl SimToggleKind {
    pub fn label(self, lang: Lang) -> &'static str {
        match (self, lang) {
            (Self::Plugin, Lang::Ja) => "プラグイン",
            (Self::Mcp, Lang::Ja) => "MCP",
            (Self::Skill, Lang::Ja) => "スキル",
            (Self::Rule, Lang::Ja) => "ルール",
            (Self::Plugin, Lang::En) => "Plugin",
            (Self::Mcp, Lang::En) => "MCP",
            (Self::Skill, Lang::En) => "Skill",
            (Self::Rule, Lang::En) => "Rule",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SimFilter {
    #[default]
    All,
    Plugins,
    Mcps,
    Issues,
    Modified,
}

/// A single toggleable unit inside the Interactive Diet Simulator.
#[derive(Debug, Clone)]
pub struct SimEntry {
    pub key: String,
    pub kind: SimToggleKind,
    pub agent: AgentKind,
    pub name: String,
    pub group: String,
    pub path: Option<String>,
    pub item_count: usize,
    pub current_enabled: bool,
    pub simulated_enabled: bool,
    pub fixed_tokens: u64,
    pub lazy_potential_tokens: u64,
    pub mcp_mode: Option<McpLoadMode>,
    pub is_duplicate: bool,
    pub is_long_description: bool,
    /// `true` when this toggle maps directly to Antigravity `config.json` / `mcp_config.json`
    /// and can be saved as a preset or applied with automatic backup + 1-click Undo.
    pub applicable: bool,
    /// Indices into `AuditReport::items` controlled by this toggle (mutually disjoint).
    pub item_indices: Vec<usize>,
}

impl SimEntry {
    pub fn is_modified(&self) -> bool {
        self.current_enabled != self.simulated_enabled
    }

    /// Net change in fixed tokens caused by this toggle relative to current state.
    pub fn fixed_delta(&self) -> i64 {
        match (self.current_enabled, self.simulated_enabled) {
            (true, false) => -(self.fixed_tokens as i64),
            (false, true) => self.fixed_tokens as i64,
            _ => 0,
        }
    }

    pub fn lazy_delta(&self) -> i64 {
        match (self.current_enabled, self.simulated_enabled) {
            (true, false) => -(self.lazy_potential_tokens as i64),
            (false, true) => self.lazy_potential_tokens as i64,
            _ => 0,
        }
    }
}

/// Interactive Diet Simulator state built from an `AuditReport`.
#[derive(Debug, Clone, Default)]
pub struct DietSimulatorState {
    pub entries: Vec<SimEntry>,
}

impl DietSimulatorState {
    /// Builds toggleable entries from `audit.items`, grouping Antigravity plugins cleanly
    /// without double-counting plugin-owned MCP servers or skills.
    pub fn from_audit(audit: &AuditReport) -> Self {
        let mut plugin_buckets: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        let mut entries = Vec::new();

        for (idx, item) in audit.items.iter().enumerate() {
            if item.agent == AgentKind::Antigravity
                && let Some(pname) = item.group.strip_prefix("plugin:")
            {
                plugin_buckets
                    .entry(pname.to_string())
                    .or_default()
                    .push(idx);
                continue;
            }

            let (kind, applicable) = match item.category {
                CostCategory::Mcp => (
                    SimToggleKind::Mcp,
                    item.agent == AgentKind::Antigravity && !item.group.starts_with("plugin:"),
                ),
                CostCategory::Skill => (SimToggleKind::Skill, false),
                CostCategory::Rule => (SimToggleKind::Rule, false),
                CostCategory::Plugin => (SimToggleKind::Plugin, false),
            };

            let key = if applicable && kind == SimToggleKind::Mcp {
                format!("mcp:{}", item.name)
            } else {
                format!(
                    "item:{}:{:?}:{}:{}",
                    item.agent.display_name(),
                    item.category,
                    item.name,
                    item.path
                )
            };

            entries.push(SimEntry {
                key,
                kind,
                agent: item.agent,
                name: item.name.clone(),
                group: item.group.clone(),
                path: Some(item.path.clone()),
                item_count: 1,
                current_enabled: item.enabled,
                simulated_enabled: item.enabled,
                fixed_tokens: item.estimated_tokens,
                lazy_potential_tokens: item.lazy_potential_tokens,
                mcp_mode: item.mcp_mode,
                is_duplicate: item.is_duplicate,
                is_long_description: item.is_long_description,
                applicable,
                item_indices: vec![idx],
            });
        }

        for (pname, indices) in plugin_buckets {
            let mut fixed_tokens = 0u64;
            let mut lazy_potential_tokens = 0u64;
            let mut any_enabled = false;
            let mut any_dup = false;
            let mut any_long = false;
            let mut first_path: Option<String> = None;

            for &idx in &indices {
                let it = &audit.items[idx];
                fixed_tokens = fixed_tokens.saturating_add(it.estimated_tokens);
                lazy_potential_tokens =
                    lazy_potential_tokens.saturating_add(it.lazy_potential_tokens);
                if it.enabled {
                    any_enabled = true;
                }
                if it.is_duplicate {
                    any_dup = true;
                }
                if it.is_long_description {
                    any_long = true;
                }
                if first_path.is_none() {
                    first_path = Some(it.path.clone());
                }
            }

            entries.push(SimEntry {
                key: format!("plugin:{pname}"),
                kind: SimToggleKind::Plugin,
                agent: AgentKind::Antigravity,
                name: pname.clone(),
                group: format!("plugin:{pname}"),
                path: first_path,
                item_count: indices.len(),
                current_enabled: any_enabled,
                simulated_enabled: any_enabled,
                fixed_tokens,
                lazy_potential_tokens,
                mcp_mode: None,
                is_duplicate: any_dup,
                is_long_description: any_long,
                applicable: true,
                item_indices: indices,
            });
        }

        // Sort: applicable (plugins/MCPs) and highest fixed-cost impact first
        entries.sort_by(|a, b| {
            b.applicable
                .cmp(&a.applicable)
                .then_with(|| b.fixed_tokens.cmp(&a.fixed_tokens))
                .then_with(|| b.lazy_potential_tokens.cmp(&a.lazy_potential_tokens))
                .then_with(|| a.name.cmp(&b.name))
        });

        Self { entries }
    }

    /// Rebuilds from a freshly scanned `AuditReport` while preserving any user overrides
    /// whose keys still exist (useful when Stage 2 profile finishes or display projection updates).
    pub fn rebuild_preserving_overrides(&self, audit: &AuditReport) -> Self {
        let overrides: HashMap<&str, bool> = self
            .entries
            .iter()
            .filter(|e| e.is_modified())
            .map(|e| (e.key.as_str(), e.simulated_enabled))
            .collect();
        let mut next = Self::from_audit(audit);
        for entry in &mut next.entries {
            if let Some(&sim_val) = overrides.get(entry.key.as_str()) {
                entry.simulated_enabled = sim_val;
            }
        }
        next
    }

    pub fn toggle(&mut self, key: &str) -> bool {
        if let Some(entry) = self.entries.iter_mut().find(|e| e.key == key) {
            entry.simulated_enabled = !entry.simulated_enabled;
            return true;
        }
        false
    }

    pub fn reset(&mut self) {
        for entry in &mut self.entries {
            entry.simulated_enabled = entry.current_enabled;
        }
    }

    /// Applies a named preset from `PresetsFile` into the hypothetical toggle state
    /// without touching any files on disk.
    pub fn apply_preset_hypothetically(&mut self, presets: &PresetsFile, preset_name: &str) -> bool {
        let Some(def) = presets.presets.get(preset_name) else {
            return false;
        };
        let target_plugins: HashSet<&str> = def.plugins.iter().map(String::as_str).collect();
        let target_mcps: HashSet<&str> = def.mcps.iter().map(String::as_str).collect();

        for entry in &mut self.entries {
            if !entry.applicable {
                continue;
            }
            match entry.kind {
                SimToggleKind::Plugin => {
                    entry.simulated_enabled =
                        def.enable_all || target_plugins.contains(entry.name.as_str());
                }
                SimToggleKind::Mcp => {
                    entry.simulated_enabled =
                        def.enable_all || target_mcps.contains(entry.name.as_str());
                }
                _ => {}
            }
        }
        true
    }

    /// Hypothetically turns OFF duplicate skills (keeping the smallest copy per group)
    /// and long-description skills so users can preview issue cleanup savings.
    pub fn disable_issues_hypothetically(&mut self) {
        let mut seen_dup_names: HashSet<(AgentKind, String)> = HashSet::new();
        // Sort indices so smallest copy of each duplicate skill is kept ON
        let mut skill_indices: Vec<usize> = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| {
                e.kind == SimToggleKind::Skill && (e.is_duplicate || e.is_long_description)
            })
            .map(|(i, _)| i)
            .collect();
        skill_indices.sort_by_key(|&i| self.entries[i].fixed_tokens);

        for idx in skill_indices {
            let entry = &mut self.entries[idx];
            if entry.is_duplicate {
                let norm = entry.name.trim().to_ascii_lowercase();
                if seen_dup_names.insert((entry.agent, norm)) {
                    // Keep the lightest copy enabled
                    continue;
                }
                entry.simulated_enabled = false;
            } else if entry.is_long_description {
                entry.simulated_enabled = false;
            }
        }
    }

    pub fn modified_count(&self) -> usize {
        self.entries.iter().filter(|e| e.is_modified()).count()
    }

    pub fn applicable_modified_count(&self) -> usize {
        self.entries
            .iter()
            .filter(|e| e.applicable && e.is_modified())
            .count()
    }

    pub fn what_if_only_modified_count(&self) -> usize {
        self.entries
            .iter()
            .filter(|e| !e.applicable && e.is_modified())
            .count()
    }

    /// Extracts the enabled Antigravity `(plugins, mcps)` lists from the current simulated state
    /// for saving as a custom preset or applying via `apply_custom_selection`.
    pub fn selected_plugins_and_mcps(&self) -> (Vec<String>, Vec<String>) {
        let mut plugins = Vec::new();
        let mut mcps = Vec::new();
        for entry in &self.entries {
            if !entry.applicable || !entry.simulated_enabled {
                continue;
            }
            match entry.kind {
                SimToggleKind::Plugin => plugins.push(entry.name.clone()),
                SimToggleKind::Mcp => mcps.push(entry.name.clone()),
                _ => {}
            }
        }
        plugins.sort();
        plugins.dedup();
        mcps.sort();
        mcps.dedup();
        (plugins, mcps)
    }
}

/// Real-time Before / After metrics computed by the Interactive Diet Simulator.
#[derive(Debug, Clone)]
pub struct SimulationMetrics {
    pub current_health: HealthSummary,
    pub simulated_health: HealthSummary,
    pub current_fixed_tokens: u64,
    pub simulated_fixed_tokens: u64,
    /// Negative means savings (`simulated - current`).
    pub delta_fixed_tokens: i64,
    /// Positive tokens saved (`current - simulated`, clamped at 0).
    pub saved_tokens: u64,
    /// Percentage reduction relative to `current_fixed_tokens` (`0.0..=100.0`, negative if increased).
    pub delta_pct: f64,
    pub current_lazy_tokens: u64,
    pub simulated_lazy_tokens: u64,
    pub delta_lazy_tokens: i64,
    pub monthly_usd_delta: f64,
    pub monthly_jpy_delta: f64,
    pub modified_count: usize,
    pub applicable_modified_count: usize,
    pub what_if_only_modified_count: usize,
}

/// Produces a simulated `AuditReport` reflecting all hypothetical toggles in `sim`.
pub fn simulate_audit(base_audit: &AuditReport, sim: &DietSimulatorState) -> AuditReport {
    let mut items = base_audit.items.clone();
    for entry in &sim.entries {
        for &idx in &entry.item_indices {
            if let Some(item) = items.get_mut(idx) {
                item.enabled = entry.simulated_enabled;
            }
        }
    }

    // Recompute duplicate skills among simulated enabled skills
    for item in &mut items {
        item.is_duplicate = false;
    }
    let mut by_skill_key: BTreeMap<(AgentKind, String), Vec<usize>> = BTreeMap::new();
    for (idx, item) in items.iter().enumerate() {
        if item.enabled && item.category == CostCategory::Skill {
            let norm = item.name.trim().to_ascii_lowercase();
            if !norm.is_empty() {
                by_skill_key.entry((item.agent, norm)).or_default().push(idx);
            }
        }
    }
    let mut duplicate_skills = Vec::new();
    for ((agent, _), indices) in by_skill_key {
        let distinct_paths: HashSet<&str> =
            indices.iter().map(|&i| items[i].path.as_str()).collect();
        if distinct_paths.len() < 2 {
            continue;
        }
        let display_name = items[indices[0]].name.clone();
        let mut total_tokens = 0u64;
        let mut min_tokens = u64::MAX;
        let mut entries = Vec::with_capacity(indices.len());
        for &idx in &indices {
            items[idx].is_duplicate = true;
            let tok = items[idx].estimated_tokens;
            total_tokens = total_tokens.saturating_add(tok);
            min_tokens = min_tokens.min(tok);
            entries.push(DuplicateSkillEntry {
                group: items[idx].group.clone(),
                path: items[idx].path.clone(),
                estimated_tokens: tok,
            });
        }
        duplicate_skills.push(DuplicateSkillGroup {
            agent,
            name: display_name,
            total_tokens,
            wasted_tokens: total_tokens.saturating_sub(min_tokens),
            entries,
        });
    }

    let long_description_skills: Vec<LongDescriptionSkill> = items
        .iter()
        .filter(|i| i.enabled && i.category == CostCategory::Skill && i.is_long_description)
        .map(|i| LongDescriptionSkill {
            agent: i.agent,
            name: i.name.clone(),
            group: i.group.clone(),
            path: i.path.clone(),
            description_tokens: i.description_tokens,
            estimated_savable_tokens: (i.description_tokens as f64 * 0.70).round() as u64,
        })
        .collect();

    let mut total_chars = 0u64;
    let mut total_estimated_tokens = 0u64;
    let mut eager_mcp_tokens = 0u64;
    let mut lazy_mcp_catalog_tokens = 0u64;
    let mut total_lazy_potential_chars = 0u64;
    let mut total_lazy_potential_tokens = 0u64;
    let mut active_items = 0usize;
    let mut disabled_items = 0usize;
    let mut agent_map: BTreeMap<String, (usize, u64, u64)> = BTreeMap::new();
    let mut cat_map: BTreeMap<String, (usize, u64, u64)> = BTreeMap::new();
    let mut plugin_map: BTreeMap<String, (usize, u64, u64)> = BTreeMap::new();

    for item in &items {
        if !item.enabled {
            disabled_items += 1;
            continue;
        }
        active_items += 1;
        total_chars = total_chars.saturating_add(item.chars);
        total_estimated_tokens = total_estimated_tokens.saturating_add(item.estimated_tokens);
        total_lazy_potential_chars =
            total_lazy_potential_chars.saturating_add(item.lazy_potential_chars);
        total_lazy_potential_tokens =
            total_lazy_potential_tokens.saturating_add(item.lazy_potential_tokens);

        if item.category == CostCategory::Mcp {
            match item.mcp_mode {
                Some(McpLoadMode::Lazy) => {
                    lazy_mcp_catalog_tokens =
                        lazy_mcp_catalog_tokens.saturating_add(item.estimated_tokens);
                }
                Some(McpLoadMode::Eager) | Some(McpLoadMode::Mixed) | None => {
                    eager_mcp_tokens = eager_mcp_tokens.saturating_add(item.estimated_tokens);
                }
            }
        }

        let a = agent_map
            .entry(item.agent.display_name().to_string())
            .or_default();
        a.0 += 1;
        a.1 += item.chars;
        a.2 += item.estimated_tokens;

        let cat_key = match (item.category, item.mcp_mode) {
            (CostCategory::Mcp, Some(McpLoadMode::Lazy)) => "Mcp (Lazy Catalog)".to_string(),
            (CostCategory::Mcp, Some(McpLoadMode::Eager)) => "Mcp (Eager)".to_string(),
            (CostCategory::Mcp, Some(McpLoadMode::Mixed)) => "Mcp (Mixed)".to_string(),
            _ => format!("{:?}", item.category),
        };
        let c = cat_map.entry(cat_key).or_default();
        c.0 += 1;
        c.1 += item.chars;
        c.2 += item.estimated_tokens;

        if let Some(plugin_name) = item.group.strip_prefix("plugin:") {
            let p = plugin_map.entry(plugin_name.to_string()).or_default();
            p.0 += 1;
            p.1 += item.chars;
            p.2 += item.estimated_tokens;
        }
    }

    let to_sorted = |m: BTreeMap<String, (usize, u64, u64)>| -> Vec<GroupCostSummary> {
        let mut v: Vec<GroupCostSummary> = m
            .into_iter()
            .map(|(name, (count, chars, estimated_tokens))| GroupCostSummary {
                name,
                count,
                chars,
                estimated_tokens,
            })
            .collect();
        v.sort_by_key(|g| std::cmp::Reverse(g.estimated_tokens));
        v
    };

    AuditReport {
        total_chars,
        total_estimated_tokens,
        eager_mcp_tokens,
        lazy_mcp_catalog_tokens,
        total_lazy_potential_chars,
        total_lazy_potential_tokens,
        active_items,
        disabled_items,
        by_agent: to_sorted(agent_map),
        by_category: to_sorted(cat_map),
        by_plugin: to_sorted(plugin_map),
        items,
        duplicate_skills,
        long_description_skills,
        warnings: base_audit.warnings.clone(),
    }
}

/// Evaluates real-time Before/After health grades, token savings, and monthly cost delta.
pub fn evaluate_simulation(
    base_audit: &AuditReport,
    profile: &ProfileReport,
    sim: &DietSimulatorState,
    lang: Lang,
) -> SimulationMetrics {
    let current_health = evaluate_health(base_audit, profile, lang);
    let sim_audit = simulate_audit(base_audit, sim);
    let simulated_health = evaluate_health(&sim_audit, profile, lang);

    let current_fixed_tokens = base_audit.total_estimated_tokens;
    let simulated_fixed_tokens = sim_audit.total_estimated_tokens;
    let delta_fixed_tokens = simulated_fixed_tokens as i64 - current_fixed_tokens as i64;
    let saved_tokens = current_fixed_tokens.saturating_sub(simulated_fixed_tokens);
    let delta_pct = if current_fixed_tokens == 0 {
        0.0
    } else {
        (delta_fixed_tokens as f64 / current_fixed_tokens as f64) * 100.0
    };

    let current_lazy_tokens = base_audit.total_lazy_potential_tokens;
    let simulated_lazy_tokens = sim_audit.total_lazy_potential_tokens;
    let delta_lazy_tokens = simulated_lazy_tokens as i64 - current_lazy_tokens as i64;

    let monthly_usd_delta =
        simulated_health.cost.monthly_usd - current_health.cost.monthly_usd;
    let monthly_jpy_delta =
        simulated_health.cost.monthly_jpy - current_health.cost.monthly_jpy;

    SimulationMetrics {
        current_health,
        simulated_health,
        current_fixed_tokens,
        simulated_fixed_tokens,
        delta_fixed_tokens,
        saved_tokens,
        delta_pct,
        current_lazy_tokens,
        simulated_lazy_tokens,
        delta_lazy_tokens,
        monthly_usd_delta,
        monthly_jpy_delta,
        modified_count: sim.modified_count(),
        applicable_modified_count: sim.applicable_modified_count(),
        what_if_only_modified_count: sim.what_if_only_modified_count(),
    }
}
