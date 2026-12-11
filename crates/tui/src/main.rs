use agent_history_core::HistoryHub;
use agent_history_core::model::{
    AgentKind, Message, MessageRole, SearchQuery, SessionSummary, SurfaceKind,
};
use anyhow::Result;
use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, Borders, Clear, List, ListItem, ListState, Paragraph, Wrap,
};
use std::io;
use std::path::Path;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InputMode {
    Normal,
    Search,
    ConfirmDelete,
    Help,
}

struct App {
    hub: HistoryHub,
    all_sessions: Vec<SessionSummary>,
    filtered_indices: Vec<usize>,
    list_state: ListState,
    messages: Vec<Message>,
    loaded_uid: Option<String>,
    msg_scroll: u16,
    mode: InputMode,
    query: SearchQuery,
    status_msg: String,
}

impl App {
    fn new() -> Result<Self> {
        let hub = HistoryHub::new();
        let all_sessions = hub.discover_all()?;
        let mut app = Self {
            hub,
            all_sessions,
            filtered_indices: Vec::new(),
            list_state: ListState::default(),
            messages: Vec::new(),
            loaded_uid: None,
            msg_scroll: 0,
            mode: InputMode::Normal,
            query: SearchQuery::default(),
            status_msg: String::from("Ready. Press ? for help."),
        };
        app.apply_filter();
        app.load_selected_messages();
        Ok(app)
    }

    fn refresh(&mut self) {
        match self.hub.discover_all() {
            Ok(sessions) => {
                self.all_sessions = sessions;
                self.loaded_uid = None;
                self.apply_filter();
                self.load_selected_messages();
                self.status_msg = format!("Refreshed: {} sessions", self.all_sessions.len());
            }
            Err(e) => {
                self.status_msg = format!("Refresh failed: {e}");
            }
        }
    }

    fn apply_filter(&mut self) {
        let matched = HistoryHub::filter_sessions(&self.all_sessions, &self.query);
        let matched_uids: std::collections::HashSet<&str> =
            matched.iter().map(|s| s.uid.as_str()).collect();
        self.filtered_indices = self
            .all_sessions
            .iter()
            .enumerate()
            .filter(|(_, s)| matched_uids.contains(s.uid.as_str()))
            .map(|(i, _)| i)
            .collect();

        if self.filtered_indices.is_empty() {
            self.list_state.select(None);
            self.messages.clear();
            self.loaded_uid = None;
        } else {
            let cur = self.list_state.selected().unwrap_or(0);
            let clamped = cur.min(self.filtered_indices.len() - 1);
            self.list_state.select(Some(clamped));
        }
    }

    fn selected_session(&self) -> Option<&SessionSummary> {
        let idx = self.list_state.selected()?;
        let real_idx = *self.filtered_indices.get(idx)?;
        self.all_sessions.get(real_idx)
    }

    fn load_selected_messages(&mut self) {
        let Some(sess) = self.selected_session().cloned() else {
            self.messages.clear();
            self.loaded_uid = None;
            return;
        };
        if self.loaded_uid.as_deref() == Some(&sess.uid) {
            return;
        }
        self.msg_scroll = 0;
        match self.hub.load_messages(&sess) {
            Ok(msgs) => {
                self.messages = msgs;
                self.loaded_uid = Some(sess.uid);
            }
            Err(e) => {
                self.messages = vec![Message {
                    role: MessageRole::System,
                    text: format!("Failed to load messages: {e}"),
                    timestamp: None,
                }];
                self.loaded_uid = Some(sess.uid);
            }
        }
    }

    fn move_selection(&mut self, delta: isize) {
        if self.filtered_indices.is_empty() {
            return;
        }
        let len = self.filtered_indices.len() as isize;
        let cur = self.list_state.selected().unwrap_or(0) as isize;
        let next = (cur + delta).clamp(0, len - 1) as usize;
        self.list_state.select(Some(next));
        self.load_selected_messages();
    }

