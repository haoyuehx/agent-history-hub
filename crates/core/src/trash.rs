use crate::model::{SessionSourceRef, SessionSummary};
use anyhow::{Context, Result};
use chrono::Utc;
use rusqlite::Connection;
use serde::Serialize;
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Serialize)]
struct TrashManifest<'a> {
    deleted_at: String,
    uid: &'a str,
    agent: &'a str,
    surface: &'a str,
    title: &'a str,
    source_description: String,
}

pub fn default_trash_root() -> PathBuf {
    dirs::data_local_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("agent-history-hub")
        .join("trash")
}

pub fn move_to_trash(session: &SessionSummary, trash_root: &Path) -> Result<PathBuf> {
    let stamp = Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
    let safe_id: String = session
        .raw_id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .take(48)
        .collect();
    let dest_dir = trash_root.join(format!(
        "{}_{}_{}",
        stamp,
        session.agent.label().to_lowercase(),
        safe_id
    ));
    fs::create_dir_all(&dest_dir)?;

    let source_description = match &session.source_ref {
        SessionSourceRef::File(path) => {
            if path.exists() {
                let name = path.file_name().unwrap_or_default();
                move_path(path, &dest_dir.join(name))?;
            }
            path.display().to_string()
        }
        SessionSourceRef::Directory(dir) => {
            if dir.exists() {
                let name = dir.file_name().unwrap_or_default();
                move_path(dir, &dest_dir.join(name))?;
            }
            dir.display().to_string()
        }
        SessionSourceRef::SqliteRow {
            db_path,
            row_id,
            extra_dirs,
        } => {
            if db_path.exists() {
                let conn = Connection::open(db_path)
                    .with_context(|| format!("opening sqlite db {}", db_path.display()))?;
                // Backup summary row metadata if table exists
                if let Ok(mut stmt) = conn.prepare(
                    "SELECT title, preview, workspace_uris, last_modified_time FROM conversation_summaries WHERE conversation_id = ?1",
                )
                    && let Ok(row_json) = stmt.query_row([row_id], |r| {
                        Ok(serde_json::json!({
                            "conversation_id": row_id,
                            "title": r.get::<_, String>(0).unwrap_or_default(),
                            "preview": r.get::<_, String>(1).unwrap_or_default(),
                            "workspace_uris": r.get::<_, String>(2).unwrap_or_default(),
                            "last_modified_time": r.get::<_, String>(3).unwrap_or_default(),
                        }))
                    })
                {
                    fs::write(
                        dest_dir.join("sqlite_backup.json"),
                        serde_json::to_string_pretty(&row_json)?,
                    )?;
                }
                let _ = conn.execute(
                    "DELETE FROM conversation_summaries WHERE conversation_id = ?1",
                    [row_id],
                );
                let _ = conn.execute(
                    "DELETE FROM conversations_fts WHERE conversation_id = ?1",
                    [row_id],
                );
            }
            for dir in extra_dirs {
                if dir.exists() {
                    let name = dir.file_name().unwrap_or_default();
                    move_path(dir, &dest_dir.join(name))?;
                }
            }
            format!("sqlite:{}#{}", db_path.display(), row_id)
        }
        SessionSourceRef::ExportEntry {
            file_path,
            conversation_id,
        } => {
            if file_path.exists() {
                let raw = fs::read_to_string(file_path)?;
                if let Ok(Value::Array(items)) = serde_json::from_str::<Value>(&raw) {
                    let mut kept = Vec::with_capacity(items.len());
                    let mut removed = Vec::new();
                    for item in items {
                        let id = item
                            .get("conversation_id")
                            .or_else(|| item.get("id"))
                            .and_then(|v| v.as_str())
                            .unwrap_or("");
                        if id == conversation_id {
                            removed.push(item);
                        } else {
                            kept.push(item);
                        }
                    }
                    if !removed.is_empty() {
                        fs::write(
                            dest_dir.join("removed_export_entry.json"),
                            serde_json::to_string_pretty(&removed)?,
                        )?;
                        fs::write(file_path, serde_json::to_string_pretty(&kept)?)?;
                    }
                }
            }
            format!("export:{}#{}", file_path.display(), conversation_id)
        }
    };

    let manifest = TrashManifest {
        deleted_at: Utc::now().to_rfc3339(),
        uid: &session.uid,
        agent: session.agent.label(),
        surface: session.surface.label(),
        title: &session.title,
        source_description,
    };
    fs::write(
        dest_dir.join("manifest.json"),
        serde_json::to_string_pretty(&manifest)?,
    )?;

    Ok(dest_dir)
}

fn move_path(src: &Path, dst: &Path) -> Result<()> {
    if fs::rename(src, dst).is_ok() {
        return Ok(());
    }
    if src.is_dir() {
        copy_dir_recursive(src, dst)?;
        fs::remove_dir_all(src)?;
    } else {
        fs::copy(src, dst)?;
        fs::remove_file(src)?;
    }
    Ok(())
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let target = dst.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir_recursive(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}
