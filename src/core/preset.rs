use crate::core::audit::run_audit;
use crate::core::legacy_fallback_dir;
use crate::core::models::{
    AgentKind, CostCategory, PresetApplyResult, PresetChange, PresetPlan,
};
use crate::core::ScanConfig;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PresetDef {
    pub description: String,
    #[serde(default)]
    pub enable_all: bool,
    #[serde(default)]
    pub plugins: Vec<String>,
    #[serde(default)]
    pub mcps: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PresetsFile {
    pub presets: BTreeMap<String, PresetDef>,
}

impl PresetsFile {
    pub fn built_in() -> Self {
        let mut presets = BTreeMap::new();
        presets.insert(
            "minimal".to_string(),
            PresetDef {
                description: "Minimal daily driver (fastsh + core guard/quota rules only)"
                    .to_string(),
                enable_all: false,
                plugins: vec![
                    "local-fast-ops".to_string(),
                    "no-custom-agents-guard".to_string(),
                    "quota-saver".to_string(),
                ],
                mcps: vec!["fastsh".to_string()],
            },
        );
        presets.insert(
            "dev".to_string(),
            PresetDef {
                description: "Standard development (minimal + Gemini API & Drive helpers)"
                    .to_string(),
                enable_all: false,
                plugins: vec![
                    "local-fast-ops".to_string(),
                    "no-custom-agents-guard".to_string(),
                    "quota-saver".to_string(),
                    "gemini-api".to_string(),
                    "gdrive".to_string(),
                ],
                mcps: vec!["fastsh".to_string()],
            },
        );
        presets.insert(
            "web".to_string(),
            PresetDef {
                description: "Web, browser automation & Cloudflare workflows".to_string(),
                enable_all: false,
                plugins: vec![
                    "local-fast-ops".to_string(),
                    "no-custom-agents-guard".to_string(),
                    "quota-saver".to_string(),
                    "gemini-api".to_string(),
                    "gdrive".to_string(),
                    "chrome-devtools-plugin".to_string(),
                    "cloudflare".to_string(),
                    "demolab".to_string(),
                ],
                mcps: vec!["fastsh".to_string(), "chrome-profile".to_string()],
            },
        );
        presets.insert(
            "full".to_string(),
            PresetDef {
                description: "Enable all installed plugins and all active/stashed MCP servers"
                    .to_string(),
                enable_all: true,
                plugins: Vec::new(),
                mcps: Vec::new(),
            },
        );
        Self { presets }
    }
}

pub const BUILTIN_PRESET_ORDER: &[&str] = &["minimal", "dev", "web", "full"];

/// Returns all presets in display order: built-in presets first, followed by custom
/// user-defined presets from `presets.toml` sorted alphabetically.
/// The boolean flag is `true` for user-defined custom presets.
pub fn ordered_preset_names(presets: &PresetsFile) -> Vec<(String, bool)> {
    let mut out = Vec::with_capacity(presets.presets.len());
    for &name in BUILTIN_PRESET_ORDER {
        if presets.presets.contains_key(name) {
            out.push((name.to_string(), false));
        }
    }
    for name in presets.presets.keys() {
        if !BUILTIN_PRESET_ORDER.contains(&name.as_str()) {
            out.push((name.clone(), true));
        }
    }
    out
}

pub fn presets_file_path(state_dir: &Path) -> PathBuf {
    state_dir.join("presets.toml")
}

pub fn mcp_stash_path(state_dir: &Path) -> PathBuf {
    state_dir.join("mcp-stash.json")
}

/// Resolves the readable `mcp-stash.json` path, falling back read-only to legacy `~/.config/tokenlens`
/// when the primary file does not yet exist.
pub fn resolve_mcp_stash_read_path(state_dir: &Path) -> PathBuf {
    let primary = mcp_stash_path(state_dir);
    if primary.is_file() {
        return primary;
    }
    if let Some(legacy) = legacy_fallback_dir(state_dir) {
        let legacy_stash = mcp_stash_path(&legacy);
        if legacy_stash.is_file() {
            return legacy_stash;
        }
    }
    primary
}

pub fn backups_dir(state_dir: &Path) -> PathBuf {
    state_dir.join("backups")
}

pub fn list_backups(state_dir: &Path) -> Vec<String> {
    let mut set = BTreeSet::new();
    let mut dirs_to_scan = vec![backups_dir(state_dir)];
    if let Some(legacy) = legacy_fallback_dir(state_dir) {
        dirs_to_scan.push(backups_dir(&legacy));
    }
    for bdir in dirs_to_scan {
        let Ok(entries) = fs::read_dir(&bdir) else {
            continue;
        };
        for e in entries.flatten() {
            if e.path().is_dir() {
                set.insert(e.file_name().to_string_lossy().to_string());
            }
        }
    }
    let mut names: Vec<String> = set.into_iter().collect();
    names.reverse();
    names
}

pub fn init_presets(state_dir: &Path) -> Result<(PathBuf, bool), String> {
    fs::create_dir_all(state_dir).map_err(|e| format!("Failed to create state dir: {e}"))?;
    let path = presets_file_path(state_dir);
    if path.is_file() {
        return Ok((path, false));
    }
    let content = toml::to_string_pretty(&PresetsFile::built_in())
        .map_err(|e| format!("Failed to serialize presets.toml: {e}"))?;
    atomic_write(&path, content.as_bytes())?;
    Ok((path, true))
}

pub fn load_presets(state_dir: &Path) -> Result<PresetsFile, String> {
    let primary = presets_file_path(state_dir);
    let path = if primary.is_file() {
        primary
    } else if let Some(legacy) = legacy_fallback_dir(state_dir)
        .map(|l| presets_file_path(&l))
        .filter(|p| p.is_file())
    {
        legacy
    } else {
        return Ok(PresetsFile::built_in());
    };
    let content = fs::read_to_string(&path)
        .map_err(|e| format!("Failed to read {}: {e}", path.display()))?;
    toml::from_str::<PresetsFile>(&content)
        .map_err(|e| format!("Failed to parse {}: {e}", path.display()))
}

pub fn save_custom_preset(
    state_dir: &Path,
    name: &str,
    description: &str,
    mut plugins: Vec<String>,
    mut mcps: Vec<String>,
) -> Result<PresetsFile, String> {
    let clean_name = name.trim();
    if clean_name.is_empty() {
        return Err("Preset name cannot be empty".to_string());
    }
    if BUILTIN_PRESET_ORDER.contains(&clean_name) {
        return Err(format!(
            "Cannot overwrite built-in preset '{clean_name}'. Choose a custom name."
        ));
    }
    if clean_name.chars().any(|c| c.is_control() || matches!(c, '.' | '[' | ']' | '"' | '\'')) {
        return Err(
            "Preset name cannot contain quotes, brackets, dots, or control characters".to_string(),
        );
    }

    plugins.sort();
    plugins.dedup();
    mcps.sort();
    mcps.dedup();

    let mut presets = load_presets(state_dir)?;
    presets.presets.insert(
        clean_name.to_string(),
        PresetDef {
            description: if description.trim().is_empty() {
                format!(
                    "Custom diet preset ({} plugins, {} MCPs)",
                    plugins.len(),
                    mcps.len()
                )
            } else {
                description.trim().to_string()
            },
            enable_all: false,
            plugins,
            mcps,
        },
    );

    fs::create_dir_all(state_dir).map_err(|e| format!("Failed to create state dir: {e}"))?;
    let path = presets_file_path(state_dir);
    let content = toml::to_string_pretty(&presets)
        .map_err(|e| format!("Failed to serialize presets.toml: {e}"))?;
    atomic_write(&path, content.as_bytes())?;
    Ok(presets)
}

pub fn plan_preset(
    config: &ScanConfig,
    state_dir: &Path,
    preset_name: &str,
) -> Result<PresetPlan, String> {
    let presets = load_presets(state_dir)?;
    let def = presets
        .presets
        .get(preset_name)
        .ok_or_else(|| format!("Unknown preset '{preset_name}'"))?;
    plan_preset_def(config, state_dir, preset_name, def)
}

pub fn plan_custom_selection(
    config: &ScanConfig,
    state_dir: &Path,
    name: &str,
    description: &str,
    plugins: Vec<String>,
    mcps: Vec<String>,
) -> Result<PresetPlan, String> {
    let def = PresetDef {
        description: description.to_string(),
        enable_all: false,
        plugins,
        mcps,
    };
    plan_preset_def(config, state_dir, name, &def)
}

pub fn plan_preset_def(
    config: &ScanConfig,
    state_dir: &Path,
    preset_name: &str,
    def: &PresetDef,
) -> Result<PresetPlan, String> {

    let gemini_cfg = config
        .gemini_dir
        .as_ref()
        .map(|g| g.join("config"))
        .ok_or_else(|| "Antigravity ~/.gemini directory not found".to_string())?;
    let config_json_path = gemini_cfg.join("config.json");
    let mcp_config_path = gemini_cfg.join("mcp_config.json");
    let stash_path = resolve_mcp_stash_read_path(state_dir);

    let mut audit_cfg = config.clone();
    audit_cfg.state_dir = Some(state_dir.to_path_buf());
    let audit = run_audit(&audit_cfg);

    // Map per-plugin and per-MCP fixed + lazy costs from current audit
    let mut plugin_costs: HashMap<String, (u64, u64)> = HashMap::new();
    let mut mcp_costs: HashMap<String, (u64, u64)> = HashMap::new();
    for item in &audit.items {
        if item.agent != AgentKind::Antigravity {
            continue;
        }
        if let Some(pname) = item.group.strip_prefix("plugin:") {
            let e = plugin_costs.entry(pname.to_string()).or_default();
            e.0 += item.estimated_tokens;
            e.1 += item.lazy_potential_tokens;
        } else if item.category == CostCategory::Mcp {
            let e = mcp_costs.entry(item.name.clone()).or_default();
            e.0 += item.estimated_tokens;
            e.1 += item.lazy_potential_tokens;
        }
    }

    let mut changes = Vec::new();
    let mut total_fixed_delta = 0i64;
    let mut total_lazy_delta = 0i64;

    // 1. Plan plugin changes (from config.json + plugins/ directory)
    let config_val = read_json_or_empty(&config_json_path)?;
    let mut known_plugins: BTreeSet<String> = BTreeSet::new();
    let mut current_plugin_enabled: HashMap<String, bool> = HashMap::new();

    if let Some(plugins_obj) = config_val.get("plugins").and_then(Value::as_object) {
        for (name, obj) in plugins_obj {
            known_plugins.insert(name.clone());
            let enabled = obj.get("enabled").and_then(Value::as_bool).unwrap_or(true);
            current_plugin_enabled.insert(name.clone(), enabled);
        }
    }
    let plugins_dir = gemini_cfg.join("plugins");
    if plugins_dir.is_dir()
        && let Ok(entries) = fs::read_dir(&plugins_dir)
    {
        for e in entries.flatten() {
            if e.path().is_dir() {
                let name = e.file_name().to_string_lossy().to_string();
                known_plugins.insert(name.clone());
                current_plugin_enabled.entry(name).or_insert(true);
            }
        }
    }

    let target_plugins: BTreeSet<&str> = def.plugins.iter().map(String::as_str).collect();
    for name in known_plugins {
        let before = *current_plugin_enabled.get(&name).unwrap_or(&true);
        let after = if def.enable_all {
            true
        } else {
            target_plugins.contains(name.as_str())
        };
        if before != after {
            let (fixed_tok, lazy_tok) = plugin_costs.get(&name).copied().unwrap_or((0, 0));
            let sign = if after { 1i64 } else { -1i64 };
            let fd = sign * fixed_tok as i64;
            let ld = sign * lazy_tok as i64;
            total_fixed_delta += fd;
            total_lazy_delta += ld;
            changes.push(PresetChange {
                kind: "plugin".to_string(),
                name,
                before_enabled: before,
                after_enabled: after,
                estimated_fixed_delta: fd,
                estimated_lazy_delta: ld,
            });
        }
    }

    // 2. Plan MCP changes (active in mcp_config.json + stashed in mcp-stash.json)
    let mcp_val = read_json_or_empty(&mcp_config_path)?;
    let stash_val = read_json_or_empty(&stash_path)?;

    let mut all_mcps: BTreeSet<String> = BTreeSet::new();
    let mut active_mcps: BTreeSet<String> = BTreeSet::new();
    if let Some(servers) = mcp_val.get("mcpServers").and_then(Value::as_object) {
        for name in servers.keys() {
            all_mcps.insert(name.clone());
            active_mcps.insert(name.clone());
        }
    }
    if let Some(stashed) = stash_val.get("mcpServers").and_then(Value::as_object) {
        for name in stashed.keys() {
            all_mcps.insert(name.clone());
        }
    }

    let target_mcps: BTreeSet<&str> = def.mcps.iter().map(String::as_str).collect();
    for name in all_mcps {
        let before = active_mcps.contains(&name);
        let after = if def.enable_all {
            true
        } else {
            target_mcps.contains(name.as_str())
        };
        if before != after {
            let (fixed_tok, lazy_tok) = mcp_costs.get(&name).copied().unwrap_or((0, 0));
            let sign = if after { 1i64 } else { -1i64 };
            let fd = sign * fixed_tok as i64;
            let ld = sign * lazy_tok as i64;
            total_fixed_delta += fd;
            total_lazy_delta += ld;
            changes.push(PresetChange {
                kind: "mcp".to_string(),
                name,
                before_enabled: before,
                after_enabled: after,
                estimated_fixed_delta: fd,
                estimated_lazy_delta: ld,
            });
        }
    }

    let projected = (audit.total_estimated_tokens as i64 + total_fixed_delta).max(0) as u64;

    Ok(PresetPlan {
        preset_name: preset_name.to_string(),
        description: def.description.clone(),
        changes,
        estimated_fixed_delta: total_fixed_delta,
        estimated_lazy_delta: total_lazy_delta,
        current_fixed_tokens: audit.total_estimated_tokens,
        projected_fixed_tokens: projected,
    })
}

pub fn apply_preset(
    config: &ScanConfig,
    state_dir: &Path,
    preset_name: &str,
    dry_run: bool,
) -> Result<PresetApplyResult, String> {
    let plan = plan_preset(config, state_dir, preset_name)?;
    apply_preset_plan(config, state_dir, plan, dry_run)
}

pub fn apply_custom_selection(
    config: &ScanConfig,
    state_dir: &Path,
    name: &str,
    description: &str,
    plugins: Vec<String>,
    mcps: Vec<String>,
    dry_run: bool,
) -> Result<PresetApplyResult, String> {
    let plan = plan_custom_selection(config, state_dir, name, description, plugins, mcps)?;
    apply_preset_plan(config, state_dir, plan, dry_run)
}

fn apply_preset_plan(
    config: &ScanConfig,
    state_dir: &Path,
    plan: PresetPlan,
    dry_run: bool,
) -> Result<PresetApplyResult, String> {
    let preset_name = plan.preset_name.clone();
    if dry_run || plan.changes.is_empty() {
        return Ok(PresetApplyResult {
            preset_name,
            dry_run,
            applied_changes: 0,
            backup_name: None,
            initial_backup_created: false,
            plan,
        });
    }

    let gemini_cfg = config
        .gemini_dir
        .as_ref()
        .map(|g| g.join("config"))
        .ok_or_else(|| "Antigravity ~/.gemini directory not found".to_string())?;
    let config_json_path = gemini_cfg.join("config.json");
    let mcp_config_path = gemini_cfg.join("mcp_config.json");
    let stash_path = mcp_stash_path(state_dir);
    let stash_read_path = resolve_mcp_stash_read_path(state_dir);

    // 1. Automatic backups: backup-initial (once) + timestamped backup (every apply)
    let bdir = backups_dir(state_dir);
    fs::create_dir_all(&bdir).map_err(|e| format!("Failed to create backups dir: {e}"))?;

    let initial_dir = bdir.join("backup-initial");
    let initial_backup_created = if !initial_dir.is_dir() {
        snapshot_config_files(&initial_dir, &config_json_path, &mcp_config_path, &stash_read_path)?;
        true
    } else {
        false
    };

    let backup_name = Utc::now().format("backup-%Y%m%d-%H%M%S").to_string();
    let ts_dir = bdir.join(&backup_name);
    snapshot_config_files(&ts_dir, &config_json_path, &mcp_config_path, &stash_read_path)?;

    // 2. Non-destructive patch of config.json (preserving installProvenance, installedFrom, etc.)
    let has_plugin_changes = plan.changes.iter().any(|c| c.kind == "plugin");
    if has_plugin_changes {
        let mut root_val = read_json_or_empty(&config_json_path)?;
        if !root_val.is_object() {
            root_val = Value::Object(Map::new());
        }
        let root_obj = root_val.as_object_mut().unwrap();
        let plugins_entry = root_obj
            .entry("plugins")
            .or_insert_with(|| Value::Object(Map::new()));
        if !plugins_entry.is_object() {
            *plugins_entry = Value::Object(Map::new());
        }
        let plugins_map = plugins_entry.as_object_mut().unwrap();

        for ch in plan.changes.iter().filter(|c| c.kind == "plugin") {
            let entry = plugins_map
                .entry(ch.name.clone())
                .or_insert_with(|| Value::Object(Map::new()));
            if let Some(obj) = entry.as_object_mut() {
                obj.insert("enabled".to_string(), Value::Bool(ch.after_enabled));
            }
        }

        let serialized = serde_json::to_string_pretty(&root_val)
            .map_err(|e| format!("Failed to serialize config.json: {e}"))?;
        atomic_write(&config_json_path, serialized.as_bytes())?;
    }

    // 3. Lossless stash/unstash of mcp_config.json <-> mcp-stash.json
    let has_mcp_changes = plan.changes.iter().any(|c| c.kind == "mcp");
    if has_mcp_changes {
        let mut mcp_root = read_json_or_empty(&mcp_config_path)?;
        if !mcp_root.is_object() {
            mcp_root = Value::Object(Map::new());
        }
        let mut stash_root = read_json_or_empty(&stash_read_path)?;
        if !stash_root.is_object() {
            stash_root = Value::Object(Map::new());
        }

        let mcp_servers = mcp_root
            .as_object_mut()
            .unwrap()
            .entry("mcpServers")
            .or_insert_with(|| Value::Object(Map::new()))
            .as_object_mut()
            .ok_or_else(|| "mcp_config.json mcpServers is not an object".to_string())?;
        let stash_servers = stash_root
            .as_object_mut()
            .unwrap()
            .entry("mcpServers")
            .or_insert_with(|| Value::Object(Map::new()))
            .as_object_mut()
            .ok_or_else(|| "mcp-stash.json mcpServers is not an object".to_string())?;

        for ch in plan.changes.iter().filter(|c| c.kind == "mcp") {
            if !ch.after_enabled {
                if let Some(def) = mcp_servers.remove(&ch.name) {
                    stash_servers.insert(ch.name.clone(), def);
                }
            } else if let Some(def) = stash_servers.remove(&ch.name) {
                mcp_servers.insert(ch.name.clone(), def);
            }
        }

        let mcp_text = serde_json::to_string_pretty(&mcp_root)
            .map_err(|e| format!("Failed to serialize mcp_config.json: {e}"))?;
        atomic_write(&mcp_config_path, mcp_text.as_bytes())?;

        let stash_text = serde_json::to_string_pretty(&stash_root)
            .map_err(|e| format!("Failed to serialize mcp-stash.json: {e}"))?;
        atomic_write(&stash_path, stash_text.as_bytes())?;
    }

    let applied_changes = plan.changes.len();
    Ok(PresetApplyResult {
        preset_name,
        dry_run: false,
        applied_changes,
        backup_name: Some(backup_name),
        initial_backup_created,
        plan,
    })
}

pub fn restore_backup(
    config: &ScanConfig,
    state_dir: &Path,
    backup_name: Option<&str>,
) -> Result<String, String> {
    let all_names = list_backups(state_dir);
    if all_names.is_empty() {
        return Err(format!(
            "No backups directory found at {}",
            backups_dir(state_dir).display()
        ));
    }

    let chosen_name = match backup_name {
        Some(name) => name.to_string(),
        None => {
            // list_backups returns descending order; prefer latest timestamped backup, fallback to backup-initial
            all_names
                .iter()
                .find(|n| n.as_str() != "backup-initial")
                .or_else(|| all_names.first())
                .cloned()
                .ok_or_else(|| "No backups available to restore".to_string())?
        }
    };

    let primary_src = backups_dir(state_dir).join(&chosen_name);
    let src_dir = if primary_src.is_dir() {
        primary_src
    } else if let Some(legacy_src) = legacy_fallback_dir(state_dir)
        .map(|l| backups_dir(&l).join(&chosen_name))
        .filter(|p| p.is_dir())
    {
        legacy_src
    } else {
        return Err(format!("Backup '{chosen_name}' not found"));
    };

    let gemini_cfg = config
        .gemini_dir
        .as_ref()
        .map(|g| g.join("config"))
        .ok_or_else(|| "Antigravity ~/.gemini directory not found".to_string())?;
    let config_json_path = gemini_cfg.join("config.json");
    let mcp_config_path = gemini_cfg.join("mcp_config.json");
    let stash_path = mcp_stash_path(state_dir);

    let b_cfg = src_dir.join("config.json");
    if b_cfg.is_file() {
        let bytes = fs::read(&b_cfg).map_err(|e| format!("Failed to read backup config: {e}"))?;
        atomic_write(&config_json_path, &bytes)?;
    }

    let b_mcp = src_dir.join("mcp_config.json");
    if b_mcp.is_file() {
        let bytes =
            fs::read(&b_mcp).map_err(|e| format!("Failed to read backup mcp_config: {e}"))?;
        atomic_write(&mcp_config_path, &bytes)?;
    }

    let b_stash = src_dir.join("mcp-stash.json");
    if b_stash.is_file() {
        let bytes =
            fs::read(&b_stash).map_err(|e| format!("Failed to read backup mcp-stash: {e}"))?;
        atomic_write(&stash_path, &bytes)?;
    } else if stash_path.is_file() {
        let _ = fs::remove_file(&stash_path);
    }

    Ok(chosen_name)
}

fn snapshot_config_files(
    dest_dir: &Path,
    config_json: &Path,
    mcp_config: &Path,
    stash_json: &Path,
) -> Result<(), String> {
    fs::create_dir_all(dest_dir).map_err(|e| format!("Failed to create backup dir: {e}"))?;
    if config_json.is_file() {
        let bytes = fs::read(config_json).map_err(|e| format!("Failed to read config.json: {e}"))?;
        atomic_write(&dest_dir.join("config.json"), &bytes)?;
    }
    if mcp_config.is_file() {
        let bytes =
            fs::read(mcp_config).map_err(|e| format!("Failed to read mcp_config.json: {e}"))?;
        atomic_write(&dest_dir.join("mcp_config.json"), &bytes)?;
    }
    if stash_json.is_file() {
        let bytes =
            fs::read(stash_json).map_err(|e| format!("Failed to read mcp-stash.json: {e}"))?;
        atomic_write(&dest_dir.join("mcp-stash.json"), &bytes)?;
    }
    Ok(())
}

fn read_json_or_empty(path: &Path) -> Result<Value, String> {
    if !path.is_file() {
        return Ok(Value::Object(Map::new()));
    }
    let text =
        fs::read_to_string(path).map_err(|e| format!("Failed to read {}: {e}", path.display()))?;
    serde_json::from_str::<Value>(&text)
        .map_err(|e| format!("Invalid JSON in {}: {e}", path.display()))
}

/// Atomically writes bytes via a sibling temporary file and rename.
pub fn atomic_write(target: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = target.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create parent dir for {}: {e}", target.display()))?;
    }
    let file_name = target
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "file".to_string());
    let tmp_path = target.with_file_name(format!(".{file_name}.mierutok.tmp"));
    fs::write(&tmp_path, bytes)
        .map_err(|e| format!("Failed to write temp file {}: {e}", tmp_path.display()))?;
    fs::rename(&tmp_path, target).map_err(|e| {
        let _ = fs::remove_file(&tmp_path);
        format!("Failed to atomically replace {}: {e}", target.display())
    })
}