    fn cycle_agent_filter(&mut self) {
        let order = [
            None,
            Some(AgentKind::Antigravity),
            Some(AgentKind::Codex),
            Some(AgentKind::Pi),
            Some(AgentKind::ClaudeCode),
            Some(AgentKind::ChatGpt),
        ];
        let pos = order.iter().position(|x| *x == self.query.agent).unwrap_or(0);
        self.query.agent = order[(pos + 1) % order.len()];
        self.apply_filter();
        self.load_selected_messages();
    }

    fn cycle_surface_filter(&mut self) {
        let order = [
            None,
            Some(SurfaceKind::Cli),
            Some(SurfaceKind::Tui),
            Some(SurfaceKind::Ide),
            Some(SurfaceKind::Desktop),
            Some(SurfaceKind::WebExport),
        ];
        let pos = order
            .iter()
            .position(|x| *x == self.query.surface)
            .unwrap_or(0);
        self.query.surface = order[(pos + 1) % order.len()];
        self.apply_filter();
        self.load_selected_messages();
    }

    fn delete_selected(&mut self) {
        let Some(sess) = self.selected_session().cloned() else {
            return;
        };
        match self.hub.delete_session(&sess) {
            Ok(trash_path) => {
                self.all_sessions.retain(|s| s.uid != sess.uid);
                self.loaded_uid = None;
                self.apply_filter();
                self.load_selected_messages();
                self.status_msg = format!("Moved to trash: {}", trash_path.display());
            }
            Err(e) => {
                self.status_msg = format!("Delete failed: {e}");
            }
        }
    }
}

fn main() -> Result<()> {
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let res = run_loop(&mut terminal);

    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    terminal.show_cursor()?;

    res
}

fn run_loop(terminal: &mut Terminal<CrosstermBackend<io::Stdout>>) -> Result<()> {
    let mut app = App::new()?;

    loop {
        terminal.draw(|f| draw_ui(f, &mut app))?;

        if !event::poll(Duration::from_millis(100))? {
            continue;
        }
        let Event::Key(key) = event::read()? else {
            continue;
        };
        if key.kind != KeyEventKind::Press {
            continue;
        }

        match app.mode {
            InputMode::Normal => match key.code {
                KeyCode::Char('q') => break,
                KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => break,
                KeyCode::Down | KeyCode::Char('j') => app.move_selection(1),
                KeyCode::Up | KeyCode::Char('k') => app.move_selection(-1),
                KeyCode::Char('g') => {
                    app.list_state.select(Some(0));
                    app.load_selected_messages();
                }
                KeyCode::Char('G') => {
                    if !app.filtered_indices.is_empty() {
                        app.list_state.select(Some(app.filtered_indices.len() - 1));
                        app.load_selected_messages();
                    }
                }
                KeyCode::PageDown | KeyCode::Char('J') => {
                    app.msg_scroll = app.msg_scroll.saturating_add(8);
                }
                KeyCode::PageUp | KeyCode::Char('K') => {
                    app.msg_scroll = app.msg_scroll.saturating_sub(8);
                }
                KeyCode::Char('/') => {
                    app.mode = InputMode::Search;
                }
                KeyCode::Tab => app.cycle_agent_filter(),
                KeyCode::Char('s') => app.cycle_surface_filter(),
                KeyCode::Char('r') => app.refresh(),
                KeyCode::Char('d') | KeyCode::Delete => {
                    if app.selected_session().is_some() {
                        app.mode = InputMode::ConfirmDelete;
                    }
                }
                KeyCode::Char('?') => {
                    app.mode = InputMode::Help;
                }
                KeyCode::Esc => {
                    if !app.query.text.is_empty()
                        || app.query.agent.is_some()
                        || app.query.surface.is_some()
                    {
                        app.query = SearchQuery::default();
                        app.apply_filter();
                        app.load_selected_messages();
                    }
                }
                _ => {}
            },
            InputMode::Search => match key.code {
                KeyCode::Esc | KeyCode::Enter => {
                    app.mode = InputMode::Normal;
                }
                KeyCode::Backspace => {
                    app.query.text.pop();
                    app.apply_filter();
                    app.load_selected_messages();
                }
                KeyCode::Char(c) => {
                    app.query.text.push(c);
                    app.apply_filter();
                    app.load_selected_messages();
                }
                _ => {}
            },
            InputMode::ConfirmDelete => match key.code {
                KeyCode::Char('y') | KeyCode::Char('Y') => {
                    app.delete_selected();
                    app.mode = InputMode::Normal;
                }
                KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => {
                    app.mode = InputMode::Normal;
                    app.status_msg = String::from("Delete cancelled.");
                }
                _ => {}
            },
            InputMode::Help => match key.code {
                KeyCode::Esc | KeyCode::Enter | KeyCode::Char('?') | KeyCode::Char('q') => {
                    app.mode = InputMode::Normal;
                }
                _ => {}
            },
        }
    }

    Ok(())
}

