pub mod antigravity;
pub mod chatgpt;
pub mod claude;
pub mod codex;
pub mod pi;

use crate::model::{Message, SessionSummary};
use anyhow::Result;
use chrono::{DateTime, Utc};
use serde_json::Value;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;

pub trait AgentAdapter: Send + Sync {
    fn discover_sessions(&self) -> Result<Vec<SessionSummary>>;
    fn load_messages(&self, session: &SessionSummary) -> Result<Vec<Message>>;
}

pub(crate) fn extract_text_from_value(val: &Value) -> String {
    match val {
        Value::String(s) => s.clone(),
        Value::Array(arr) => {
            let mut parts = Vec::new();
            for item in arr {
                if let Some(s) = item.as_str() {
                    parts.push(s.to_string());
                } else if let Some(obj) = item.as_object() {
                    let kind = obj.get("type").and_then(|v| v.as_str()).unwrap_or("");
                    if let Some(text) = obj.get("text").and_then(|v| v.as_str()) {
                        parts.push(text.to_string());
                    } else if kind == "toolCall" || kind == "tool_use" {
                        let name = obj
                            .get("name")
                            .and_then(|v| v.as_str())
                            .unwrap_or("tool");
                        parts.push(format!("[Tool call: {name}]"));
                    }
                }
            }
            parts.join("\n")
        }
        _ => String::new(),
    }
}

pub(crate) fn parse_timestamp_str(s: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(s)
        .ok()
        .map(|dt| dt.with_timezone(&Utc))
}

pub(crate) fn parse_timestamp_val(val: &Value) -> Option<DateTime<Utc>> {
    if let Some(s) = val.as_str() {
        return parse_timestamp_str(s);
    }
    if let Some(n) = val.as_i64() {
        // Heuristic: ms if > 10^12 else seconds
        return if n > 1_000_000_000_000 {
            DateTime::from_timestamp_millis(n)
        } else {
            DateTime::from_timestamp(n, 0)
        };
    }
    if let Some(f) = val.as_f64() {
        return DateTime::from_timestamp(f as i64, 0);
    }
    None
}

pub(crate) fn file_mtime_utc(path: &Path) -> Option<DateTime<Utc>> {
    let meta = std::fs::metadata(path).ok()?;
    let modified = meta.modified().ok()?;
    Some(DateTime::<Utc>::from(modified))
}

pub(crate) fn read_jsonl_lines(path: &Path) -> Result<Vec<Value>> {
    let file = File::open(path)?;
    let reader = BufReader::new(file);
    let mut out = Vec::new();
    for line in reader.lines() {
        let line = line?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Ok(val) = serde_json::from_str::<Value>(trimmed) {
            out.push(val);
        }
    }
    Ok(out)
}

pub(crate) fn make_preview(s: &str, max_chars: usize) -> String {
    let single_line: String = s
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let mut chars = single_line.chars();
    let truncated: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{truncated}...")
    } else {
        truncated
    }
}
