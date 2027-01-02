use crate::core::legacy_fallback_dir;
use crate::core::models::Lang;
use crate::core::preset::atomic_write;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

fn default_true() -> bool {
    true
}

fn default_lang() -> Lang {
    Lang::Ja
}

fn default_days() -> u32 {
    14
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SavedTheme {
    #[default]
    Dark,
    Light,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SavedTab {
    #[default]
    Overview,
    Audit,
    DietSimulator,
    Profiler,
    PresetsCompare,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GuiSettings {
    #[serde(default = "default_true")]
    pub auto_check_updates: bool,
    #[serde(default)]
    pub last_update_check_epoch: u64,
    #[serde(default = "default_lang")]
    pub lang: Lang,
    #[serde(default)]
    pub theme: SavedTheme,
    #[serde(default = "default_true")]
    pub redact: bool,
    #[serde(default)]
    pub active_tab: SavedTab,
    #[serde(default = "default_days")]
    pub days: u32,
    #[serde(default)]
    pub onboarding_dismissed: bool,
}

impl Default for GuiSettings {
    fn default() -> Self {
        Self {
            auto_check_updates: true,
            last_update_check_epoch: 0,
            lang: Lang::Ja,
            theme: SavedTheme::Dark,
            redact: true,
            active_tab: SavedTab::Overview,
            days: 14,
            onboarding_dismissed: false,
        }
    }
}

pub fn settings_file_path(state_dir: &Path) -> PathBuf {
    state_dir.join("settings.json")
}

/// Resolves the readable `settings.json` path, falling back read-only to legacy
/// `~/.config/tokenlens/settings.json` when the primary file does not yet exist.
pub fn resolve_settings_read_path(state_dir: &Path) -> PathBuf {
    let primary = settings_file_path(state_dir);
    if primary.is_file() {
        return primary;
    }
    if let Some(legacy) = legacy_fallback_dir(state_dir) {
        let legacy_path = settings_file_path(&legacy);
        if legacy_path.is_file() {
            return legacy_path;
        }
    }
    primary
}

/// Loads GUI settings from `state_dir/settings.json` (with read-only legacy fallback and UTF-8 BOM tolerance).
/// Returns defaults when the file is missing or malformed.
pub fn load_gui_settings(state_dir: &Path) -> GuiSettings {
    let path = resolve_settings_read_path(state_dir);
    load_gui_settings_from_path(&path)
}

/// Loads GUI settings from a specific path (UTF-8 BOM tolerant).
pub fn load_gui_settings_from_path(path: &Path) -> GuiSettings {
    let Ok(raw) = fs::read_to_string(path) else {
        return GuiSettings::default();
    };
    let clean = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
    serde_json::from_str::<GuiSettings>(clean).unwrap_or_default()
}

/// Atomically persists GUI settings to `state_dir/settings.json`.
pub fn save_gui_settings(state_dir: &Path, settings: &GuiSettings) -> Result<(), String> {
    let path = settings_file_path(state_dir);
    let json = serde_json::to_string_pretty(settings)
        .map_err(|e| format!("Failed to serialize settings: {e}"))?;
    atomic_write(&path, json.as_bytes())
}
