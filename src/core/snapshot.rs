use crate::core::models::{CombinedReport, Snapshot};
use crate::core::preset::atomic_write;
use chrono::{DateTime, Utc};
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
    let dir = snapshots_dir(state_dir);
    let Ok(entries) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut list = Vec::new();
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
        list.push(SnapshotMeta {
            label: snap.label,
            path,
            created_at: snap.created_at,
            fixed_tokens: snap.audit.total_estimated_tokens,
            lazy_potential_tokens: snap.audit.total_lazy_potential_tokens,
            cache_hit_rate: snap.profile.cache_hit_rate,
        });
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
