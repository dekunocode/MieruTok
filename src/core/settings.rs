use crate::core::preset::atomic_write;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GuiSettings {
    #[serde(default = "default_true")]
    pub auto_check_updates: bool,
    #[serde(default)]
    pub last_update_check_epoch: u64,
}

impl Default for GuiSettings {
    fn default() -> Self {
        Self {
            auto_check_updates: true,
            last_update_check_epoch: 0,
        }
    }
}

pub fn settings_file_path(state_dir: &Path) -> PathBuf {
    state_dir.join("settings.json")
}

/// Loads GUI settings from `state_dir/settings.json` (UTF-8 BOM tolerant).
/// Returns defaults when the file is missing or malformed.
pub fn load_gui_settings(state_dir: &Path) -> GuiSettings {
    let path = settings_file_path(state_dir);
    let Ok(raw) = fs::read_to_string(&path) else {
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
