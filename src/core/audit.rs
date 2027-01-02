use crate::core::models::{
    AgentKind, AuditReport, CostCategory, DuplicateSkillEntry, DuplicateSkillGroup, FixedCostItem,
    GroupCostSummary, LongDescriptionSkill, McpLoadMode,
};
use crate::core::preset::resolve_mcp_stash_read_path;
use crate::core::redact::{redact_path, redact_text};
use crate::core::tokenizer::estimate_chars_and_tokens;
use crate::core::ScanConfig;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

/// Threshold (estimated tokens) above which a skill's frontmatter description triggers a warning.
pub const LONG_SKILL_DESC_THRESHOLD_TOKENS: u64 = 120;

#[derive(Debug, Default)]
struct McpServerConfigInfo {
    disabled: bool,
    server_eager: bool,
    eager_tools: HashSet<String>,
}

pub fn run_audit(config: &ScanConfig) -> AuditReport {
    let mut items = Vec::new();
    let mut warnings = Vec::new();

    scan_antigravity(config, &mut items, &mut warnings);
    scan_codex(config, &mut items, &mut warnings);
    scan_claude_code(config, &mut items, &mut warnings);

    items.sort_by(|a, b| {
        b.estimated_tokens
            .cmp(&a.estimated_tokens)
            .then_with(|| b.lazy_potential_tokens.cmp(&a.lazy_potential_tokens))
            .then_with(|| a.name.cmp(&b.name))
    });

    // Detect duplicate active skills registered from multiple sources for the same agent
    let duplicate_skills = detect_duplicate_skills(&mut items);

    // Collect active skills whose frontmatter description exceeds the token threshold
    let mut long_description_skills: Vec<LongDescriptionSkill> = items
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
    long_description_skills.sort_by(|a, b| {
        b.description_tokens
            .cmp(&a.description_tokens)
            .then_with(|| a.name.cmp(&b.name))
    });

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
        total_chars += item.chars;
        total_estimated_tokens += item.estimated_tokens;
        total_lazy_potential_chars += item.lazy_potential_chars;
        total_lazy_potential_tokens += item.lazy_potential_tokens;

        if item.category == CostCategory::Mcp {
            match item.mcp_mode {
                Some(McpLoadMode::Lazy) => lazy_mcp_catalog_tokens += item.estimated_tokens,
                Some(McpLoadMode::Eager) | Some(McpLoadMode::Mixed) | None => {
                    eager_mcp_tokens += item.estimated_tokens;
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

    let to_sorted_vec = |m: BTreeMap<String, (usize, u64, u64)>| -> Vec<GroupCostSummary> {
        let mut v: Vec<GroupCostSummary> = m
            .into_iter()
            .map(|(name, (count, chars, estimated_tokens))| GroupCostSummary {
                name,
                count,
                chars,
                estimated_tokens,
            })
            .collect();
        v.sort_by_key(|item| std::cmp::Reverse(item.estimated_tokens));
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
        by_agent: to_sorted_vec(agent_map),
        by_category: to_sorted_vec(cat_map),
        by_plugin: to_sorted_vec(plugin_map),
        items,
        duplicate_skills,
        long_description_skills,
        warnings,
    }
}

fn detect_duplicate_skills(items: &mut [FixedCostItem]) -> Vec<DuplicateSkillGroup> {
    let mut by_key: BTreeMap<(AgentKind, String), Vec<usize>> = BTreeMap::new();
    for (idx, item) in items.iter().enumerate() {
        if item.enabled && item.category == CostCategory::Skill {
            let norm_name = item.name.trim().to_ascii_lowercase();
            if !norm_name.is_empty() {
                by_key.entry((item.agent, norm_name)).or_default().push(idx);
            }
        }
    }

    let mut groups = Vec::new();
    for ((agent, _), indices) in by_key {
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
        let wasted_tokens = total_tokens.saturating_sub(min_tokens);
        groups.push(DuplicateSkillGroup {
            agent,
            name: display_name,
            total_tokens,
            wasted_tokens,
            entries,
        });
    }
    groups.sort_by(|a, b| {
        b.wasted_tokens
            .cmp(&a.wasted_tokens)
            .then_with(|| a.name.cmp(&b.name))
    });
    groups
}

fn scan_antigravity(
    config: &ScanConfig,
    items: &mut Vec<FixedCostItem>,
    warnings: &mut Vec<String>,
) {
    let home = config.home_dir.as_deref();

    if let Some(gemini_dir) = &config.gemini_dir {
        let gemini_md = gemini_dir.join("GEMINI.md");
        if gemini_md.is_file() {
            push_full_file_item(
                AgentKind::Antigravity,
                CostCategory::Rule,
                "GEMINI.md".to_string(),
                "global".to_string(),
                &gemini_md,
                true,
                home,
                config.redact,
                items,
                warnings,
            );
        }

        let cfg_dir = gemini_dir.join("config");
        let plugin_enabled_map = parse_antigravity_plugin_states(&cfg_dir.join("config.json"));
        let mut plugin_mcp_servers: HashMap<String, String> = HashMap::new();
        let mut disabled_plugin_mcp_servers: HashMap<String, String> = HashMap::new();

        if cfg_dir.is_dir() {
            scan_rules_dir(
                AgentKind::Antigravity,
                &cfg_dir.join("rules"),
                "config/rules",
                true,
                home,
                config.redact,
                items,
                warnings,
            );

            scan_skills_dir(
                AgentKind::Antigravity,
                &cfg_dir.join("skills"),
                "config/skills",
                true,
                home,
                config.redact,
                items,
                warnings,
            );

            let plugins_dir = cfg_dir.join("plugins");
            if plugins_dir.is_dir()
                && let Ok(entries) = fs::read_dir(&plugins_dir)
            {
                for entry in entries.flatten() {
                    let ppath = entry.path();
                    if !ppath.is_dir() {
                        continue;
                    }
                    let plugin_name = entry.file_name().to_string_lossy().to_string();
                    let enabled = *plugin_enabled_map.get(&plugin_name).unwrap_or(&true);
                    let group = format!("plugin:{plugin_name}");

                    if enabled {
                        collect_plugin_mcp_servers(&plugin_name, &ppath, &mut plugin_mcp_servers);
                    } else {
                        collect_plugin_mcp_servers(
                            &plugin_name,
                            &ppath,
                            &mut disabled_plugin_mcp_servers,
                        );
                    }

                    scan_rules_dir(
                        AgentKind::Antigravity,
                        &ppath.join("rules"),
                        &group,
                        enabled,
                        home,
                        config.redact,
                        items,
                        warnings,
                    );
                    scan_skills_dir(
                        AgentKind::Antigravity,
                        &ppath.join("skills"),
                        &group,
                        enabled,
                        home,
                        config.redact,
                        items,
                        warnings,
                    );
                }
            }
        }

        // Parse mcp_config.json to know which servers are configured & which tools are Eager vs Lazy
        let mcp_cfg_path = cfg_dir.join("mcp_config.json");
        let mcp_cfg_map = parse_antigravity_mcp_config(&mcp_cfg_path);

        // Parse MieruTok mcp-stash.json (with legacy fallback) so stashed MCP servers are excluded even if Orca session cache lingers
        let stashed_mcp_servers = config
            .state_dir
            .as_deref()
            .map(|sd| parse_stashed_mcp_servers(&resolve_mcp_stash_read_path(sd)))
            .unwrap_or_default();

        // Latest Orca session mcp/ provides materialized tool schemas (not authoritative for enabledness)
        let latest_orca_mcp = config
            .orca_sessions_dir
            .as_deref()
            .and_then(find_latest_orca_mcp_dir);

        let mut seen_mcp = HashSet::new();
        let agy_mcp = gemini_dir.join("antigravity").join("mcp");

        // Authoritative sources for active MCP servers are mcp_config.json, enabled plugins, and mcp-stash.json
        let has_authoritative_config = mcp_cfg_path.is_file()
            || !plugin_mcp_servers.is_empty()
            || !disabled_plugin_mcp_servers.is_empty()
            || !stashed_mcp_servers.is_empty();

        if let Some(orca_mcp_dir) = &latest_orca_mcp {
            scan_antigravity_mcp_dir(
                orca_mcp_dir,
                &mcp_cfg_map,
                &plugin_enabled_map,
                &plugin_mcp_servers,
                &disabled_plugin_mcp_servers,
                &stashed_mcp_servers,
                has_authoritative_config,
                &mut seen_mcp,
                home,
                config.redact,
                items,
                warnings,
            );
        }
        if agy_mcp.is_dir() {
            scan_antigravity_mcp_dir(
                &agy_mcp,
                &mcp_cfg_map,
                &plugin_enabled_map,
                &plugin_mcp_servers,
                &disabled_plugin_mcp_servers,
                &stashed_mcp_servers,
                has_authoritative_config,
                &mut seen_mcp,
                home,
                config.redact,
                items,
                warnings,
            );
        }

        // If any server in mcp_config.json wasn't materialized as a schema directory yet, include its config entry
        if mcp_cfg_path.is_file() {
            for (name, info) in &mcp_cfg_map {
                if seen_mcp.contains(name) {
                    continue;
                }
                let (chars, tokens) = estimate_chars_and_tokens(name);
                let mode = if info.server_eager || !info.eager_tools.is_empty() {
                    McpLoadMode::Eager
                } else {
                    McpLoadMode::Lazy
                };
                items.push(FixedCostItem {
                    agent: AgentKind::Antigravity,
                    category: CostCategory::Mcp,
                    name: name.clone(),
                    group: "mcp".to_string(),
                    path: redact_path(&mcp_cfg_path, home, config.redact),
                    chars,
                    estimated_tokens: tokens,
                    enabled: !info.disabled,
                    mcp_mode: Some(mode),
                    lazy_potential_chars: 0,
                    lazy_potential_tokens: 0,
                    is_duplicate: false,
                    is_long_description: false,
                    description_tokens: 0,
                    eager_tool_count: 0,
                    lazy_tool_count: 0,
                });
            }
        }
    }

    if let Some(agents_dir) = &config.agents_dir
        && agents_dir.is_dir()
    {
        scan_skills_dir(
            AgentKind::Antigravity,
            &agents_dir.join("skills"),
            "agents/skills",
            true,
            home,
            config.redact,
            items,
            warnings,
        );
    }
}

fn collect_plugin_mcp_servers(
    plugin_name: &str,
    plugin_dir: &Path,
    out: &mut HashMap<String, String>,
) {
    for fname in ["mcp_config.json", "mcp.json", ".mcp.json"] {
        let p = plugin_dir.join(fname);
        let Ok(content) = fs::read_to_string(&p) else {
            continue;
        };
        let Ok(val) = serde_json::from_str::<Value>(&content) else {
            continue;
        };
        if let Some(servers) = val.get("mcpServers").and_then(Value::as_object) {
            for server_name in servers.keys() {
                out.insert(format!("{plugin_name}_{server_name}"), plugin_name.to_string());
                out.insert(server_name.clone(), plugin_name.to_string());
            }
        }
    }
}

fn parse_stashed_mcp_servers(path: &Path) -> HashSet<String> {
    let mut set = HashSet::new();
    let Ok(content) = fs::read_to_string(path) else {
        return set;
    };
    let Ok(val) = serde_json::from_str::<Value>(&content) else {
        return set;
    };
    if let Some(servers) = val.get("mcpServers").and_then(Value::as_object) {
        for name in servers.keys() {
            set.insert(name.clone());
        }
    }
    set
}

fn parse_antigravity_mcp_config(path: &Path) -> HashMap<String, McpServerConfigInfo> {
    let mut map = HashMap::new();
    let Ok(content) = fs::read_to_string(path) else {
        return map;
    };
    let Ok(val) = serde_json::from_str::<Value>(&content) else {
        return map;
    };
    let Some(servers) = val.get("mcpServers").and_then(Value::as_object) else {
        return map;
    };
    for (name, cfg) in servers {
        let disabled = cfg
            .get("disabled")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let server_eager = cfg.get("eager").and_then(Value::as_bool).unwrap_or(false);
        let mut eager_tools = HashSet::new();
        if let Some(tools) = cfg.get("tools").and_then(Value::as_object) {
            for (tname, tcfg) in tools {
                if tcfg.get("eager").and_then(Value::as_bool).unwrap_or(false) {
                    eager_tools.insert(tname.clone());
                }
            }
        }
        map.insert(
            name.clone(),
            McpServerConfigInfo {
                disabled,
                server_eager,
                eager_tools,
            },
        );
    }
    map
}

#[allow(clippy::too_many_arguments)]
fn scan_antigravity_mcp_dir(
    mcp_dir: &Path,
    mcp_cfg_map: &HashMap<String, McpServerConfigInfo>,
    plugin_enabled_map: &HashMap<String, bool>,
    plugin_mcp_servers: &HashMap<String, String>,
    disabled_plugin_mcp_servers: &HashMap<String, String>,
    stashed_mcp_servers: &HashSet<String>,
    has_authoritative_config: bool,
    seen: &mut HashSet<String>,
    home: Option<&Path>,
    redact: bool,
    items: &mut Vec<FixedCostItem>,
    warnings: &mut Vec<String>,
) {
    let Ok(entries) = fs::read_dir(mcp_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let server_dir = entry.path();
        if !server_dir.is_dir() {
            continue;
        }
        let server_name = entry.file_name().to_string_lossy().to_string();
        if !seen.insert(server_name.clone()) {
            continue;
        }

        // Determine whether this MCP server is active or a stashed/stale cached directory
        let cfg_info = mcp_cfg_map.get(&server_name);
        let in_mcp_cfg = cfg_info.is_some();
        let in_plugin = plugin_mcp_servers.contains_key(&server_name);
        let in_disabled_plugin = disabled_plugin_mcp_servers.contains_key(&server_name);
        let is_stashed = stashed_mcp_servers.contains(&server_name) && !in_mcp_cfg;
        let explicitly_disabled_plugin = plugin_enabled_map.get(&server_name) == Some(&false);

        let enabled = if is_stashed || explicitly_disabled_plugin || in_disabled_plugin {
            false
        } else if let Some(info) = cfg_info {
            !info.disabled
        } else if has_authoritative_config {
            in_plugin
        } else {
            true
        };

        let mut eager_chars = 0u64;
        let mut eager_tokens = 0u64;
        let mut lazy_pot_chars = 0u64;
        let mut lazy_pot_tokens = 0u64;
        let mut lazy_catalog_buf = String::new();
        let mut eager_tool_count = 0usize;
        let mut lazy_tool_count = 0usize;
        let mut file_count = 0usize;

        for fentry in WalkDir::new(&server_dir).max_depth(2).into_iter().flatten() {
            let fpath = fentry.path();
            if !fpath.is_file() {
                continue;
            }
            let ext = fpath.extension().and_then(|e| e.to_str()).unwrap_or("");
            let ext_lower = ext.to_ascii_lowercase();
            if !matches!(ext_lower.as_str(), "json" | "md") {
                continue;
            }
            let stem = fpath
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_string();

            match fs::read_to_string(fpath) {
                Ok(text) => {
                    file_count += 1;
                    let (c, t) = estimate_chars_and_tokens(&text);
                    if ext_lower == "md" {
                        // instructions.md is a lazy pointer in <mcp_servers> unless explicitly read
                        lazy_pot_chars += c;
                        lazy_pot_tokens += t;
                        lazy_catalog_buf.push_str("Instructions: instructions.md\n");
                    } else {
                        let is_eager = if let Some(info) = cfg_info {
                            info.server_eager || info.eager_tools.contains(&stem)
                        } else if !in_mcp_cfg && !has_authoritative_config {
                            // Standalone mock dir without mcp_config.json defaults to Eager
                            true
                        } else {
                            // Plugin / Orca MCP without explicit eager:true defaults to Lazy in Antigravity
                            false
                        };

                        if is_eager {
                            eager_chars += c;
                            eager_tokens += t;
                            eager_tool_count += 1;
                        } else {
                            lazy_pot_chars += c;
                            lazy_pot_tokens += t;
                            lazy_catalog_buf.push_str(&stem);
                            lazy_catalog_buf.push('\n');
                            lazy_tool_count += 1;
                        }
                    }
                }
                Err(e) => warnings.push(redact_text(
                    &format!("Failed to read {}: {e}", fpath.display()),
                    home,
                    redact,
                )),
            }
        }

        if file_count == 0 {
            continue;
        }

        // Lazy tools still occupy a compact tool-name list in the system prompt every turn
        if !lazy_catalog_buf.is_empty() {
            let header = format!("# {server_name}\n");
            let full_catalog = format!("{header}{lazy_catalog_buf}");
            let (cat_c, cat_t) = estimate_chars_and_tokens(&full_catalog);
            eager_chars += cat_c;
            eager_tokens += cat_t;
        }

        let mcp_mode = match (eager_tool_count > 0, lazy_tool_count > 0) {
            (true, false) => McpLoadMode::Eager,
            (false, true) => McpLoadMode::Lazy,
            (true, true) => McpLoadMode::Mixed,
            (false, false) => McpLoadMode::Lazy,
        };

        let group = plugin_mcp_servers
            .get(&server_name)
            .or_else(|| disabled_plugin_mcp_servers.get(&server_name))
            .map(|p| format!("plugin:{p}"))
            .unwrap_or_else(|| "mcp".to_string());

        items.push(FixedCostItem {
            agent: AgentKind::Antigravity,
            category: CostCategory::Mcp,
            name: server_name,
            group,
            path: redact_path(&server_dir, home, redact),
            chars: eager_chars,
            estimated_tokens: eager_tokens,
            enabled,
            mcp_mode: Some(mcp_mode),
            lazy_potential_chars: lazy_pot_chars,
            lazy_potential_tokens: lazy_pot_tokens,
            is_duplicate: false,
            is_long_description: false,
            description_tokens: 0,
            eager_tool_count,
            lazy_tool_count,
        });
    }
}

fn scan_codex(config: &ScanConfig, items: &mut Vec<FixedCostItem>, warnings: &mut Vec<String>) {
    let Some(codex_dir) = &config.codex_dir else {
        return;
    };
    if !codex_dir.is_dir() {
        return;
    }
    let home = config.home_dir.as_deref();

    let agents_md = codex_dir.join("AGENTS.md");
    if agents_md.is_file() {
        push_full_file_item(
            AgentKind::Codex,
            CostCategory::Rule,
            "AGENTS.md".to_string(),
            "global".to_string(),
            &agents_md,
            true,
            home,
            config.redact,
            items,
            warnings,
        );
    }

    scan_skills_dir(
        AgentKind::Codex,
        &codex_dir.join("skills"),
        "codex/skills",
        true,
        home,
        config.redact,
        items,
        warnings,
    );

    let config_toml = codex_dir.join("config.toml");
    if config_toml.is_file() {
        scan_codex_mcp_toml(&config_toml, home, config.redact, items, warnings);
    }
}

fn scan_claude_code(
    config: &ScanConfig,
    items: &mut Vec<FixedCostItem>,
    warnings: &mut Vec<String>,
) {
    let Some(claude_dir) = &config.claude_dir else {
        return;
    };
    if !claude_dir.is_dir() {
        return;
    }
    let home = config.home_dir.as_deref();

    let claude_md = claude_dir.join("CLAUDE.md");
    if claude_md.is_file() {
        push_full_file_item(
            AgentKind::ClaudeCode,
            CostCategory::Rule,
            "CLAUDE.md".to_string(),
            "global".to_string(),
            &claude_md,
            true,
            home,
            config.redact,
            items,
            warnings,
        );
    }

    scan_rules_dir(
        AgentKind::ClaudeCode,
        &claude_dir.join("rules"),
        "claude/rules",
        true,
        home,
        config.redact,
        items,
        warnings,
    );

    scan_skills_dir(
        AgentKind::ClaudeCode,
        &claude_dir.join("skills"),
        "claude/skills",
        true,
        home,
        config.redact,
        items,
        warnings,
    );

    let settings_path = claude_dir.join("settings.json");
    let enabled_plugins = parse_claude_plugin_states(&settings_path);

    let plugins_dir = claude_dir.join("plugins");
    if plugins_dir.is_dir()
        && let Ok(entries) = fs::read_dir(&plugins_dir)
    {
        for entry in entries.flatten() {
            let ppath = entry.path();
            if !ppath.is_dir() {
                continue;
            }
            let plugin_name = entry.file_name().to_string_lossy().to_string();
            if plugin_name.starts_with('.')
                || plugin_name == "cache"
                || plugin_name == "marketplaces"
            {
                continue;
            }
            let enabled = *enabled_plugins.get(&plugin_name).unwrap_or(&true);
            let group = format!("plugin:{plugin_name}");
            scan_rules_dir(
                AgentKind::ClaudeCode,
                &ppath.join("rules"),
                &group,
                enabled,
                home,
                config.redact,
                items,
                warnings,
            );
            scan_skills_dir(
                AgentKind::ClaudeCode,
                &ppath.join("skills"),
                &group,
                enabled,
                home,
                config.redact,
                items,
                warnings,
            );
        }
    }

    if settings_path.is_file() {
        scan_mcp_json_config(
            AgentKind::ClaudeCode,
            &settings_path,
            home,
            config.redact,
            items,
            warnings,
        );
    }
}

pub fn parse_antigravity_plugin_states(config_json: &Path) -> HashMap<String, bool> {
    let mut map = HashMap::new();
    let Ok(content) = fs::read_to_string(config_json) else {
        return map;
    };
    let Ok(val) = serde_json::from_str::<Value>(&content) else {
        return map;
    };
    if let Some(plugins) = val.get("plugins").and_then(Value::as_object) {
        for (name, obj) in plugins {
            let enabled = obj.get("enabled").and_then(Value::as_bool).unwrap_or(true);
            map.insert(name.clone(), enabled);
        }
    }
    map
}

fn parse_claude_plugin_states(settings_json: &Path) -> HashMap<String, bool> {
    let mut map = HashMap::new();
    let Ok(content) = fs::read_to_string(settings_json) else {
        return map;
    };
    let Ok(val) = serde_json::from_str::<Value>(&content) else {
        return map;
    };
    if let Some(plugins) = val.get("enabledPlugins").and_then(Value::as_object) {
        for (name, v) in plugins {
            if let Some(b) = v.as_bool() {
                let short = name.split('@').next().unwrap_or(name).to_string();
                map.insert(short, b);
            }
        }
    }
    map
}

#[allow(clippy::too_many_arguments)]
fn scan_rules_dir(
    agent: AgentKind,
    dir: &Path,
    group: &str,
    enabled: bool,
    home: Option<&Path>,
    redact: bool,
    items: &mut Vec<FixedCostItem>,
    warnings: &mut Vec<String>,
) {
    if !dir.is_dir() {
        return;
    }
    for entry in WalkDir::new(dir).max_depth(3).into_iter().flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        if !matches!(ext.to_ascii_lowercase().as_str(), "md" | "txt") {
            continue;
        }
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "rule".to_string());
        push_full_file_item(
            agent,
            CostCategory::Rule,
            name,
            group.to_string(),
            path,
            enabled,
            home,
            redact,
            items,
            warnings,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn scan_skills_dir(
    agent: AgentKind,
    dir: &Path,
    group: &str,
    enabled: bool,
    home: Option<&Path>,
    redact: bool,
    items: &mut Vec<FixedCostItem>,
    warnings: &mut Vec<String>,
) {
    if !dir.is_dir() {
        return;
    }
    for entry in WalkDir::new(dir).max_depth(3).into_iter().flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let fname = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if !fname.eq_ignore_ascii_case("SKILL.md") {
            continue;
        }
        let fallback_name = path
            .parent()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "skill".to_string());

        match fs::read_to_string(path) {
            Ok(content) => {
                let (skill_name, injected_text, description_text) =
                    extract_skill_frontmatter(&content, &fallback_name);
                let (chars, estimated_tokens) = estimate_chars_and_tokens(&injected_text);
                let (_, description_tokens) = estimate_chars_and_tokens(&description_text);
                let is_long_description =
                    enabled && description_tokens > LONG_SKILL_DESC_THRESHOLD_TOKENS;
                items.push(FixedCostItem {
                    agent,
                    category: CostCategory::Skill,
                    name: skill_name,
                    group: group.to_string(),
                    path: redact_path(path, home, redact),
                    chars,
                    estimated_tokens,
                    enabled,
                    mcp_mode: None,
                    lazy_potential_chars: 0,
                    lazy_potential_tokens: 0,
                    is_duplicate: false,
                    is_long_description,
                    description_tokens,
                    eager_tool_count: 0,
                    lazy_tool_count: 0,
                });
            }
            Err(e) => warnings.push(redact_text(
                &format!("Failed to read {}: {e}", path.display()),
                home,
                redact,
            )),
        }
    }
}

pub fn extract_skill_prompt_metadata(content: &str, fallback_name: &str) -> (String, String) {
    let (name, fm, _) = extract_skill_frontmatter(content, fallback_name);
    (name, fm)
}

pub fn extract_skill_frontmatter(content: &str, fallback_name: &str) -> (String, String, String) {
    let trimmed = content.trim_start_matches('\u{feff}');
    if let Some(rest) = trimmed.strip_prefix("---")
        && let Some(end_idx) = rest.find("\n---")
    {
        let fm = &rest[..end_idx];
        let mut name = fallback_name.to_string();
        let mut desc_lines: Vec<String> = Vec::new();
        let mut in_desc = false;

        for line in fm.lines() {
            let trimmed_line = line.trim();
            let is_indented = line.starts_with(' ') || line.starts_with('\t');

            if in_desc {
                if is_indented {
                    if !trimmed_line.is_empty() {
                        desc_lines.push(trimmed_line.to_string());
                    }
                    continue;
                } else if trimmed_line.is_empty() {
                    continue;
                } else {
                    in_desc = false;
                }
            }

            if !is_indented {
                if let Some(val) = trimmed_line.strip_prefix("name:") {
                    let v = val.trim().trim_matches(['"', '\'']);
                    if !v.is_empty() {
                        name = v.to_string();
                    }
                } else if let Some(val) = trimmed_line.strip_prefix("description:") {
                    let v = val.trim();
                    in_desc = true;
                    if !matches!(v, "" | ">" | ">-" | ">+" | "|" | "|-" | "|+") {
                        let cleaned = v.trim_matches(['"', '\'']);
                        if !cleaned.is_empty() {
                            desc_lines.push(cleaned.to_string());
                        }
                    }
                }
            }
        }
        return (name, fm.trim().to_string(), desc_lines.join(" "));
    }
    let snippet: String = trimmed.chars().take(300).collect();
    (fallback_name.to_string(), snippet, String::new())
}

fn find_latest_orca_mcp_dir(orca_sessions_dir: &Path) -> Option<PathBuf> {
    if !orca_sessions_dir.is_dir() {
        return None;
    }
    let mut best: Option<(std::time::SystemTime, PathBuf)> = None;
    if let Ok(entries) = fs::read_dir(orca_sessions_dir) {
        for entry in entries.flatten() {
            let mcp = entry.path().join("mcp");
            if mcp.is_dir()
                && let Ok(meta) = fs::metadata(&mcp)
                && let Ok(mtime) = meta.modified()
                && best.as_ref().is_none_or(|(b, _)| mtime > *b)
            {
                best = Some((mtime, mcp));
            }
        }
    }
    best.map(|(_, p)| p)
}

fn scan_mcp_json_config(
    agent: AgentKind,
    json_path: &Path,
    home: Option<&Path>,
    redact: bool,
    items: &mut Vec<FixedCostItem>,
    warnings: &mut Vec<String>,
) {
    let content = match fs::read_to_string(json_path) {
        Ok(c) => c,
        Err(e) => {
            warnings.push(redact_text(
                &format!("Failed to read {}: {e}", json_path.display()),
                home,
                redact,
            ));
            return;
        }
    };
    let Ok(val) = serde_json::from_str::<Value>(&content) else {
        return;
    };
    if let Some(servers) = val.get("mcpServers").and_then(Value::as_object) {
        for (name, cfg) in servers {
            let enabled = !cfg
                .get("disabled")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let serialized = cfg.to_string();
            let (chars, estimated_tokens) = estimate_chars_and_tokens(&serialized);
            items.push(FixedCostItem {
                agent,
                category: CostCategory::Mcp,
                name: name.clone(),
                group: "mcp".to_string(),
                path: redact_path(json_path, home, redact),
                chars,
                estimated_tokens,
                enabled,
                mcp_mode: Some(McpLoadMode::Eager),
                lazy_potential_chars: 0,
                lazy_potential_tokens: 0,
                is_duplicate: false,
                is_long_description: false,
                description_tokens: 0,
                eager_tool_count: 0,
                lazy_tool_count: 0,
            });
        }
    }
}

fn scan_codex_mcp_toml(
    toml_path: &Path,
    home: Option<&Path>,
    redact: bool,
    items: &mut Vec<FixedCostItem>,
    warnings: &mut Vec<String>,
) {
    let content = match fs::read_to_string(toml_path) {
        Ok(c) => c,
        Err(e) => {
            warnings.push(redact_text(
                &format!("Failed to read {}: {e}", toml_path.display()),
                home,
                redact,
            ));
            return;
        }
    };

    let mut current_server: Option<String> = None;
    let mut current_buf = String::new();
    let mut current_enabled = true;

    let flush = |server: &mut Option<String>,
                 buf: &mut String,
                 enabled: &mut bool,
                 items: &mut Vec<FixedCostItem>| {
        if let Some(name) = server.take() {
            let (chars, estimated_tokens) = estimate_chars_and_tokens(buf);
            items.push(FixedCostItem {
                agent: AgentKind::Codex,
                category: CostCategory::Mcp,
                name,
                group: "mcp".to_string(),
                path: redact_path(toml_path, home, redact),
                chars,
                estimated_tokens,
                enabled: *enabled,
                mcp_mode: Some(McpLoadMode::Eager),
                lazy_potential_chars: 0,
                lazy_potential_tokens: 0,
                is_duplicate: false,
                is_long_description: false,
                description_tokens: 0,
                eager_tool_count: 0,
                lazy_tool_count: 0,
            });
            buf.clear();
            *enabled = true;
        }
    };

    for line in content.lines() {
        let t = line.trim();
        if t.starts_with('[') && t.ends_with(']') {
            let section = &t[1..t.len() - 1];
            if let Some(rest) = section.strip_prefix("mcp_servers.") {
                let server_name = rest.split('.').next().unwrap_or(rest).trim_matches('"');
                if current_server.as_deref() != Some(server_name) {
                    flush(&mut current_server, &mut current_buf, &mut current_enabled, items);
                    current_server = Some(server_name.to_string());
                }
                current_buf.push_str(line);
                current_buf.push('\n');
            } else {
                flush(&mut current_server, &mut current_buf, &mut current_enabled, items);
            }
        } else if current_server.is_some() {
            if t.starts_with("enabled") && t.contains("false") {
                current_enabled = false;
            }
            current_buf.push_str(line);
            current_buf.push('\n');
        }
    }
    flush(&mut current_server, &mut current_buf, &mut current_enabled, items);
}

#[allow(clippy::too_many_arguments)]
fn push_full_file_item(
    agent: AgentKind,
    category: CostCategory,
    name: String,
    group: String,
    path: &Path,
    enabled: bool,
    home: Option<&Path>,
    redact: bool,
    items: &mut Vec<FixedCostItem>,
    warnings: &mut Vec<String>,
) {
    match fs::read_to_string(path) {
        Ok(content) => {
            let (chars, estimated_tokens) = estimate_chars_and_tokens(&content);
            items.push(FixedCostItem {
                agent,
                category,
                name,
                group,
                path: redact_path(path, home, redact),
                chars,
                estimated_tokens,
                enabled,
                mcp_mode: None,
                lazy_potential_chars: 0,
                lazy_potential_tokens: 0,
                is_duplicate: false,
                is_long_description: false,
                description_tokens: 0,
                eager_tool_count: 0,
                lazy_tool_count: 0,
            });
        }
        Err(e) => warnings.push(redact_text(
            &format!("Failed to read {}: {e}", path.display()),
            home,
            redact,
        )),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AuditSortColumn {
    #[default]
    FixedTokens,
    LazyPotential,
    Name,
    Category,
    Agent,
}

impl AuditSortColumn {
    pub fn default_dir(self) -> AuditSortDir {
        match self {
            Self::FixedTokens | Self::LazyPotential => AuditSortDir::Desc,
            Self::Name | Self::Category | Self::Agent => AuditSortDir::Asc,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AuditSortDir {
    Asc,
    #[default]
    Desc,
}

impl AuditSortDir {
    pub fn toggle(self) -> Self {
        match self {
            Self::Asc => Self::Desc,
            Self::Desc => Self::Asc,
        }
    }

    pub fn arrow(self) -> &'static str {
        match self {
            Self::Asc => "▲",
            Self::Desc => "▼",
        }
    }
}

/// Sorts an index slice referring to `items` by the selected column and direction,
/// using deterministic tie-breakers so row order never jitters across renders.
pub fn sort_audit_indices(
    items: &[FixedCostItem],
    indices: &mut [usize],
    col: AuditSortColumn,
    dir: AuditSortDir,
) {
    indices.sort_by(|&ai, &bi| {
        let a = &items[ai];
        let b = &items[bi];
        let primary = match col {
            AuditSortColumn::FixedTokens => a.estimated_tokens.cmp(&b.estimated_tokens),
            AuditSortColumn::LazyPotential => a.lazy_potential_tokens.cmp(&b.lazy_potential_tokens),
            AuditSortColumn::Name => a
                .name
                .to_ascii_lowercase()
                .cmp(&b.name.to_ascii_lowercase())
                .then_with(|| a.name.cmp(&b.name)),
            AuditSortColumn::Category => a.category.cmp(&b.category),
            AuditSortColumn::Agent => a.agent.cmp(&b.agent),
        };
        let ordered = match dir {
            AuditSortDir::Asc => primary,
            AuditSortDir::Desc => primary.reverse(),
        };
        ordered
            .then_with(|| b.estimated_tokens.cmp(&a.estimated_tokens))
            .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
            .then_with(|| ai.cmp(&bi))
    });
}
