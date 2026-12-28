use crate::core::models::{
    AgentKind, AuditReport, CostCategory, FixedCostItem, GroupCostSummary,
};
use crate::core::redact::{redact_path, redact_text};
use crate::core::tokenizer::estimate_chars_and_tokens;
use crate::core::ScanConfig;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

pub fn run_audit(config: &ScanConfig) -> AuditReport {
    let mut items = Vec::new();
    let mut warnings = Vec::new();

    scan_antigravity(config, &mut items, &mut warnings);
    scan_codex(config, &mut items, &mut warnings);
    scan_claude_code(config, &mut items, &mut warnings);

    // Sort items by estimated tokens descending, then name ascending
    items.sort_by(|a, b| {
        b.estimated_tokens
            .cmp(&a.estimated_tokens)
            .then_with(|| a.name.cmp(&b.name))
    });

    let mut total_chars = 0u64;
    let mut total_estimated_tokens = 0u64;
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

        let a = agent_map
            .entry(item.agent.display_name().to_string())
            .or_default();
        a.0 += 1;
        a.1 += item.chars;
        a.2 += item.estimated_tokens;

        let cat_key = format!("{:?}", item.category);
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
        active_items,
        disabled_items,
        by_agent: to_sorted_vec(agent_map),
        by_category: to_sorted_vec(cat_map),
        by_plugin: to_sorted_vec(plugin_map),
        items,
        warnings,
    }
}

