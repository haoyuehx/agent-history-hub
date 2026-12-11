use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentKind {
    Antigravity,
    Codex,
    Pi,
    ClaudeCode,
    ChatGpt,
}

impl AgentKind {
    pub fn label(self) -> &'static str {
        match self {
            AgentKind::Antigravity => "Antigravity",
            AgentKind::Codex => "Codex",
            AgentKind::Pi => "Pi",
            AgentKind::ClaudeCode => "Claude",
            AgentKind::ChatGpt => "ChatGPT",
        }
    }

    pub fn all() -> &'static [AgentKind] {
        &[
            AgentKind::Antigravity,
            AgentKind::Codex,
            AgentKind::Pi,
            AgentKind::ClaudeCode,
            AgentKind::ChatGpt,
        ]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SurfaceKind {
    Cli,
    Tui,
    Ide,
    Desktop,
    WebExport,
}

impl SurfaceKind {
    pub fn label(self) -> &'static str {
        match self {
            SurfaceKind::Cli => "CLI",
            SurfaceKind::Tui => "TUI",
            SurfaceKind::Ide => "IDE",
            SurfaceKind::Desktop => "Desktop",
            SurfaceKind::WebExport => "Export",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MessageRole {
    User,
    Assistant,
    Tool,
    System,
}

impl MessageRole {
    pub fn label(self) -> &'static str {
        match self {
            MessageRole::User => "User",
            MessageRole::Assistant => "Assistant",
            MessageRole::Tool => "Tool",
            MessageRole::System => "System",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Message {
    pub role: MessageRole,
    pub text: String,
    pub timestamp: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum SessionSourceRef {
    File(PathBuf),
    Directory(PathBuf),
    SqliteRow {
        db_path: PathBuf,
        row_id: String,
        extra_dirs: Vec<PathBuf>,
    },
    /// Virtual entry inside a multi-conversation export file (e.g. ChatGPT conversations.json).
    ExportEntry {
        file_path: PathBuf,
        conversation_id: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionSummary {
    /// Unique identifier combining agent + surface + raw id.
    pub uid: String,
    pub raw_id: String,
    pub agent: AgentKind,
    pub surface: SurfaceKind,
    pub title: String,
    pub preview: String,
    pub workspace: Option<String>,
    pub updated_at: Option<DateTime<Utc>>,
    pub message_count: usize,
    pub source_ref: SessionSourceRef,
}

#[derive(Debug, Clone, Default)]
pub struct SearchQuery {
    pub text: String,
    pub agent: Option<AgentKind>,
    pub surface: Option<SurfaceKind>,
}
