use super::{
    AgentAdapter, file_mtime_utc, make_preview, parse_timestamp_str, read_jsonl_lines,
};
use crate::model::{AgentKind, Message, MessageRole, SessionSourceRef, SessionSummary, SurfaceKind};
use anyhow::Result;
use rusqlite::{Connection, OpenFlags};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub struct AntigravityAdapter {
    roots: Vec<(PathBuf, SurfaceKind)>,
}

impl AntigravityAdapter {
    pub fn default_paths() -> Self {
        let gemini_dir = dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".gemini");
        Self {
            roots: vec![
                (gemini_dir.join("antigravity"), SurfaceKind::Desktop),
                (gemini_dir.join("antigravity-cli"), SurfaceKind::Cli),
                (gemini_dir.join("antigravity-ide"), SurfaceKind::Ide),
            ],
        }
    }

    pub fn with_roots(roots: Vec<(PathBuf, SurfaceKind)>) -> Self {
        Self { roots }
    }
}

impl AgentAdapter for AntigravityAdapter {
    fn discover_sessions(&self) -> Result<Vec<SessionSummary>> {
        let mut sessions = Vec::new();

        for (root, surface) in &self.roots {
            if !root.exists() {
                continue;
            }
            let mut by_id: HashMap<String, SessionSummary> = HashMap::new();
            let db_path = root.join("conversation_summaries.db");

            if db_path.exists()
                && let Ok(conn) =
                    Connection::open_with_flags(&db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
                && let Ok(mut stmt) = conn.prepare(
                    "SELECT conversation_id, title, preview, step_count, last_modified_time, workspace_uris
                     FROM conversation_summaries",
                )
            {
                let rows = stmt.query_map([], |row| {
                    let id: String = row.get(0)?;
                    let title: String = row.get(1)?;
                    let preview: String = row.get(2)?;
                    let step_count: i64 = row.get(3)?;
                    let last_mod: String = row.get(4)?;
                    let workspaces: String = row.get(5)?;
                    Ok((id, title, preview, step_count, last_mod, workspaces))
                });

                if let Ok(iter) = rows {
                    for item in iter.flatten() {
                        let (id, title, preview, step_count, last_mod, workspaces) = item;
                        let brain_dir = root.join("brain").join(&id);
                        let mut extra_dirs = Vec::new();
                        if brain_dir.exists() {
                            extra_dirs.push(brain_dir);
                        }
                        let workspace = parse_workspace_uris(&workspaces);
                        let display_title = if title.trim().is_empty() {
                            make_preview(&preview, 64)
                        } else {
                            title
                        };
                        by_id.insert(
                            id.clone(),
                            SessionSummary {
                                uid: format!("antigravity:{}:{}", surface.label(), id),
                                raw_id: id,
                                agent: AgentKind::Antigravity,
                                surface: *surface,
                                title: display_title,
                                preview: make_preview(&preview, 120),
                                workspace,
                                updated_at: parse_timestamp_str(&last_mod),
                                message_count: step_count.max(0) as usize,
                                source_ref: SessionSourceRef::SqliteRow {
                                    db_path: db_path.clone(),
                                    row_id: String::new(), // populated below
                                    extra_dirs,
                                },
                            },
                        );
                    }
                }
            }

            // Fix row_id for sqlite entries
            for (id, s) in &mut by_id {
                if let SessionSourceRef::SqliteRow { row_id, .. } = &mut s.source_ref {
                    *row_id = id.clone();
                }
            }

            // Also scan brain/*/transcript.jsonl for sessions not in SQLite (e.g. antigravity-cli)
            let brain_root = root.join("brain");
            if brain_root.exists()
                && let Ok(entries) = std::fs::read_dir(&brain_root)
            {
                for entry in entries.flatten() {
                    let dir = entry.path();
                    if !dir.is_dir() {
                        continue;
                    }
                    let id = entry.file_name().to_string_lossy().to_string();
                    if by_id.contains_key(&id) {
                        continue;
                    }
                    let transcript = dir
                        .join(".system_generated")
                        .join("logs")
                        .join("transcript.jsonl");
                    if transcript.exists()
                        && let Ok(summary) =
                            parse_antigravity_transcript_summary(&id, *surface, &dir, &transcript)
                    {
                        by_id.insert(id, summary);
                    }
                }
            }

            sessions.extend(by_id.into_values());
        }

        Ok(sessions)
    }

    fn load_messages(&self, session: &SessionSummary) -> Result<Vec<Message>> {
        // Prefer transcript.jsonl if available in brain/<id>/
        let transcript_path = match &session.source_ref {
            SessionSourceRef::Directory(dir) => Some(
                dir.join(".system_generated")
                    .join("logs")
                    .join("transcript.jsonl"),
            ),
            SessionSourceRef::SqliteRow { extra_dirs, .. } => extra_dirs.first().map(|dir| {
                dir.join(".system_generated")
                    .join("logs")
                    .join("transcript.jsonl")
            }),
            _ => None,
        };

        if let Some(tp) = transcript_path
            && tp.exists()
        {
            return load_transcript_messages(&tp);
        }

        // Fallback: load from conversations_fts in conversation_summaries.db
        if let SessionSourceRef::SqliteRow {
            db_path, row_id, ..
        } = &session.source_ref
            && db_path.exists()
        {
            let conn = Connection::open_with_flags(db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
            let mut stmt = conn.prepare(
                "SELECT user_body, agent_body FROM conversations_fts WHERE conversation_id = ?1 ORDER BY chunk_index ASC",
            )?;
            let mut messages = Vec::new();
            let rows = stmt.query_map([row_id], |row| {
                let u: String = row.get(0)?;
                let a: String = row.get(1)?;
                Ok((u, a))
            })?;
            for (u, a) in rows.flatten() {
                if !u.trim().is_empty() {
                    messages.push(Message {
                        role: MessageRole::User,
                        text: u,
                        timestamp: session.updated_at,
                    });
                }
                if !a.trim().is_empty() {
                    messages.push(Message {
                        role: MessageRole::Assistant,
                        text: a,
                        timestamp: session.updated_at,
                    });
                }
            }
            return Ok(messages);
        }

        Ok(Vec::new())
    }
}

fn parse_workspace_uris(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "[]" {
        return None;
    }
    if let Ok(arr) = serde_json::from_str::<Vec<String>>(trimmed) {
        return arr
            .into_iter()
            .next()
            .map(|u| u.strip_prefix("file://").unwrap_or(&u).to_string());
    }
    Some(trimmed.to_string())
}

fn parse_antigravity_transcript_summary(
    id: &str,
    surface: SurfaceKind,
    brain_dir: &Path,
    transcript: &Path,
) -> Result<SessionSummary> {
    let rows = read_jsonl_lines(transcript)?;
    let mut first_user = None;
    let mut updated_at = file_mtime_utc(transcript);
    let mut count = 0usize;

    for row in &rows {
        let kind = row.get("type").and_then(|v| v.as_str()).unwrap_or("");
        if let Some(ts) = row
            .get("created_at")
            .and_then(|v| v.as_str())
            .and_then(parse_timestamp_str)
        {
            updated_at = Some(ts);
        }
        if kind == "USER_INPUT" {
            count += 1;
            if first_user.is_none()
                && let Some(content) = row.get("content").and_then(|v| v.as_str())
            {
                let cleaned = content
                    .replace("<USER_REQUEST>", "")
                    .replace("</USER_REQUEST>", "")
                    .trim()
                    .to_string();
                if !cleaned.is_empty() {
                    first_user = Some(cleaned);
                }
            }
        } else if kind == "PLANNER_RESPONSE" {
            count += 1;
        }
    }

    let preview_src = first_user.as_deref().unwrap_or("Antigravity session");
    Ok(SessionSummary {
        uid: format!("antigravity:{}:{}", surface.label(), id),
        raw_id: id.to_string(),
        agent: AgentKind::Antigravity,
        surface,
        title: make_preview(preview_src, 64),
        preview: make_preview(preview_src, 120),
        workspace: None,
        updated_at,
        message_count: count,
        source_ref: SessionSourceRef::Directory(brain_dir.to_path_buf()),
    })
}

fn load_transcript_messages(path: &Path) -> Result<Vec<Message>> {
    let rows = read_jsonl_lines(path)?;
    let mut messages = Vec::new();
    for row in rows {
        let kind = row.get("type").and_then(|v| v.as_str()).unwrap_or("");
        let ts = row
            .get("created_at")
            .and_then(|v| v.as_str())
            .and_then(parse_timestamp_str);
        match kind {
            "USER_INPUT" => {
                if let Some(c) = row.get("content").and_then(|v| v.as_str()) {
                    let cleaned = c
                        .replace("<USER_REQUEST>", "")
                        .replace("</USER_REQUEST>", "")
                        .trim()
                        .to_string();
                    if !cleaned.is_empty() {
                        messages.push(Message {
                            role: MessageRole::User,
                            text: cleaned,
                            timestamp: ts,
                        });
                    }
                }
            }
            "PLANNER_RESPONSE" => {
                if let Some(c) = row.get("content").and_then(|v| v.as_str())
                    && !c.trim().is_empty()
                {
                    messages.push(Message {
                        role: MessageRole::Assistant,
                        text: c.trim().to_string(),
                        timestamp: ts,
                    });
                } else if let Some(calls) = row.get("tool_calls").and_then(|v| v.as_array())
                    && !calls.is_empty()
                {
                    let names: Vec<&str> = calls
                        .iter()
                        .filter_map(|c| c.get("name").and_then(|n| n.as_str()))
                        .collect();
                    if !names.is_empty() {
                        messages.push(Message {
                            role: MessageRole::Tool,
                            text: format!("[Tool calls: {}]", names.join(", ")),
                            timestamp: ts,
                        });
                    }
                }
            }
            "GENERIC" => {
                if let Some(c) = row.get("content").and_then(|v| v.as_str())
                    && !c.trim().is_empty()
                {
                    messages.push(Message {
                        role: MessageRole::Tool,
                        text: c.trim().to_string(),
                        timestamp: ts,
                    });
                }
            }
            _ => {}
        }
    }
    Ok(messages)
}
