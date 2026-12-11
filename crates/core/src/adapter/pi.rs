use super::{
    AgentAdapter, extract_text_from_value, file_mtime_utc, make_preview, parse_timestamp_str,
    parse_timestamp_val, read_jsonl_lines,
};
use crate::model::{AgentKind, Message, MessageRole, SessionSourceRef, SessionSummary, SurfaceKind};
use anyhow::Result;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

pub struct PiAdapter {
    sessions_dir: PathBuf,
}

impl PiAdapter {
    pub fn default_path() -> Self {
        let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
        Self {
            sessions_dir: home.join(".pi").join("agent").join("sessions"),
        }
    }

    pub fn with_dir(sessions_dir: PathBuf) -> Self {
        Self { sessions_dir }
    }
}

impl AgentAdapter for PiAdapter {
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
            if let Ok(summary) = parse_pi_summary(path) {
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
            if row.get("type").and_then(|v| v.as_str()) != Some("message") {
                continue;
            }
            let Some(msg) = row.get("message") else {
                continue;
            };
            let role_str = msg.get("role").and_then(|v| v.as_str()).unwrap_or("");
            let role = match role_str {
                "user" => MessageRole::User,
                "assistant" => MessageRole::Assistant,
                "toolResult" | "tool" => MessageRole::Tool,
                "system" => MessageRole::System,
                _ => continue,
            };
            let ts = msg
                .get("timestamp")
                .and_then(parse_timestamp_val)
                .or_else(|| {
                    row.get("timestamp")
                        .and_then(|v| v.as_str())
                        .and_then(parse_timestamp_str)
                });
            if let Some(content) = msg.get("content") {
                let text = extract_text_from_value(content);
                if !text.trim().is_empty() {
                    messages.push(Message {
                        role,
                        text,
                        timestamp: ts,
                    });
                }
            }
        }
        Ok(messages)
    }
}

fn parse_pi_summary(path: &Path) -> Result<SessionSummary> {
    let rows = read_jsonl_lines(path)?;
    let mut raw_id = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("unknown")
        .to_string();
    let mut workspace = None;
    let mut updated_at = file_mtime_utc(path);
    let mut first_user_text = None;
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

        if row_type == "session" {
            if let Some(id) = row.get("id").and_then(|v| v.as_str()) {
                raw_id = id.to_string();
            }
            if let Some(cwd) = row.get("cwd").and_then(|v| v.as_str()) {
                workspace = Some(cwd.to_string());
            }
        } else if row_type == "message"
            && let Some(msg) = row.get("message")
        {
            let role = msg.get("role").and_then(|v| v.as_str()).unwrap_or("");
            if role == "user" || role == "assistant" {
                message_count += 1;
            }
            if role == "user"
                && first_user_text.is_none()
                && let Some(content) = msg.get("content")
            {
                let txt = extract_text_from_value(content);
                if !txt.trim().is_empty() {
                    first_user_text = Some(txt);
                }
            }
        }
    }

    let preview_src = first_user_text.as_deref().unwrap_or("Pi session");
    Ok(SessionSummary {
        uid: format!("pi:TUI:{}", raw_id),
        raw_id,
        agent: AgentKind::Pi,
        surface: SurfaceKind::Tui,
        title: make_preview(preview_src, 64),
        preview: make_preview(preview_src, 120),
        workspace,
        updated_at,
        message_count,
        source_ref: SessionSourceRef::File(path.to_path_buf()),
    })
}
