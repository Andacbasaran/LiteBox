use crate::config::{ensure_project_dirs, slugify, ProjectConfig};
use crate::services::db_io::{db_dump, db_import};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SnapshotInfo {
    pub id: String,
    pub filename: String,
    pub path: String,
    pub engine: String,
    pub label: String,
    pub size_bytes: u64,
    pub created_unix: u64,
}

fn pick_snapshot_engine(project: &ProjectConfig, engine: Option<&str>) -> Result<String> {
    if let Some(raw) = engine {
        let lower = raw.trim().to_ascii_lowercase();
        if lower == "mysql" && project.mysql.enabled {
            return Ok("mysql".to_string());
        }
        if (lower == "postgres" || lower == "pgsql") && project.postgres.enabled {
            return Ok("postgres".to_string());
        }
        bail!("Engine '{}' is not enabled for project '{}'", raw, project.name);
    }
    if project.mysql.enabled {
        Ok("mysql".to_string())
    } else if project.postgres.enabled {
        Ok("postgres".to_string())
    } else {
        bail!("Project '{}' has neither MySQL nor PostgreSQL enabled", project.name)
    }
}

pub fn create_snapshot(
    project: &ProjectConfig,
    label: Option<&str>,
    engine: Option<&str>,
) -> Result<SnapshotInfo> {
    let dirs = ensure_project_dirs(&project.id)?;
    let chosen_engine = pick_snapshot_engine(project, engine)?;
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let clean_label = label
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(slugify)
        .unwrap_or_else(|| "snapshot".to_string());

    let filename = format!("{}__{}__{}.sql.gz", ts, chosen_engine, clean_label);
    let out_path = dirs.snapshots_dir.join(&filename);
    let dumped = db_dump(project, &out_path, Some(&chosen_engine))?;
    let size_bytes = fs::metadata(&dumped).map(|m| m.len()).unwrap_or(0);

    Ok(SnapshotInfo {
        id: filename.clone(),
        filename,
        path: dumped,
        engine: chosen_engine,
        label: clean_label,
        size_bytes,
        created_unix: ts,
    })
}

pub fn list_snapshots(project: &ProjectConfig) -> Result<Vec<SnapshotInfo>> {
    let dirs = ensure_project_dirs(&project.id)?;
    let mut items = Vec::new();
    let Ok(entries) = fs::read_dir(&dirs.snapshots_dir) else {
        return Ok(items);
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let fname = entry.file_name().to_string_lossy().to_string();
        if !fname.ends_with(".sql.gz") && !fname.ends_with(".sql") {
            continue;
        }
        let stem = fname
            .trim_end_matches(".sql.gz")
            .trim_end_matches(".sql");
        let parts: Vec<&str> = stem.split("__").collect();
        let (created_unix, engine, label) = if parts.len() >= 3 {
            (
                parts[0].parse::<u64>().unwrap_or(0),
                parts[1].to_string(),
                parts[2..].join("__"),
            )
        } else {
            let modified = entry
                .metadata()
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0);
            (modified, "mysql".to_string(), stem.to_string())
        };
        let size_bytes = entry.metadata().map(|m| m.len()).unwrap_or(0);
        items.push(SnapshotInfo {
            id: fname.clone(),
            filename: fname,
            path: path.to_string_lossy().to_string(),
            engine,
            label,
            size_bytes,
            created_unix,
        });
    }
    items.sort_by_key(|a| std::cmp::Reverse(a.created_unix));
    Ok(items)
}

fn resolve_snapshot_path(project: &ProjectConfig, snapshot_id: &str) -> Result<(PathBuf, Option<String>)> {
    if snapshot_id.contains('/') || snapshot_id.contains('\\') || snapshot_id.contains("..") {
        bail!("Invalid snapshot identifier: {}", snapshot_id);
    }
    let dirs = ensure_project_dirs(&project.id)?;
    let candidate = dirs.snapshots_dir.join(snapshot_id);
    if !candidate.is_file() {
        bail!("Snapshot '{}' not found for project '{}'", snapshot_id, project.name);
    }
    let stem = snapshot_id
        .trim_end_matches(".sql.gz")
        .trim_end_matches(".sql");
    let parts: Vec<&str> = stem.split("__").collect();
    let detected_engine = if parts.len() >= 3 {
        Some(parts[1].to_string())
    } else {
        None
    };
    Ok((candidate, detected_engine))
}

pub fn restore_snapshot(project: &ProjectConfig, snapshot_id: &str) -> Result<()> {
    let (path, detected_engine) = resolve_snapshot_path(project, snapshot_id)?;
    let _ = db_import(project, &path, detected_engine.as_deref())
        .with_context(|| format!("Failed to restore snapshot '{}'", snapshot_id))?;
    Ok(())
}

pub fn delete_snapshot(project: &ProjectConfig, snapshot_id: &str) -> Result<()> {
    let (path, _) = resolve_snapshot_path(project, snapshot_id)?;
    fs::remove_file(&path)
        .with_context(|| format!("Failed to delete snapshot '{}'", snapshot_id))?;
    Ok(())
}
