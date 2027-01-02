pub mod audit;
pub mod compare;
pub mod health;
pub mod models;
pub mod prescribe;
pub mod preset;
pub mod profile;
pub mod redact;
pub mod settings;
pub mod simulator;
pub mod snapshot;
pub mod tokenizer;
pub mod watcher;

use crate::core::audit::run_audit;
use crate::core::models::{CombinedReport, Lang, ProfileReport};
use crate::core::prescribe::generate_prescriptions;
use crate::core::profile::run_profile;
use crate::core::redact::{redact_path, redact_text};
use chrono::Utc;
use std::path::{Path, PathBuf};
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

/// Runs only the fast fixed-cost Audit scan (Stage 1 of 2-stage streaming scan)
/// paired with an empty placeholder `ProfileReport`.
pub fn build_audit_only_report(cfg: &ScanConfig, lang: Lang) -> CombinedReport {
    let start = Instant::now();
    let audit = run_audit(cfg);
    let profile = ProfileReport::empty(cfg.days);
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

/// Merges a completed background `ProfileReport` (Stage 2) into a Stage 1 `CombinedReport`
/// and refreshes prescriptions without re-running Audit.
pub fn merge_profile_into_report(
    raw: &mut CombinedReport,
    profile: ProfileReport,
    total_elapsed_ms: u64,
    lang: Lang,
) {
    raw.profile = profile;
    raw.total_elapsed_ms = total_elapsed_ms;
    raw.generated_at = Utc::now();
    raw.prescriptions = generate_prescriptions(&raw.audit, &raw.profile, lang);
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

/// Projects an unredacted `CombinedReport` into the requested `redact` and `lang` view
/// in memory without re-scanning config files or re-parsing session logs.
pub fn project_report(
    raw: &CombinedReport,
    home_dir: Option<&Path>,
    redact: bool,
    lang: Lang,
) -> CombinedReport {
    let mut projected = raw.clone();
    projected.redacted = redact;

    if redact {
        for item in &mut projected.audit.items {
            item.path = redact_path(Path::new(&item.path), home_dir, true);
        }
        for dup in &mut projected.audit.duplicate_skills {
            for entry in &mut dup.entries {
                entry.path = redact_path(Path::new(&entry.path), home_dir, true);
            }
        }
        for long_sk in &mut projected.audit.long_description_skills {
            long_sk.path = redact_path(Path::new(&long_sk.path), home_dir, true);
        }
        for warn in &mut projected.audit.warnings {
            *warn = redact_text(warn, home_dir, true);
        }
        for sess in &mut projected.profile.worst_sessions {
            sess.path = redact_path(Path::new(&sess.path), home_dir, true);
        }
        for sess in &mut projected.profile.recent_sessions {
            sess.path = redact_path(Path::new(&sess.path), home_dir, true);
        }
    }

    projected.prescriptions = generate_prescriptions(&projected.audit, &projected.profile, lang);
    projected
}
