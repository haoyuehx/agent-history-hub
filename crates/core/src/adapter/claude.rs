use super::{
    AgentAdapter, extract_text_from_value, file_mtime_utc, make_preview, parse_timestamp_str,
    read_jsonl_lines,
};
use crate::model::{AgentKind, Message, MessageRole, SessionSourceRef, SessionSummary, SurfaceKind};
use anyhow::Result;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

pub struct ClaudeAdapter {
    projects_dir: PathBuf,
}

impl ClaudeAdapter {
    pub fn default_path() -> Self {
        let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
        Self {
            projects_dir: home.join(".claude").join("projects"),
        }
    }
}

impl AgentAdapter for ClaudeAdapter {
    fn discover_sessions(&self) -> Result<Vec<SessionSummary>> {
        if !self.projects_dir.exists() {
            return Ok(Vec::new());
        }
        let mut sessions = Vec::new();
        for entry in WalkDir::new(&self.projects_dir)
            .into_iter()
            .filter_map(|e| e.ok())
        {
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) != Some("jsonl") {
                continue;
            }
            if let Ok(summary) = parse_claude_summary(path) {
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
            let kind = row.get("type").and_then(|v| v.as_str()).unwrap_or("");
            let role = match kind {
                "user" => MessageRole::User,
                "assistant" => MessageRole::Assistant,
                _ => continue,
            };
            let ts = row
                .get("timestamp")
                .and_then(|v| v.as_str())
                .and_then(parse_timestamp_str);
            if let Some(content) = row.get("message").and_then(|m| m.get("content")) {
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

fn parse_claude_summary(path: &Path) -> Result<SessionSummary> {
    let rows = read_jsonl_lines(path)?;
    let raw_id = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("unknown")
        .to_string();
    let mut workspace = None;
    let mut updated_at = file_mtime_utc(path);
    let mut first_user = None;
    let mut count = 0usize;

    for row in &rows {
        if workspace.is_none()
            && let Some(cwd) = row.get("cwd").and_then(|v| v.as_str())
        {
            workspace = Some(cwd.to_string());
        }
        if let Some(ts) = row
            .get("timestamp")
            .and_then(|v| v.as_str())
            .and_then(parse_timestamp_str)
        {
            updated_at = Some(ts);
        }
        let kind = row.get("type").and_then(|v| v.as_str()).unwrap_or("");
        if kind == "user" || kind == "assistant" {
            count += 1;
        }
        if kind == "user"
            && first_user.is_none()
            && let Some(content) = row.get("message").and_then(|m| m.get("content"))
        {
            let txt = extract_text_from_value(content);
            if !txt.trim().is_empty() {
                first_user = Some(txt);
            }
        }
    }

    let preview_src = first_user.as_deref().unwrap_or("Claude Code session");
    Ok(SessionSummary {
        uid: format!("claude:CLI:{}", raw_id),
        raw_id,
        agent: AgentKind::ClaudeCode,
        surface: SurfaceKind::Cli,
        title: make_preview(preview_src, 64),
        preview: make_preview(preview_src, 120),
        workspace,
        updated_at,
        message_count: count,
        source_ref: SessionSourceRef::File(path.to_path_buf()),
    })
}
