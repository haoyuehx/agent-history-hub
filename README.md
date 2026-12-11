# Agent History Hub (`ahh`)

Unified Rust TUI (and upcoming Web UI) to view, search, and safely delete conversation history across mainstream AI agents (CLI, TUI, IDE, Desktop, and exports).

## Supported Agents

- **Antigravity** (`~/.gemini/antigravity` Desktop, `~/.gemini/antigravity-cli` CLI, `~/.gemini/antigravity-ide` IDE)
- **Codex** (`~/.codex/sessions/**/*.jsonl`)
- **Pi** (`~/.pi/agent/sessions/**/*.jsonl`)
- **Claude Code** (`~/.claude/projects/**/*.jsonl`)
- **ChatGPT Export** (`~/.config/agent-history-hub/imports/chatgpt/*.json`)

## Features

- **Unified list** sorted by last updated time, with `[Agent|Surface]` badges and workspace labels
- **Live search & filters** (`/`, `Tab` for agent, `s` for surface)
- **Conversation viewer** with role-colored `User`, `Assistant`, `Tool`, and `System` messages
- **Safe delete** (`d`): moves deleted sessions (plus SQLite/export backups and `manifest.json`) to `~/.local/share/agent-history-hub/trash/`

## Build & Run

```bash
cargo run -p agent_history_tui
```
