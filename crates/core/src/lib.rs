pub mod adapter;
pub mod model;
pub mod trash;

use adapter::AgentAdapter;
use adapter::antigravity::AntigravityAdapter;
use adapter::chatgpt::ChatGptExportAdapter;
use adapter::claude::ClaudeAdapter;
use adapter::codex::CodexAdapter;
use adapter::pi::PiAdapter;
use anyhow::Result;
use model::{AgentKind, Message, SearchQuery, SessionSummary};
use std::path::PathBuf;

pub struct HistoryHub {
    antigravity: AntigravityAdapter,
    codex: CodexAdapter,
    pi: PiAdapter,
    claude: ClaudeAdapter,
    chatgpt: ChatGptExportAdapter,
    trash_root: PathBuf,
}

impl Default for HistoryHub {
    fn default() -> Self {
        Self::new()
    }
}

impl HistoryHub {
    pub fn new() -> Self {
        Self {
            antigravity: AntigravityAdapter::default_paths(),
            codex: CodexAdapter::default_path(),
            pi: PiAdapter::default_path(),
            claude: ClaudeAdapter::default_path(),
            chatgpt: ChatGptExportAdapter::default_path(),
            trash_root: trash::default_trash_root(),
        }
    }

    pub fn discover_all(&self) -> Result<Vec<SessionSummary>> {
        let mut all = Vec::new();
        for res in [
            self.antigravity.discover_sessions(),
            self.codex.discover_sessions(),
            self.pi.discover_sessions(),
            self.claude.discover_sessions(),
            self.chatgpt.discover_sessions(),
        ] {
            if let Ok(mut items) = res {
                all.append(&mut items);
            }
        }
        all.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        Ok(all)
    }

    pub fn load_messages(&self, session: &SessionSummary) -> Result<Vec<Message>> {
        match session.agent {
            AgentKind::Antigravity => self.antigravity.load_messages(session),
            AgentKind::Codex => self.codex.load_messages(session),
            AgentKind::Pi => self.pi.load_messages(session),
            AgentKind::ClaudeCode => self.claude.load_messages(session),
            AgentKind::ChatGpt => self.chatgpt.load_messages(session),
        }
    }

    pub fn delete_session(&self, session: &SessionSummary) -> Result<PathBuf> {
        trash::move_to_trash(session, &self.trash_root)
    }

    pub fn filter_sessions<'a>(
        sessions: &'a [SessionSummary],
        query: &SearchQuery,
    ) -> Vec<&'a SessionSummary> {
        let needle = query.text.trim().to_lowercase();
        sessions
            .iter()
            .filter(|s| {
                if let Some(a) = query.agent
                    && s.agent != a
                {
                    return false;
                }
                if let Some(surf) = query.surface
                    && s.surface != surf
                {
                    return false;
                }
                if needle.is_empty() {
                    return true;
                }
                let in_title = s.title.to_lowercase().contains(&needle);
                let in_preview = s.preview.to_lowercase().contains(&needle);
                let in_ws = s
                    .workspace
                    .as_deref()
                    .unwrap_or("")
                    .to_lowercase()
                    .contains(&needle);
                let in_id = s.raw_id.to_lowercase().contains(&needle);
                in_title || in_preview || in_ws || in_id
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use model::SurfaceKind;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("ahh_test_{name}_{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn parses_codex_and_deletes_to_trash() {
        let root = temp_dir("codex");
        let sessions_dir = root.join("sessions");
        fs::create_dir_all(&sessions_dir).unwrap();
        let file = sessions_dir.join("test-codex.jsonl");
        let content = concat!(
            r#"{"timestamp":"2026-12-01T10:00:00Z","type":"session_meta","payload":{"id":"codex-1","cwd":"/tmp/proj","originator":"codex_cli_rs"}}"#, "\n",
            r#"{"timestamp":"2026-12-01T10:00:01Z","type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"Fix the bug"}]}}"#, "\n",
            r#"{"timestamp":"2026-12-01T10:00:02Z","type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"Done!"}]}}"#, "\n"
        );
        fs::write(&file, content).unwrap();

        let adapter = CodexAdapter::with_dir(sessions_dir);
        let list = adapter.discover_sessions().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].title, "Fix the bug");
        assert_eq!(list[0].workspace.as_deref(), Some("/tmp/proj"));

        let msgs = adapter.load_messages(&list[0]).unwrap();
        assert_eq!(msgs.len(), 2);

        let trash_dir = root.join("trash");
        let trashed = trash::move_to_trash(&list[0], &trash_dir).unwrap();
        assert!(!file.exists());
        assert!(trashed.join("manifest.json").exists());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn parses_pi_and_filters() {
        let root = temp_dir("pi");
        let sess_dir = root.join("--tmp-demo--");
        fs::create_dir_all(&sess_dir).unwrap();
        let file = sess_dir.join("2026-11-10_abc.jsonl");
        let content = concat!(
            r#"{"type":"session","id":"pi-1","timestamp":"2026-11-10T12:00:00Z","cwd":"/tmp/demo"}"#, "\n",
            r#"{"type":"message","timestamp":"2026-11-10T12:00:01Z","message":{"role":"user","content":[{"type":"text","text":"Refactor router"}]}}"#, "\n"
        );
        fs::write(&file, content).unwrap();

        let adapter = PiAdapter::with_dir(root.clone());
        let list = adapter.discover_sessions().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].surface, SurfaceKind::Tui);

        let filtered = HistoryHub::filter_sessions(
            &list,
            &SearchQuery {
                text: "router".into(),
                agent: Some(AgentKind::Pi),
                surface: None,
            },
        );
        assert_eq!(filtered.len(), 1);

        let _ = fs::remove_dir_all(&root);
    }
}