fn scan_antigravity(
    config: &ScanConfig,
    items: &mut Vec<FixedCostItem>,
    warnings: &mut Vec<String>,
) {
    let home = config.home_dir.as_deref();

    if let Some(gemini_dir) = &config.gemini_dir {
        // 1. Global GEMINI.md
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
        if cfg_dir.is_dir() {
            // 2. Rules in ~/.gemini/config/rules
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

            // 3. Skills in ~/.gemini/config/skills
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

            // 4. Plugins in ~/.gemini/config/plugins (check config.json enabled flag)
            let plugin_enabled_map = parse_antigravity_plugin_states(&cfg_dir.join("config.json"));
            let plugins_dir = cfg_dir.join("plugins");
            if plugins_dir.is_dir()
                && let Ok(entries) = fs::read_dir(&plugins_dir) {
                    for entry in entries.flatten() {
                        let ppath = entry.path();
                        if !ppath.is_dir() {
                            continue;
                        }
                        let plugin_name = entry.file_name().to_string_lossy().to_string();
                        let enabled = *plugin_enabled_map.get(&plugin_name).unwrap_or(&true);
                        let group = format!("plugin:{plugin_name}");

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

        // 5. MCP schemas from ~/.gemini/antigravity/mcp or latest Orca session mcp/
        let plugin_enabled_map = parse_antigravity_plugin_states(&cfg_dir.join("config.json"));
        let mut seen_mcp = HashSet::new();
        let agy_mcp = gemini_dir.join("antigravity").join("mcp");
        if agy_mcp.is_dir() {
            scan_mcp_schema_dir(
                AgentKind::Antigravity,
                &agy_mcp,
                &plugin_enabled_map,
                &mut seen_mcp,
                home,
                config.redact,
                items,
                warnings,
            );
        }
        if seen_mcp.is_empty()
            && let Some(orca_dir) = &config.orca_sessions_dir
            && let Some(latest_mcp) = find_latest_orca_mcp_dir(orca_dir)
        {
            scan_mcp_schema_dir(
                AgentKind::Antigravity,
                &latest_mcp,
                &plugin_enabled_map,
                &mut seen_mcp,
                home,
                config.redact,
                items,
                warnings,
            );
        }
        // Fallback: if no materialized schema dir, inspect mcp_config.json
        let mcp_cfg = cfg_dir.join("mcp_config.json");
        if seen_mcp.is_empty() && mcp_cfg.is_file() {
            scan_mcp_json_config(
                AgentKind::Antigravity,
                &mcp_cfg,
                home,
                config.redact,
                items,
                warnings,
            );
        }
    }

    // 6. Shared ~/.agents/skills and ~/.agents/rules
    if let Some(agents_dir) = &config.agents_dir
        && agents_dir.is_dir() {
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
            // Note: ~/.agents/rules is often synced into GEMINI.md/AGENTS.md, so only scan if not already present
            // Actually, let's avoid double counting ~/.agents/rules if it's purely a source template directory.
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
        && let Ok(entries) = fs::read_dir(&plugins_dir) {
            for entry in entries.flatten() {
                let ppath = entry.path();
                if !ppath.is_dir() {
                    continue;
                }
                let plugin_name = entry.file_name().to_string_lossy().to_string();
                if plugin_name.starts_with('.') || plugin_name == "cache" || plugin_name == "marketplaces" {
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

fn parse_antigravity_plugin_states(config_json: &Path) -> HashMap<String, bool> {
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
                let (skill_name, injected_text) = extract_skill_prompt_metadata(&content, &fallback_name);
                let (chars, estimated_tokens) = estimate_chars_and_tokens(&injected_text);
                items.push(FixedCostItem {
                    agent,
                    category: CostCategory::Skill,
                    name: skill_name,
                    group: group.to_string(),
                    path: redact_path(path, home, redact),
                    chars,
                    estimated_tokens,
                    enabled,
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

/// Extracts the per-turn injected metadata (frontmatter name + description) from a SKILL.md file.
pub fn extract_skill_prompt_metadata(content: &str, fallback_name: &str) -> (String, String) {
    let trimmed = content.trim_start_matches('\u{feff}');
    if let Some(rest) = trimmed.strip_prefix("---")
        && let Some(end_idx) = rest.find("\n---") {
            let fm = &rest[..end_idx];
            let mut name = fallback_name.to_string();
            for line in fm.lines() {
                let l = line.trim();
                if let Some(val) = l.strip_prefix("name:") {
                    let v = val.trim().trim_matches(['"', '\'']);
                    if !v.is_empty() {
                        name = v.to_string();
                    }
                }
            }
            return (name, fm.trim().to_string());
        }
    let snippet: String = trimmed.chars().take(300).collect();
    (fallback_name.to_string(), snippet)
}

#[allow(clippy::too_many_arguments)]
fn scan_mcp_schema_dir(
    agent: AgentKind,
    mcp_dir: &Path,
    plugin_enabled_map: &HashMap<String, bool>,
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
        let enabled = *plugin_enabled_map.get(&server_name).unwrap_or(&true);
        let mut combined_chars = 0u64;
        let mut combined_tokens = 0u64;
        let mut file_count = 0usize;

        for fentry in WalkDir::new(&server_dir).max_depth(2).into_iter().flatten() {
            let fpath = fentry.path();
            if !fpath.is_file() {
                continue;
            }
            let ext = fpath.extension().and_then(|e| e.to_str()).unwrap_or("");
            if !matches!(ext.to_ascii_lowercase().as_str(), "json" | "md") {
                continue;
            }
            match fs::read_to_string(fpath) {
                Ok(text) => {
                    let (c, t) = estimate_chars_and_tokens(&text);
                    combined_chars += c;
                    combined_tokens += t;
                    file_count += 1;
                }
                Err(e) => warnings.push(redact_text(
                    &format!("Failed to read {}: {e}", fpath.display()),
                    home,
                    redact,
                )),
            }
        }

        if file_count > 0 {
            items.push(FixedCostItem {
                agent,
                category: CostCategory::Mcp,
                name: server_name,
                group: "mcp".to_string(),
                path: redact_path(&server_dir, home, redact),
                chars: combined_chars,
                estimated_tokens: combined_tokens,
                enabled,
            });
        }
    }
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
                        && best.as_ref().is_none_or(|(b, _)| mtime > *b) {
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
            });
        }
        Err(e) => warnings.push(redact_text(
            &format!("Failed to read {}: {e}", path.display()),
            home,
            redact,
        )),
    }
}
