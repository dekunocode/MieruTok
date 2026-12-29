use crate::core::legacy_fallback_dir;
use crate::core::models::{CombinedReport, Snapshot};
use crate::core::preset::atomic_write;
use chrono::{DateTime, Utc};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct SnapshotMeta {
    pub label: String,
    pub path: PathBuf,
    pub created_at: DateTime<Utc>,
    pub fixed_tokens: u64,
    pub lazy_potential_tokens: u64,
    pub cache_hit_rate: f64,
}

pub fn snapshots_dir(state_dir: &Path) -> PathBuf {
    state_dir.join("snapshots")
}

pub fn list_snapshots(state_dir: &Path) -> Vec<SnapshotMeta> {
    let mut list = Vec::new();
    let mut seen_labels = HashSet::new();

    let mut dirs_to_scan = vec![snapshots_dir(state_dir)];
    if let Some(legacy) = legacy_fallback_dir(state_dir) {
        dirs_to_scan.push(snapshots_dir(&legacy));
    }

    for dir in dirs_to_scan {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
            if !ext.eq_ignore_ascii_case("json") {
                continue;
            }
            let Ok(text) = fs::read_to_string(&path) else {
                continue;
            };
            let Ok(snap) = serde_json::from_str::<Snapshot>(&text) else {
                continue;
            };
            if seen_labels.insert(snap.label.clone()) {
                list.push(SnapshotMeta {
                    label: snap.label,
                    path,
                    created_at: snap.created_at,
                    fixed_tokens: snap.audit.total_estimated_tokens,
                    lazy_potential_tokens: snap.audit.total_lazy_potential_tokens,
                    cache_hit_rate: snap.profile.cache_hit_rate,
                });
            }
        }
    }
    list.sort_by(|a, b| {
        b.created_at
            .cmp(&a.created_at)
            .then_with(|| a.label.cmp(&b.label))
    });
    list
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
        let filename = if name_or_path.ends_with(".json") {
            name_or_path.to_string()
        } else {
            format!("{}.json", sanitize_label(name_or_path))
        };
        let candidate = snapshots_dir(state_dir).join(&filename);
        if candidate.is_file() {
            candidate
        } else if let Some(legacy_cand) = legacy_fallback_dir(state_dir)
            .map(|l| snapshots_dir(&l).join(&filename))
            .filter(|p| p.is_file())
        {
            legacy_cand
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