fn draw_ui(f: &mut ratatui::Frame, app: &mut App) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(8),
            Constraint::Length(2),
        ])
        .split(f.area());

    // Top bar
    let agent_label = app.query.agent.map(|a| a.label()).unwrap_or("All");
    let surf_label = app.query.surface.map(|s| s.label()).unwrap_or("All");
    let search_hint = if app.mode == InputMode::Search {
        format!("Search: {}_", app.query.text)
    } else if app.query.text.is_empty() {
        String::from("Search: (press /)")
    } else {
        format!("Search: {}", app.query.text)
    };
    let header_text = Line::from(vec![
        Span::styled(
            " Agent History Hub ",
            Style::default()
                .fg(Color::Black)
                .bg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(format!(
            "  [{}/{}]  Agent(Tab): {}  Surface(s): {}  |  {}",
            app.filtered_indices.len(),
            app.all_sessions.len(),
            agent_label,
            surf_label,
            search_hint
        )),
    ]);
    let header = Paragraph::new(header_text)
        .block(Block::default().borders(Borders::ALL).title("Filters"));
    f.render_widget(header, chunks[0]);

    // Main split
    let main_chunks = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(42), Constraint::Percentage(58)])
        .split(chunks[1]);

    // Left: session list
    let items: Vec<ListItem> = app
        .filtered_indices
        .iter()
        .filter_map(|&idx| app.all_sessions.get(idx))
        .map(|s| {
            let date = s
                .updated_at
                .map(|d| d.format("%m-%d %H:%M").to_string())
                .unwrap_or_else(|| "??-?? ??:??".to_string());
            let ws = s
                .workspace
                .as_deref()
                .and_then(|p| Path::new(p).file_name())
                .and_then(|n| n.to_str())
                .unwrap_or("");
            let line1 = Line::from(vec![
                Span::styled(
                    format!("[{}|{}]", s.agent.label(), s.surface.label()),
                    Style::default()
                        .fg(agent_color(s.agent))
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(format!(" {date}"), Style::default().fg(Color::DarkGray)),
                if ws.is_empty() {
                    Span::raw("")
                } else {
                    Span::styled(format!(" ({ws})"), Style::default().fg(Color::Yellow))
                },
            ]);
            let line2 = Line::from(Span::raw(format!("  {}", s.title)));
            ListItem::new(vec![line1, line2])
        })
        .collect();

    let list = List::new(items)
        .block(Block::default().borders(Borders::ALL).title("Sessions"))
        .highlight_style(
            Style::default()
                .bg(Color::DarkGray)
                .add_modifier(Modifier::BOLD),
        );
    f.render_stateful_widget(list, main_chunks[0], &mut app.list_state);

    // Right: message viewer
    let detail_title = match app.selected_session() {
        Some(s) => format!(
            "{} [{}|{}] ({} msgs)",
            s.title,
            s.agent.label(),
            s.surface.label(),
            app.messages.len()
        ),
        None => String::from("Conversation"),
    };

    let mut msg_lines: Vec<Line> = Vec::new();
    if let Some(s) = app.selected_session() {
        if let Some(ws) = &s.workspace {
            msg_lines.push(Line::from(Span::styled(
                format!("Workspace: {ws}"),
                Style::default().fg(Color::DarkGray),
            )));
        }
        msg_lines.push(Line::from(Span::styled(
            format!("ID: {}", s.raw_id),
            Style::default().fg(Color::DarkGray),
        )));
        msg_lines.push(Line::from(""));
    }

    for m in &app.messages {
        let role_color = match m.role {
            MessageRole::User => Color::Green,
            MessageRole::Assistant => Color::Cyan,
            MessageRole::Tool => Color::Magenta,
            MessageRole::System => Color::Yellow,
        };
        msg_lines.push(Line::from(Span::styled(
            format!("── {} ──", m.role.label()),
            Style::default().fg(role_color).add_modifier(Modifier::BOLD),
        )));
        for line in m.text.lines() {
            msg_lines.push(Line::from(line.to_string()));
        }
        msg_lines.push(Line::from(""));
    }

    let detail = Paragraph::new(msg_lines)
        .block(Block::default().borders(Borders::ALL).title(detail_title))
        .wrap(Wrap { trim: false })
        .scroll((app.msg_scroll, 0));
    f.render_widget(detail, main_chunks[1]);

    // Footer
    let footer = Paragraph::new(Line::from(vec![
        Span::styled(
            " j/k:Move  J/K:Scroll  /:Search  Tab:Agent  s:Surface  d:Delete  r:Refresh  ?:Help  q:Quit ",
            Style::default().fg(Color::Gray),
        ),
        Span::styled(
            format!(" | {}", app.status_msg),
            Style::default().fg(Color::Yellow),
        ),
    ]));
    f.render_widget(footer, chunks[2]);

    // Modals
    if app.mode == InputMode::ConfirmDelete
        && let Some(s) = app.selected_session()
    {
        let area = centered_rect(60, 26, f.area());
        f.render_widget(Clear, area);
        let modal = Paragraph::new(format!(
            "\nMove this session to trash?\n\n[{}|{}] {}\n\nPress 'y' to confirm, 'n' or Esc to cancel.",
            s.agent.label(),
            s.surface.label(),
            s.title
        ))
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title("Confirm Safe Delete")
                .border_style(Style::default().fg(Color::Red)),
        )
        .wrap(Wrap { trim: false });
        f.render_widget(modal, area);
    } else if app.mode == InputMode::Help {
        let area = centered_rect(64, 52, f.area());
        f.render_widget(Clear, area);
        let help_text = "\nKeybindings:\n\
            j / Down, k / Up : Navigate sessions\n\
            g / G            : Jump to top / bottom\n\
            J / K / PgUp/Dn  : Scroll conversation\n\
            /                : Search title, workspace, preview, ID\n\
            Tab              : Cycle Agent filter\n\
            s                : Cycle Surface filter (CLI/TUI/IDE/Desktop)\n\
            d / Delete       : Move session to ~/.local/share/agent-history-hub/trash\n\
            r                : Refresh all adapters\n\
            Esc              : Clear filters\n\
            q                : Quit\n";
        let modal = Paragraph::new(help_text)
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .title("Help (Esc to close)"),
            )
            .wrap(Wrap { trim: false });
        f.render_widget(modal, area);
    }
}

fn agent_color(agent: AgentKind) -> Color {
    match agent {
        AgentKind::Antigravity => Color::Cyan,
        AgentKind::Codex => Color::Green,
        AgentKind::Pi => Color::Magenta,
        AgentKind::ClaudeCode => Color::Yellow,
        AgentKind::ChatGpt => Color::Blue,
    }
}

fn centered_rect(percent_x: u16, percent_y: u16, r: Rect) -> Rect {
    let popup_layout = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage((100 - percent_y) / 2),
            Constraint::Percentage(percent_y),
            Constraint::Percentage((100 - percent_y) / 2),
        ])
        .split(r);

    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - percent_x) / 2),
            Constraint::Percentage(percent_x),
            Constraint::Percentage((100 - percent_x) / 2),
        ])
        .split(popup_layout[1])[1]
}
