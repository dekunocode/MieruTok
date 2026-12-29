pub mod audit;
pub mod compare;
pub mod models;
pub mod prescribe;
pub mod preset;
pub mod profile;
pub mod redact;
pub mod settings;
pub mod snapshot;
pub mod tokenizer;

use crate::core::audit::run_audit;
use crate::core::models::{CombinedReport, Lang};
use crate::core::prescribe::generate_prescriptions;
use crate::core::profile::run_profile;
use chrono::Utc;
use std::path::PathBuf;
use std::time::Instant;

/// Configuration for scanning local agent configs and session logs.
#[derive(Debug, Clone)]
pub struct ScanConfig {
    pub home_dir: Option<PathBuf>,
    pub gemini_dir: Option<PathBuf>,
    pub agents_dir: Option<PathBuf>,
    pub orca_sessions_dir: Option<PathBuf>,
    pub codex_dir: Option<PathBuf>,
    pub claude_dir: Option<PathBuf>,
    pub state_dir: Option<PathBuf>,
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
            state_dir: Some(default_state_dir()),
            redact,
            days,
        }
    }
}

/// Resolves the default MieruTok state directory (~/.config/mierutok or OS config dir).
pub fn default_state_dir() -> PathBuf {
    dirs::home_dir()
        .map(|h| h.join(".config").join("mierutok"))
        .or_else(|| dirs::config_dir().map(|c| c.join("mierutok")))
        .unwrap_or_else(|| PathBuf::from(".mierutok"))
}

/// Resolves the legacy pre-rename TokenLens state directory (~/.config/tokenlens) for read-only fallback.
pub fn legacy_state_dir() -> Option<PathBuf> {
    dirs::home_dir()
        .map(|h| h.join(".config").join("tokenlens"))
        .or_else(|| dirs::config_dir().map(|c| c.join("tokenlens")))
}

/// Returns the legacy state directory when using the default state directory and the legacy folder exists.
/// Custom `--state-dir` overrides (including tests) never fall back to the user's real legacy directory.
pub fn legacy_fallback_dir(state_dir: &std::path::Path) -> Option<PathBuf> {
    if state_dir == default_state_dir() {
        legacy_state_dir().filter(|p| p.is_dir())
    } else {
        None
    }
}

/// Runs audit + profile + diet prescriptions and bundles them into a CombinedReport.
pub fn build_combined_report(cfg: &ScanConfig, lang: Lang) -> CombinedReport {
    let start = Instant::now();
    let audit = run_audit(cfg);
    let profile = run_profile(cfg);
    let prescriptions = generate_prescriptions(&audit, &profile, lang);
    CombinedReport {
        generated_at: Utc::now(),
        days: cfg.days,
        redacted: cfg.redact,
        audit,
        profile,
        prescriptions,
        total_elapsed_ms: start.elapsed().as_millis() as u64,
    }
}
