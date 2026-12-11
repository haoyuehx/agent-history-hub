use super::{
    AgentAdapter, extract_text_from_value, file_mtime_utc, make_preview, parse_timestamp_str,
    read_jsonl_lines,
};
use crate::model::{AgentKind, Message, MessageRole, SessionSourceRef, SessionSummary, SurfaceKind};
use anyhow::Result;
use serde_json::Value;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

pub struct CodexAdapter {
    sessions_dir: PathBuf,
}

impl CodexAdapter {
    pub fn default_path() -> Self {
        let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
        Self {
            sessions_dir: home.join(".codex").join("sessions"),
        }
    }

    pub fn with_dir(sessions_dir: PathBuf) -> Self {
        Self { sessions_dir }
    }
}

impl AgentAdapter for CodexAdapter {
    fn discover_sessions(&self) -> Result<Vec<SessionSummary>> {
        if !self.sessions_dir.exists() {
            return Ok(Vec::new());
        }

        let mut sessions = Vec::new();
        for entry in WalkDir::new(&self.sessions_dir)
            .into_iter()
            .filter_map(|e| e.ok())
        {
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) != Some("jsonl") {
                continue;
            }
            if let Ok(summary) = parse_codex_summary(path) {
                sessions.push(summary);
            }
        }
        Ok(sessions)
    }

    fn load_messages(&self, session: &SessionSummary) -> Result<Vec<Message>> {
        let SessionSourceRef::File(path) = &session.source_ref else {
            return Ok(Vec::new());
        };
        let rows = read_jsonl_lines(path)?;
        let mut messages = Vec::new();

        for row in rows {
            let row_type = row.get("type").and_then(|v| v.as_str()).unwrap_or("");
            let ts = row
                .get("timestamp")
                .and_then(|v| v.as_str())
                .and_then(parse_timestamp_str);
            let Some(payload) = row.get("payload") else {
                continue;
            };

            if row_type == "response_item" {
                let item_type = payload.get("type").and_then(|v| v.as_str()).unwrap_or("");
                if item_type != "message" {
                    continue;
                }
                let role_str = payload.get("role").and_then(|v| v.as_str()).unwrap_or("");
                let role = match role_str {
                    "user" => MessageRole::User,
                    "assistant" => MessageRole::Assistant,
                    "developer" | "system" => MessageRole::System,
                    _ => continue,
                };
                if let Some(content) = payload.get("content") {
                    let text = extract_text_from_value(content);
                    if !text.trim().is_empty() {
                        messages.push(Message {
                            role,
                            text,
                            timestamp: ts,
                        });
                    }
                }
            } else if row_type == "event_msg" {
                let ev_type = payload.get("type").and_then(|v| v.as_str()).unwrap_or("");
                if ev_type == "user_message" {
                    if let Some(msg) = payload.get("message").and_then(|v| v.as_str())
                        && !msg.trim().is_empty()
                    {
                        messages.push(Message {
                            role: MessageRole::User,
                            text: msg.to_string(),
                            timestamp: ts,
                        });
                    }
                } else if ev_type == "agent_message"
                    && let Some(msg) = payload.get("message").and_then(|v| v.as_str())
                    && !msg.trim().is_empty()
                {
                    messages.push(Message {
                        role: MessageRole::Assistant,
                        text: msg.to_string(),
                        timestamp: ts,
                    });
                }
            }
        }

        Ok(messages)
    }
}

fn parse_codex_summary(path: &Path) -> Result<SessionSummary> {
    let rows = read_jsonl_lines(path)?;
    let mut raw_id = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("unknown")
        .to_string();
    let mut workspace = None;
    let mut surface = SurfaceKind::Cli;
    let mut updated_at = file_mtime_utc(path);
    let mut first_user_text: Option<String> = None;
    let mut message_count = 0usize;

    for row in &rows {
        let row_type = row.get("type").and_then(|v| v.as_str()).unwrap_or("");
        if let Some(ts) = row
            .get("timestamp")
            .and_then(|v| v.as_str())
            .and_then(parse_timestamp_str)
        {
            updated_at = Some(ts);
        }
        let Some(payload) = row.get("payload") else {
            continue;
        };

        if row_type == "session_meta" {
            if let Some(id) = payload.get("id").and_then(|v| v.as_str()) {
                raw_id = id.to_string();
            }
            if let Some(cwd) = payload.get("cwd").and_then(|v| v.as_str()) {
                workspace = Some(cwd.to_string());
            }
            if let Some(orig) = payload.get("originator").and_then(|v| v.as_str()) {
                if orig.contains("vscode") || orig.contains("cursor") || orig.contains("ide") {
                    surface = SurfaceKind::Ide;
                } else if orig.contains("desktop") {
                    surface = SurfaceKind::Desktop;
                }
            }
        } else if row_type == "response_item" {
            let item_type = payload.get("type").and_then(|v| v.as_str()).unwrap_or("");
            if item_type == "message" {
                let role = payload.get("role").and_then(|v| v.as_str()).unwrap_or("");
                if role == "user" || role == "assistant" {
                    message_count += 1;
                }
                if role == "user"
                    && first_user_text.is_none()
                    && let Some(content) = payload.get("content")
                {
                    let txt = extract_codex_user_prompt(content);
                    if !txt.is_empty() {
                        first_user_text = Some(txt);
                    }
                }
            }
        } else if row_type == "event_msg" {
            let ev_type = payload.get("type").and_then(|v| v.as_str()).unwrap_or("");
            if ev_type == "user_message" {
                message_count += 1;
                if first_user_text.is_none()
                    && let Some(msg) = payload.get("message").and_then(|v| v.as_str())
                    && !msg.trim().is_empty()
                {
                    first_user_text = Some(msg.to_string());
                }
            } else if ev_type == "agent_message" {
                message_count += 1;
            }
        }
    }

    let preview_src = first_user_text.as_deref().unwrap_or("Codex session");
    let title = make_preview(preview_src, 64);
    let preview = make_preview(preview_src, 120);

    Ok(SessionSummary {
        uid: format!("codex:{}:{}", surface.label(), raw_id),
        raw_id,
        agent: AgentKind::Codex,
        surface,
        title,
        preview,
        workspace,
        updated_at,
        message_count,
        source_ref: SessionSourceRef::File(path.to_path_buf()),
    })
}

fn extract_codex_user_prompt(content: &Value) -> String {
    let raw = extract_text_from_value(content);
    // Skip injected AGENTS.md / environment_context blocks when picking a short title
    if let Some(idx) = raw.find("## My request for Codex:") {
        let rest = raw[idx + "## My request for Codex:".len()..].trim();
        if !rest.is_empty() {
            return rest.to_string();
        }
    }
    if raw.trim_start().starts_with("# AGENTS.md") || raw.trim_start().starts_with("<environment_context>") {
        return String::new();
    }
    raw
}
