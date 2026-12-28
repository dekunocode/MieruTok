pub mod audit;
pub mod models;
pub mod prescribe;
pub mod profile;
pub mod redact;
pub mod tokenizer;

use std::path::PathBuf;

/// Configuration for scanning local agent configs and session logs.
#[derive(Debug, Clone)]
pub struct ScanConfig {
    pub home_dir: Option<PathBuf>,
    pub gemini_dir: Option<PathBuf>,
    pub agents_dir: Option<PathBuf>,
    pub orca_sessions_dir: Option<PathBuf>,
    pub codex_dir: Option<PathBuf>,
    pub claude_dir: Option<PathBuf>,
    pub redact: bool,
    pub days: u32,
}

impl ScanConfig {
    /// Auto-detects standard local directories for Antigravity, Orca, Codex, and Claude Code.
    pub fn detect(days: u32, redact: bool) -> Self {
        let home_dir = dirs::home_dir();
        let gemini_dir = home_dir.as_ref().map(|h| h.join(".gemini"));
        let agents_dir = home_dir.as_ref().map(|h| h.join(".agents"));
        let codex_dir = home_dir.as_ref().map(|h| h.join(".codex"));
        let claude_dir = home_dir.as_ref().map(|h| h.join(".claude"));
        let orca_sessions_dir = dirs::config_dir()
            .map(|c| c.join("orca").join("agy-sessions"))
            .or_else(|| {
                home_dir
                    .as_ref()
                    .map(|h| h.join("AppData").join("Roaming").join("orca").join("agy-sessions"))
            });

        Self {
            home_dir,
            gemini_dir,
            agents_dir,
            orca_sessions_dir,
            codex_dir,
            claude_dir,
            redact,
            days,
        }
    }
}
