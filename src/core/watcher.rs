use crate::core::ScanConfig;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;
use walkdir::WalkDir;

/// Lightweight mtime + file-size fingerprint of local agent configuration files.
/// Used to detect external config edits without keeping OS watcher handles open.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConfigFingerprint {
    pub entries: BTreeMap<PathBuf, (u64, u128)>,
}

impl ConfigFingerprint {
    /// Captures the current configuration file fingerprint for all tracked agent paths.
    pub fn capture(cfg: &ScanConfig) -> Self {
        let mut entries = BTreeMap::new();

        if let Some(gemini_dir) = &cfg.gemini_dir {
            record_file(&gemini_dir.join("GEMINI.md"), &mut entries);
            let config_dir = gemini_dir.join("config");
            record_file(&config_dir.join("config.json"), &mut entries);
            record_dir_files(&config_dir.join("rules"), 3, &mut entries);
            record_dir_files(&config_dir.join("skills"), 3, &mut entries);
            record_dir_files(&config_dir.join("plugins"), 3, &mut entries);
            record_file(
                &gemini_dir.join("antigravity").join("mcp_config.json"),
                &mut entries,
            );
            record_dir_files(&gemini_dir.join("antigravity").join("mcp"), 2, &mut entries);
        }

        if let Some(agents_dir) = &cfg.agents_dir {
            record_dir_files(&agents_dir.join("skills"), 3, &mut entries);
            record_dir_files(&agents_dir.join("rules"), 3, &mut entries);
        }

        if let Some(codex_dir) = &cfg.codex_dir {
            record_file(&codex_dir.join("AGENTS.md"), &mut entries);
            record_file(&codex_dir.join("config.toml"), &mut entries);
            record_dir_files(&codex_dir.join("skills"), 3, &mut entries);
        }

        if let Some(claude_dir) = &cfg.claude_dir {
            record_file(&claude_dir.join("CLAUDE.md"), &mut entries);
            record_file(&claude_dir.join("settings.json"), &mut entries);
            record_dir_files(&claude_dir.join("skills"), 3, &mut entries);
        }

        if let Some(state_dir) = &cfg.state_dir {
            record_file(&state_dir.join("presets.toml"), &mut entries);
            record_file(&state_dir.join("mcp-stash.json"), &mut entries);
        }

        Self { entries }
    }

    /// Returns a list of changed / added / removed filenames (basenames only, safe for display).
    pub fn changed_names(&self, newer: &ConfigFingerprint) -> Vec<String> {
        let mut names = Vec::new();
        for (path, meta) in &newer.entries {
            if self.entries.get(path) != Some(meta) {
                push_unique_name(&mut names, path);
            }
        }
        for path in self.entries.keys() {
            if !newer.entries.contains_key(path) {
                push_unique_name(&mut names, path);
            }
        }
        names
    }
}

fn push_unique_name(out: &mut Vec<String>, path: &Path) {
    let label = path
        .file_name()
        .and_then(|n| n.to_str())
        .map(|s| s.to_string())
        .unwrap_or_else(|| path.display().to_string());
    if !out.iter().any(|existing| existing == &label) {
        out.push(label);
    }
}

fn record_file(path: &Path, entries: &mut BTreeMap<PathBuf, (u64, u128)>) {
    if let Ok(meta) = fs::metadata(path)
        && meta.is_file()
    {
        let mtime = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        entries.insert(path.to_path_buf(), (meta.len(), mtime));
    }
}

fn record_dir_files(dir: &Path, max_depth: usize, entries: &mut BTreeMap<PathBuf, (u64, u128)>) {
    if !dir.is_dir() {
        return;
    }
    for entry in WalkDir::new(dir)
        .max_depth(max_depth)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| {
            if e.depth() == 0 {
                return true;
            }
            let name = e.file_name().to_string_lossy();
            !matches!(name.as_ref(), ".git" | "node_modules" | "target" | ".venv")
        })
        .flatten()
    {
        if entry.file_type().is_file() {
            let p = entry.path();
            if let Ok(meta) = entry.metadata() {
                let mtime = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_nanos())
                    .unwrap_or(0);
                entries.insert(p.to_path_buf(), (meta.len(), mtime));
            }
        }
    }
}
