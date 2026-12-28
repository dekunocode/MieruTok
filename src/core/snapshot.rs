use crate::core::models::{CombinedReport, Snapshot};
use crate::core::preset::atomic_write;
use chrono::Utc;
use std::fs;
use std::path::{Path, PathBuf};

pub fn snapshots_dir(state_dir: &Path) -> PathBuf {
    state_dir.join("snapshots")
}

pub fn save_snapshot(
    report: &CombinedReport,
    label: Option<&str>,
    state_dir: &Path,
) -> Result<(String, PathBuf), String> {
    let dir = snapshots_dir(state_dir);
    fs::create_dir_all(&dir).map_err(|e| format!("Failed to create snapshots dir: {e}"))?;

    let resolved_label = match label {
        Some(l) if !l.trim().is_empty() => sanitize_label(l),
        _ => Utc::now().format("snap-%Y%m%d-%H%M%S").to_string(),
    };

    let snap = Snapshot {
        label: resolved_label.clone(),
        created_at: report.generated_at,
        days: report.days,
        redacted: report.redacted,
        audit: report.audit.clone(),
        profile: report.profile.clone(),
    };

    let path = dir.join(format!("{resolved_label}.json"));
    let json = serde_json::to_string_pretty(&snap)
        .map_err(|e| format!("Failed to serialize snapshot: {e}"))?;
    atomic_write(&path, json.as_bytes())?;
    Ok((resolved_label, path))
}

pub fn load_snapshot(name_or_path: &str, state_dir: &Path) -> Result<Snapshot, String> {
    let direct = PathBuf::from(name_or_path);
    let path = if direct.is_file() {
        direct
    } else {
        let dir = snapshots_dir(state_dir);
        let candidate = if name_or_path.ends_with(".json") {
            dir.join(name_or_path)
        } else {
            dir.join(format!("{}.json", sanitize_label(name_or_path)))
        };
        if candidate.is_file() {
            candidate
        } else {
            return Err(format!(
                "Snapshot '{name_or_path}' not found (checked {})",
                candidate.display()
            ));
        }
    };

    let text = fs::read_to_string(&path)
        .map_err(|e| format!("Failed to read snapshot {}: {e}", path.display()))?;
    serde_json::from_str::<Snapshot>(&text)
        .map_err(|e| format!("Invalid snapshot JSON in {}: {e}", path.display()))
}

fn sanitize_label(raw: &str) -> String {
    raw.trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '-'
            }
        })
        .collect()
}
