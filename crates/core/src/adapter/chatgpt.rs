use super::{AgentAdapter, make_preview, parse_timestamp_val};
use crate::model::{AgentKind, Message, MessageRole, SessionSourceRef, SessionSummary, SurfaceKind};
use anyhow::Result;
use serde_json::Value;
use std::path::PathBuf;

/// Reads ChatGPT official export files (`conversations.json`) placed in
/// `~/.config/agent-history-hub/imports/chatgpt/*.json`.
pub struct ChatGptExportAdapter {
    imports_dir: PathBuf,
}

impl ChatGptExportAdapter {
    pub fn default_path() -> Self {
        let cfg = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
        Self {
            imports_dir: cfg
                .join("agent-history-hub")
                .join("imports")
                .join("chatgpt"),
        }
    }

    pub fn with_dir(imports_dir: PathBuf) -> Self {
        Self { imports_dir }
    }
}

impl AgentAdapter for ChatGptExportAdapter {
    fn discover_sessions(&self) -> Result<Vec<SessionSummary>> {
        if !self.imports_dir.exists() {
            return Ok(Vec::new());
        }
        let mut sessions = Vec::new();
        for entry in std::fs::read_dir(&self.imports_dir)?.flatten() {
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) != Some("json") {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            let Ok(Value::Array(items)) = serde_json::from_str::<Value>(&text) else {
                continue;
            };
            for item in items {
                let Some(id) = item
                    .get("conversation_id")
                    .or_else(|| item.get("id"))
                    .and_then(|v| v.as_str())
                else {
                    continue;
                };
                let title = item
                    .get("title")
                    .and_then(|v| v.as_str())
                    .unwrap_or("ChatGPT conversation")
                    .to_string();
                let updated_at = item
                    .get("update_time")
                    .or_else(|| item.get("create_time"))
                    .and_then(parse_timestamp_val);
                let msgs = extract_chatgpt_messages(&item);
                let preview = msgs
                    .first()
                    .map(|m| make_preview(&m.text, 120))
                    .unwrap_or_else(|| title.clone());
                sessions.push(SessionSummary {
                    uid: format!("chatgpt:Export:{}", id),
                    raw_id: id.to_string(),
                    agent: AgentKind::ChatGpt,
                    surface: SurfaceKind::WebExport,
                    title: make_preview(&title, 64),
                    preview,
                    workspace: None,
                    updated_at,
                    message_count: msgs.len(),
                    source_ref: SessionSourceRef::ExportEntry {
                        file_path: path.clone(),
                        conversation_id: id.to_string(),
                    },
                });
            }
        }
        Ok(sessions)
    }

    fn load_messages(&self, session: &SessionSummary) -> Result<Vec<Message>> {
        let SessionSourceRef::ExportEntry {
            file_path,
            conversation_id,
        } = &session.source_ref
        else {
            return Ok(Vec::new());
        };
        let text = std::fs::read_to_string(file_path)?;
        let Value::Array(items) = serde_json::from_str::<Value>(&text)? else {
            return Ok(Vec::new());
        };
        for item in items {
            let id = item
                .get("conversation_id")
                .or_else(|| item.get("id"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if id == conversation_id {
                return Ok(extract_chatgpt_messages(&item));
            }
        }
        Ok(Vec::new())
    }
}

fn extract_chatgpt_messages(conv: &Value) -> Vec<Message> {
    let Some(mapping) = conv.get("mapping").and_then(|v| v.as_object()) else {
        return Vec::new();
    };
    let mut collected: Vec<(f64, Message)> = Vec::new();
    for node in mapping.values() {
        let Some(msg) = node.get("message") else {
            continue;
        };
        let role_str = msg
            .get("author")
            .and_then(|a| a.get("role"))
            .and_then(|r| r.as_str())
            .unwrap_or("");
        let role = match role_str {
            "user" => MessageRole::User,
            "assistant" => MessageRole::Assistant,
            "tool" => MessageRole::Tool,
            "system" => MessageRole::System,
            _ => continue,
        };
        let parts = msg
            .get("content")
            .and_then(|c| c.get("parts"))
            .and_then(|p| p.as_array());
        let text = parts
            .map(|arr| {
                arr.iter()
                    .filter_map(|p| p.as_str())
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .unwrap_or_default();
        if text.trim().is_empty() {
            continue;
        }
        let ts_val = msg.get("create_time").and_then(|v| v.as_f64()).unwrap_or(0.0);
        let ts = msg.get("create_time").and_then(parse_timestamp_val);
        collected.push((
            ts_val,
            Message {
                role,
                text,
                timestamp: ts,
            },
        ));
    }
    collected.sort_by(|a, b| a.0.total_cmp(&b.0));
    collected.into_iter().map(|(_, m)| m).collect()
}
