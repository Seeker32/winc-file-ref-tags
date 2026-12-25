use crate::jump::open_in_winc;
use crate::link::{LinkFormat, format_tag_link};
use crate::locator::locate_tag;
use crate::model::{
    RefTag, TagKind, TagStore, generate_tag_id, now_iso8601_utc, sanitize_single_line,
};
use crate::storage::{
    StorageMode, ensure_store_file, load_store, resolve_storage_path, resolve_workspace_file,
    save_store,
};
use crossterm::event::{
    self, DisableMouseCapture, EnableMouseCapture, Event, KeyCode, KeyEvent, KeyEventKind,
    KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui::backend::CrosstermBackend;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, List, ListItem, ListState, Paragraph, Wrap};
use ratatui::{Frame, Terminal};
use std::fs;
use std::io::{self, IsTerminal, Stdout, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime};

const POLL_INTERVAL: Duration = Duration::from_millis(200);
const DOUBLE_CLICK_WINDOW: Duration = Duration::from_millis(450);
const PREVIEW_CONTEXT_BEFORE: usize = 3;
const PREVIEW_CONTEXT_AFTER: usize = 12;

#[derive(Debug, Clone, PartialEq, Eq)]
struct FileStamp {
    modified: Option<SystemTime>,
    len: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum InputMode {
    Normal,
    Filter,
    EditTitle { tag_id: String, buffer: String },
    NewComment { buffer: String },
    ConfirmDelete { tag_id: String, title: String },
    Help,
}

#[derive(Debug, Clone)]
struct PreviewLine {
    line_no: Option<usize>,
    text: String,
    highlighted: bool,
}

#[derive(Debug, Clone)]
struct PreviewData {
    header: String,
    note: Option<String>,
    lines: Vec<PreviewLine>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PreviewKey {
    tag_id: String,
    updated_at: String,
    file_stamp: Option<FileStamp>,
}

pub struct TuiConfig {
    pub workspace: PathBuf,
    pub storage_mode: StorageMode,
    pub link_format: LinkFormat,
    pub winc_bin: Option<String>,
}

pub struct TuiApp {
    workspace: PathBuf,
    storage_mode: StorageMode,
    store_path: PathBuf,
    link_format: LinkFormat,
    winc_bin: Option<String>,
    store: TagStore,
    last_stamp: Option<FileStamp>,
    selected_filtered: usize,
    list_state: ListState,
    filter: String,
    mode: InputMode,
    preview_cache: Option<(PreviewKey, PreviewData)>,
    status_message: String,
    status_is_error: bool,
    should_quit: bool,
    list_inner_area: Rect,
    last_click: Option<(usize, Instant)>,
}

impl TuiApp {
    pub fn new(cfg: TuiConfig) -> Result<Self, String> {
        let store_path = resolve_storage_path(&cfg.workspace, cfg.storage_mode)?;
        let store = load_store(&store_path)?;
        let last_stamp = read_file_stamp(&store_path);
        let mut list_state = ListState::default();
        if !store.tags.is_empty() {
            list_state.select(Some(0));
        }

        Ok(Self {
            workspace: cfg.workspace,
            storage_mode: cfg.storage_mode,
            store_path,
            link_format: cfg.link_format,
            winc_bin: cfg.winc_bin,
            store,
            last_stamp,
            selected_filtered: 0,
            list_state,
            filter: String::new(),
            mode: InputMode::Normal,
            preview_cache: None,
            status_message: "Ready — Enter to jump, / to filter, ? for help".to_string(),
            status_is_error: false,
            should_quit: false,
            list_inner_area: Rect::default(),
            last_click: None,
        })
    }

    fn set_status(&mut self, msg: impl Into<String>) {
        self.status_message = msg.into();
        self.status_is_error = false;
    }

    fn set_error(&mut self, msg: impl Into<String>) {
        self.status_message = msg.into();
        self.status_is_error = true;
    }

    fn filtered_indices(&self) -> Vec<usize> {
        let q = self.filter.trim().to_ascii_lowercase();
        if q.is_empty() {
            return (0..self.store.tags.len()).collect();
        }
        let terms: Vec<&str> = q.split_whitespace().collect();
        self.store
            .tags
            .iter()
            .enumerate()
            .filter(|(_, tag)| {
                let haystack = format!(
                    "{} {} {} {}",
                    tag.kind.badge(),
                    tag.title,
                    tag.relative_path.as_deref().unwrap_or(""),
                    tag.snippet.as_deref().unwrap_or("")
                )
                .to_ascii_lowercase();
                terms.iter().all(|term| haystack.contains(term))
            })
            .map(|(i, _)| i)
            .collect()
    }

    fn selected_tag_index(&self) -> Option<usize> {
        let filtered = self.filtered_indices();
        filtered.get(self.selected_filtered).copied()
    }

    fn selected_tag(&self) -> Option<&RefTag> {
        self.selected_tag_index()
            .and_then(|i| self.store.tags.get(i))
    }

    fn sync_selection(&mut self, preferred_id: Option<&str>) {
        let filtered = self.filtered_indices();
        if filtered.is_empty() {
            self.selected_filtered = 0;
            self.list_state.select(None);
            return;
        }
        if let Some(id) = preferred_id {
            if let Some(pos) = filtered
                .iter()
                .position(|&idx| self.store.tags[idx].id == id)
            {
                self.selected_filtered = pos;
                self.list_state.select(Some(pos));
                return;
            }
        }
        if self.selected_filtered >= filtered.len() {
            self.selected_filtered = filtered.len() - 1;
        }
        self.list_state.select(Some(self.selected_filtered));
    }

    fn move_cursor(&mut self, delta: isize) {
        let len = self.filtered_indices().len();
        if len == 0 {
            self.selected_filtered = 0;
            self.list_state.select(None);
            return;
        }
        let next = if delta < 0 {
            self.selected_filtered.saturating_sub(delta.unsigned_abs())
        } else {
            (self.selected_filtered + delta as usize).min(len - 1)
        };
        self.selected_filtered = next;
        self.list_state.select(Some(next));
    }

    fn jump_to_top(&mut self) {
        if !self.filtered_indices().is_empty() {
            self.selected_filtered = 0;
            self.list_state.select(Some(0));
        }
    }

    fn jump_to_bottom(&mut self) {
        let len = self.filtered_indices().len();
        if len > 0 {
            self.selected_filtered = len - 1;
            self.list_state.select(Some(len - 1));
        }
    }

    pub fn reload_if_changed(&mut self, force: bool) {
        let current_stamp = read_file_stamp(&self.store_path);
        if !force && current_stamp == self.last_stamp {
            return;
        }
        let prev_id = self.selected_tag().map(|t| t.id.clone());
        match load_store(&self.store_path) {
            Ok(new_store) => {
                let count = new_store.tags.len();
                self.store = new_store;
                self.last_stamp = current_stamp;
                self.preview_cache = None;
                self.sync_selection(prev_id.as_deref());
                if force {
                    self.set_status(format!("Reloaded ({count} tags)"));
                } else {
                    self.set_status(format!("Auto-reloaded ({count} tags)"));
                }
            }
            Err(err) => {
                self.set_error(format!("Reload failed: {err}"));
            }
        }
    }

    fn persist_store(&mut self) -> Result<(), String> {
        save_store(&self.store_path, &self.store)?;
        self.last_stamp = read_file_stamp(&self.store_path);
        Ok(())
    }

    fn action_jump(&mut self) {
        let Some(idx) = self.selected_tag_index() else {
            self.set_status("No tag selected");
            return;
        };
        if self.store.tags[idx].kind == TagKind::Comment {
            let text = self.store.tags[idx].title.clone();
            self.set_status(format!("[Comment] {text}"));
            return;
        }
        let located = match locate_tag(&self.workspace, &self.store.tags[idx]) {
            Ok(loc) => loc,
            Err(err) => {
                self.set_error(err);
                return;
            }
        };

        if located.relocated && !located.fallback_used {
            let tag = &mut self.store.tags[idx];
            tag.relative_path = Some(located.relative_path.clone());
            tag.start_line = located.start_line;
            tag.start_column = located.start_column;
            tag.end_line = located.end_line;
            tag.end_column = located.end_column;
            tag.updated_at = now_iso8601_utc();
            let _ = self.persist_store();
            self.preview_cache = None;
        }

        match open_in_winc(
            &located.file_path,
            located.start_line,
            located.start_column,
            located.end_line,
            self.winc_bin.as_deref(),
        ) {
            Ok(target) => {
                if let Some(note) = located.note {
                    self.set_status(format!("Jumped: {target} ({note})"));
                } else {
                    self.set_status(format!("Jumped: {target}"));
                }
            }
            Err(err) => self.set_error(err),
        }
    }

    fn action_reorder(&mut self, delta: isize) {
        if !self.filter.trim().is_empty() {
            self.set_status("Clear filter (Esc) before reordering tags");
            return;
        }
        let Some(idx) = self.selected_tag_index() else {
            return;
        };
        let target = if delta < 0 {
            if idx == 0 {
                self.set_status("Already at top");
                return;
            }
            idx - 1
        } else {
            if idx + 1 >= self.store.tags.len() {
                self.set_status("Already at bottom");
                return;
            }
            idx + 1
        };

        let id = self.store.tags[idx].id.clone();
        self.store.tags.swap(idx, target);
        if let Err(err) = self.persist_store() {
            self.set_error(err);
            return;
        }
        self.sync_selection(Some(&id));
        self.set_status(format!("Moved to position {}", target + 1));
    }

    fn action_begin_rename(&mut self) {
        let Some(tag) = self.selected_tag() else {
            return;
        };
        self.mode = InputMode::EditTitle {
            tag_id: tag.id.clone(),
            buffer: tag.title.clone(),
        };
    }

    fn action_commit_rename(&mut self, tag_id: &str, new_title: &str) {
        let trimmed = new_title.trim();
        if trimmed.is_empty() {
            self.set_error("Title cannot be empty");
            return;
        }
        if let Some(tag) = self.store.tags.iter_mut().find(|t| t.id == tag_id) {
            tag.title = trimmed.to_string();
            tag.updated_at = now_iso8601_utc();
            if let Err(err) = self.persist_store() {
                self.set_error(err);
            } else {
                self.preview_cache = None;
                self.set_status(format!("Renamed to '{trimmed}'"));
            }
        }
    }

    fn action_begin_new_comment(&mut self) {
        self.mode = InputMode::NewComment {
            buffer: String::new(),
        };
    }

    fn action_commit_new_comment(&mut self, text: &str) {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            self.set_error("Comment cannot be empty");
            return;
        }
        let now = now_iso8601_utc();
        let id = generate_tag_id(&self.store.tags);
        self.store.tags.push(RefTag {
            id: id.clone(),
            kind: TagKind::Comment,
            title: trimmed.to_string(),
            relative_path: None,
            start_line: None,
            start_column: None,
            end_line: None,
            end_column: None,
            snippet: None,
            context_before: None,
            context_after: None,
            created_at: now.clone(),
            updated_at: now,
        });
        if let Err(err) = self.persist_store() {
            self.set_error(err);
        } else {
            self.filter.clear();
            self.sync_selection(Some(&id));
            self.preview_cache = None;
            self.set_status(format!("Added [Comment] {trimmed}"));
        }
    }

    fn action_begin_delete(&mut self) {
        let Some(tag) = self.selected_tag() else {
            return;
        };
        self.mode = InputMode::ConfirmDelete {
            tag_id: tag.id.clone(),
            title: tag.title.clone(),
        };
    }

    fn action_commit_delete(&mut self, tag_id: &str) {
        if let Some(pos) = self.store.tags.iter().position(|t| t.id == tag_id) {
            let removed = self.store.tags.remove(pos);
            if let Err(err) = self.persist_store() {
                self.set_error(err);
                return;
            }
            self.preview_cache = None;
            self.sync_selection(None);
            self.set_status(format!(
                "Deleted [{}] {}",
                removed.kind.badge(),
                removed.title
            ));
        }
    }

    fn action_copy_link(&mut self) {
        let Some(tag) = self.selected_tag().cloned() else {
            return;
        };
        let mut effective = tag.clone();
        let abs = if tag.kind != TagKind::Comment {
            if let Ok(loc) = locate_tag(&self.workspace, &tag) {
                effective.relative_path = Some(loc.relative_path);
                effective.start_line = loc.start_line;
                effective.end_line = loc.end_line;
                Some(loc.file_path.to_string_lossy().to_string())
            } else {
                tag.relative_path.as_deref().map(|r| {
                    resolve_workspace_file(&self.workspace, r)
                        .to_string_lossy()
                        .to_string()
                })
            }
        } else {
            None
        };
        let link = format_tag_link(&effective, abs.as_deref(), self.link_format);
        match copy_to_clipboard(&link) {
            Ok(()) => self.set_status(format!("Copied: {link}")),
            Err(err) => self.set_error(format!("Clipboard failed ({err}): {link}")),
        }
    }

    fn action_open_storage(&mut self) {
        if let Err(err) = ensure_store_file(&self.store_path) {
            self.set_error(err);
            return;
        }
        match open_in_winc(&self.store_path, None, None, None, self.winc_bin.as_deref()) {
            Ok(target) => self.set_status(format!("Opened storage: {target}")),
            Err(err) => self.set_error(err),
        }
    }

    pub fn handle_key(&mut self, key: KeyEvent) {
        if key.kind != KeyEventKind::Press {
            return;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            self.should_quit = true;
            return;
        }

        let current_mode = self.mode.clone();
        match current_mode {
            InputMode::Normal => self.handle_normal_key(key),
            InputMode::Filter => self.handle_filter_key(key),
            InputMode::EditTitle { tag_id, mut buffer } => match key.code {
                KeyCode::Esc => self.mode = InputMode::Normal,
                KeyCode::Enter => {
                    self.mode = InputMode::Normal;
                    self.action_commit_rename(&tag_id, &buffer);
                }
                KeyCode::Backspace => {
                    buffer.pop();
                    self.mode = InputMode::EditTitle { tag_id, buffer };
                }
                KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                    buffer.push(c);
                    self.mode = InputMode::EditTitle { tag_id, buffer };
                }
                _ => {}
            },
            InputMode::NewComment { mut buffer } => match key.code {
                KeyCode::Esc => self.mode = InputMode::Normal,
                KeyCode::Enter => {
                    self.mode = InputMode::Normal;
                    self.action_commit_new_comment(&buffer);
                }
                KeyCode::Backspace => {
                    buffer.pop();
                    self.mode = InputMode::NewComment { buffer };
                }
                KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                    buffer.push(c);
                    self.mode = InputMode::NewComment { buffer };
                }
                _ => {}
            },
            InputMode::ConfirmDelete { tag_id, .. } => match key.code {
                KeyCode::Char('y') | KeyCode::Char('Y') | KeyCode::Enter => {
                    self.mode = InputMode::Normal;
                    self.action_commit_delete(&tag_id);
                }
                KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => {
                    self.mode = InputMode::Normal;
                    self.set_status("Delete cancelled");
                }
                _ => {}
            },
            InputMode::Help => {
                self.mode = InputMode::Normal;
            }
        }
    }

    fn handle_normal_key(&mut self, key: KeyEvent) {
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        match key.code {
            KeyCode::Char('q') => self.should_quit = true,
            KeyCode::Esc => {
                if !self.filter.is_empty() {
                    self.filter.clear();
                    self.sync_selection(None);
                    self.set_status("Filter cleared");
                } else {
                    self.should_quit = true;
                }
            }
            KeyCode::Up if shift => self.action_reorder(-1),
            KeyCode::Down if shift => self.action_reorder(1),
            KeyCode::Char('K') => self.action_reorder(-1),
            KeyCode::Char('J') => self.action_reorder(1),
            KeyCode::Up | KeyCode::Char('k') => self.move_cursor(-1),
            KeyCode::Down | KeyCode::Char('j') => self.move_cursor(1),
            KeyCode::PageUp => self.move_cursor(-8),
            KeyCode::PageDown => self.move_cursor(8),
            KeyCode::Home | KeyCode::Char('g') => self.jump_to_top(),
            KeyCode::End | KeyCode::Char('G') => self.jump_to_bottom(),
            KeyCode::Enter => self.action_jump(),
            KeyCode::Char('/') => self.mode = InputMode::Filter,
            KeyCode::Char('e') | KeyCode::Char('r') => self.action_begin_rename(),
            KeyCode::Char('n') | KeyCode::Char('a') => self.action_begin_new_comment(),
            KeyCode::Char('d') | KeyCode::Delete => self.action_begin_delete(),
            KeyCode::Char('y') => self.action_copy_link(),
            KeyCode::Char('o') => self.action_open_storage(),
            KeyCode::Char('R') => self.reload_if_changed(true),
            KeyCode::Char('?') => self.mode = InputMode::Help,
            _ => {}
        }
    }

    fn handle_filter_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => {
                self.filter.clear();
                self.sync_selection(None);
                self.mode = InputMode::Normal;
                self.set_status("Filter cleared");
            }
            KeyCode::Enter => {
                self.mode = InputMode::Normal;
                let count = self.filtered_indices().len();
                if self.filter.is_empty() {
                    self.set_status("Filter cleared");
                } else {
                    self.set_status(format!("Filtered: {count} match(es)"));
                }
            }
            KeyCode::Backspace => {
                self.filter.pop();
                self.sync_selection(None);
            }
            KeyCode::Up => self.move_cursor(-1),
            KeyCode::Down => self.move_cursor(1),
            KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.filter.push(c);
                self.sync_selection(None);
            }
            _ => {}
        }
    }

    fn handle_mouse(&mut self, mouse: MouseEvent) {
        if self.mode != InputMode::Normal {
            return;
        }
        match mouse.kind {
            MouseEventKind::ScrollUp => self.move_cursor(-2),
            MouseEventKind::ScrollDown => self.move_cursor(2),
            MouseEventKind::Down(MouseButton::Left) => {
                let area = self.list_inner_area;
                if mouse.column >= area.x
                    && mouse.column < area.x + area.width
                    && mouse.row >= area.y
                    && mouse.row < area.y + area.height
                {
                    let clicked_row = (mouse.row - area.y) as usize + self.list_state.offset();
                    let len = self.filtered_indices().len();
                    if clicked_row < len {
                        self.selected_filtered = clicked_row;
                        self.list_state.select(Some(clicked_row));
                        let now = Instant::now();
                        if let Some((prev_row, prev_time)) = self.last_click {
                            if prev_row == clicked_row
                                && now.duration_since(prev_time) <= DOUBLE_CLICK_WINDOW
                            {
                                self.last_click = None;
                                self.action_jump();
                                return;
                            }
                        }
                        self.last_click = Some((clicked_row, now));
                    }
                }
            }
            _ => {}
        }
    }

    fn preview_for_selected(&mut self) -> Option<PreviewData> {
        let tag = self.selected_tag()?.clone();
        let file_stamp = tag
            .relative_path
            .as_deref()
            .map(|r| resolve_workspace_file(&self.workspace, r))
            .and_then(|p| read_file_stamp(&p));
        let key = PreviewKey {
            tag_id: tag.id.clone(),
            updated_at: tag.updated_at.clone(),
            file_stamp,
        };
        if let Some((cached_key, cached_data)) = &self.preview_cache {
            if *cached_key == key {
                return Some(cached_data.clone());
            }
        }
        let built = build_preview(&self.workspace, &tag);
        self.preview_cache = Some((key, built.clone()));
        Some(built)
    }

    fn render(&mut self, frame: &mut Frame) {
        let area = frame.area();
        let outer = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(1),
                Constraint::Min(5),
                Constraint::Length(2),
            ])
            .split(area);

        self.render_header(frame, outer[0]);

        let split_dir = if area.width >= 96 {
            Direction::Horizontal
        } else {
            Direction::Vertical
        };
        let split_constraints = if split_dir == Direction::Horizontal {
            [Constraint::Percentage(52), Constraint::Percentage(48)]
        } else {
            [Constraint::Percentage(56), Constraint::Percentage(44)]
        };
        let body = Layout::default()
            .direction(split_dir)
            .constraints(split_constraints)
            .split(outer[1]);

        self.render_tag_list(frame, body[0]);
        self.render_preview(frame, body[1]);
        self.render_footer(frame, outer[2]);

        match &self.mode {
            InputMode::EditTitle { buffer, .. } => {
                render_input_modal(
                    frame,
                    area,
                    "Rename Tag (Enter to save, Esc to cancel)",
                    buffer,
                );
            }
            InputMode::NewComment { buffer } => {
                render_input_modal(
                    frame,
                    area,
                    "New Comment Tag (Enter to add, Esc to cancel)",
                    buffer,
                );
            }
            InputMode::ConfirmDelete { title, .. } => {
                render_confirm_modal(
                    frame,
                    area,
                    "Confirm Delete",
                    &format!(
                        "Delete tag \"{}\"?\n\nPress [y] or [Enter] to confirm, [n] or [Esc] to cancel.",
                        sanitize_single_line(title)
                    ),
                );
            }
            InputMode::Help => render_help_modal(frame, area),
            InputMode::Normal | InputMode::Filter => {}
        }
    }

    fn render_header(&self, frame: &mut Frame, area: Rect) {
        let ws_name = self
            .workspace
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| self.workspace.to_string_lossy().to_string());
        let total = self.store.tags.len();
        let shown = self.filtered_indices().len();
        let count_label = if self.filter.trim().is_empty() {
            format!("{total} tags")
        } else {
            format!("{shown}/{total} tags")
        };
        let mode_label = match self.storage_mode {
            StorageMode::Workspace => "workspace",
            StorageMode::Local => "local",
        };

        let mut spans = vec![
            Span::styled(
                " FILE REF TAGS ",
                Style::default()
                    .fg(Color::Black)
                    .bg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::raw(format!("  {ws_name}  •  {count_label}  •  {mode_label}")),
        ];

        if self.mode == InputMode::Filter {
            spans.push(Span::styled(
                format!("  │  /{}_", self.filter),
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            ));
        } else if !self.filter.is_empty() {
            spans.push(Span::styled(
                format!("  │  filter: {}", self.filter),
                Style::default().fg(Color::Yellow),
            ));
        }

        frame.render_widget(Paragraph::new(Line::from(spans)), area);
    }

    fn render_tag_list(&mut self, frame: &mut Frame, area: Rect) {
        let filtered = self.filtered_indices();
        let items: Vec<ListItem> = if filtered.is_empty() {
            let empty_msg = if self.store.tags.is_empty() {
                "No reference tags yet. Use Winc menu/shortcut or press 'n' to add a note."
            } else {
                "No tags match the current filter. Press Esc to clear."
            };
            vec![ListItem::new(Line::from(Span::styled(
                empty_msg,
                Style::default().fg(Color::DarkGray),
            )))]
        } else {
            filtered
                .iter()
                .enumerate()
                .map(|(visible_idx, &store_idx)| {
                    let tag = &self.store.tags[store_idx];
                    format_list_item(visible_idx + 1, tag)
                })
                .collect()
        };

        let title = if self.mode == InputMode::Filter {
            format!(" Tags (Filter: /{}) ", self.filter)
        } else {
            " Tags ".to_string()
        };
        let block = Block::default()
            .title(title)
            .borders(Borders::ALL)
            .border_style(Style::default().fg(if self.mode == InputMode::Filter {
                Color::Yellow
            } else {
                Color::DarkGray
            }));
        self.list_inner_area = block.inner(area);

        let list = List::new(items)
            .block(block)
            .highlight_style(
                Style::default()
                    .bg(Color::DarkGray)
                    .add_modifier(Modifier::BOLD),
            )
            .highlight_symbol("▶ ");

        frame.render_stateful_widget(list, area, &mut self.list_state);
    }

    fn render_preview(&mut self, frame: &mut Frame, area: Rect) {
        let preview = self.preview_for_selected();
        let (title, lines) = match preview {
            None => (
                " Preview ".to_string(),
                vec![Line::from(Span::styled(
                    "Select a reference tag to preview its code or note.",
                    Style::default().fg(Color::DarkGray),
                ))],
            ),
            Some(data) => {
                let mut rendered = Vec::new();
                if let Some(note) = data.note {
                    rendered.push(Line::from(Span::styled(
                        format!("! {note}"),
                        Style::default().fg(Color::Yellow),
                    )));
                    rendered.push(Line::from(""));
                }
                for pl in data.lines {
                    let gutter = match pl.line_no {
                        Some(n) => format!("{n:>4} "),
                        None => "     ".to_string(),
                    };
                    if pl.highlighted {
                        rendered.push(Line::from(vec![
                            Span::styled(
                                format!("▌{gutter}"),
                                Style::default()
                                    .fg(Color::LightMagenta)
                                    .add_modifier(Modifier::BOLD),
                            ),
                            Span::styled(
                                pl.text,
                                Style::default()
                                    .fg(Color::White)
                                    .bg(Color::Rgb(58, 38, 68))
                                    .add_modifier(Modifier::BOLD),
                            ),
                        ]));
                    } else {
                        rendered.push(Line::from(vec![
                            Span::styled(
                                format!(" {gutter}"),
                                Style::default().fg(Color::DarkGray),
                            ),
                            Span::raw(pl.text),
                        ]));
                    }
                }
                (format!(" {} ", data.header), rendered)
            }
        };

        let block = Block::default()
            .title(title)
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Color::DarkGray));
        let paragraph = Paragraph::new(lines)
            .block(block)
            .wrap(Wrap { trim: false });
        frame.render_widget(paragraph, area);
    }

    fn render_footer(&self, frame: &mut Frame, area: Rect) {
        let status_style = if self.status_is_error {
            Style::default()
                .fg(Color::LightRed)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(Color::Green)
        };
        let hints = match self.mode {
            InputMode::Filter => "Type to filter  •  ↑/↓:Move  •  Enter:Apply  •  Esc:Clear",
            _ => {
                "Enter:Jump  /:Filter  J/K:Reorder  e:Rename  n:Note  y:Copy  d:Del  o:JSON  ?:Help  q:Quit"
            }
        };

        let text = vec![
            Line::from(Span::styled(self.status_message.as_str(), status_style)),
            Line::from(Span::styled(hints, Style::default().fg(Color::DarkGray))),
        ];
        frame.render_widget(Paragraph::new(text), area);
    }
}

fn kind_color(kind: TagKind) -> Color {
    match kind {
        TagKind::File => Color::Rgb(59, 130, 246),
        TagKind::FileSnippet => Color::Rgb(236, 72, 153),
        TagKind::GlobalSnippet => Color::Rgb(168, 85, 247),
        TagKind::Comment => Color::Rgb(34, 197, 94),
    }
}

fn format_list_item(num: usize, tag: &RefTag) -> ListItem<'static> {
    let badge_text = format!(" {:<7} ", tag.kind.badge());
    let badge_span = Span::styled(
        badge_text,
        Style::default()
            .fg(Color::Black)
            .bg(kind_color(tag.kind))
            .add_modifier(Modifier::BOLD),
    );

    let title = sanitize_single_line(&tag.title);
    let loc_suffix = match tag.kind {
        TagKind::Comment => String::new(),
        TagKind::File => tag
            .relative_path
            .as_deref()
            .map(|p| format!("  {p}"))
            .unwrap_or_default(),
        TagKind::FileSnippet | TagKind::GlobalSnippet => {
            if let Some(p) = tag.relative_path.as_deref() {
                match (tag.start_line, tag.end_line) {
                    (Some(s), Some(e)) if e > s => format!("  {p}:{s}-{e}"),
                    (Some(s), _) => format!("  {p}:{s}"),
                    _ => format!("  {p}"),
                }
            } else {
                String::new()
            }
        }
    };

    ListItem::new(Line::from(vec![
        Span::styled(format!("{num:>2} "), Style::default().fg(Color::DarkGray)),
        badge_span,
        Span::raw(" "),
        Span::styled(title, Style::default().add_modifier(Modifier::BOLD)),
        Span::styled(loc_suffix, Style::default().fg(Color::Cyan)),
    ]))
}

fn build_preview(workspace: &Path, tag: &RefTag) -> PreviewData {
    if tag.kind == TagKind::Comment {
        let mut lines = vec![PreviewLine {
            line_no: None,
            text: tag.title.clone(),
            highlighted: false,
        }];
        if !tag.updated_at.is_empty() {
            lines.push(PreviewLine {
                line_no: None,
                text: String::new(),
                highlighted: false,
            });
            lines.push(PreviewLine {
                line_no: None,
                text: format!("Updated: {}", tag.updated_at),
                highlighted: false,
            });
        }
        return PreviewData {
            header: "Comment".to_string(),
            note: None,
            lines,
        };
    }

    match locate_tag(workspace, tag) {
        Ok(loc) => {
            let header = match (loc.start_line, loc.end_line) {
                (Some(s), Some(e)) if e > s => format!("{}:{s}-{e}", loc.relative_path),
                (Some(s), _) => format!("{}:{s}", loc.relative_path),
                _ => loc.relative_path.clone(),
            };
            let Ok(content) = fs::read_to_string(&loc.file_path) else {
                return PreviewData {
                    header,
                    note: Some("Unable to read file for preview".to_string()),
                    lines: Vec::new(),
                };
            };
            let all_lines: Vec<&str> = content.lines().collect();
            if all_lines.is_empty() {
                return PreviewData {
                    header,
                    note: Some("(empty file)".to_string()),
                    lines: Vec::new(),
                };
            }
            let start = loc.start_line.unwrap_or(1).max(1);
            let end = loc.end_line.unwrap_or(start).max(start);
            let win_start = start.saturating_sub(PREVIEW_CONTEXT_BEFORE).max(1);
            let win_end = (end + PREVIEW_CONTEXT_AFTER).min(all_lines.len());
            let highlight_range = loc.start_line.is_some();

            let mut lines = Vec::with_capacity(win_end.saturating_sub(win_start) + 1);
            for line_no in win_start..=win_end {
                let text = all_lines[line_no - 1].replace('\t', "    ");
                lines.push(PreviewLine {
                    line_no: Some(line_no),
                    text,
                    highlighted: highlight_range && line_no >= start && line_no <= end,
                });
            }
            PreviewData {
                header,
                note: loc.note,
                lines,
            }
        }
        Err(err) => {
            let mut lines = Vec::new();
            if let Some(snippet) = tag.snippet.as_deref() {
                for l in snippet.lines() {
                    lines.push(PreviewLine {
                        line_no: None,
                        text: l.to_string(),
                        highlighted: true,
                    });
                }
            }
            PreviewData {
                header: tag
                    .relative_path
                    .clone()
                    .unwrap_or_else(|| tag.kind.badge().to_string()),
                note: Some(err),
                lines,
            }
        }
    }
}

fn render_input_modal(frame: &mut Frame, area: Rect, title: &str, buffer: &str) {
    let popup = centered_rect(72, 5, area);
    frame.render_widget(Clear, popup);
    let block = Block::default()
        .title(format!(" {title} "))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::Yellow));
    let p = Paragraph::new(format!("{buffer}▏"))
        .block(block)
        .wrap(Wrap { trim: false });
    frame.render_widget(p, popup);
}

fn render_confirm_modal(frame: &mut Frame, area: Rect, title: &str, message: &str) {
    let popup = centered_rect(64, 7, area);
    frame.render_widget(Clear, popup);
    let block = Block::default()
        .title(format!(" {title} "))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::LightRed));
    let p = Paragraph::new(message)
        .block(block)
        .wrap(Wrap { trim: false });
    frame.render_widget(p, popup);
}

fn render_help_modal(frame: &mut Frame, area: Rect) {
    let popup = centered_rect(76, 17, area);
    frame.render_widget(Clear, popup);
    let help_text = "\
Navigation:
  ↑ / ↓  or  j / k      Move selection (mouse scroll / click supported)
  g / G  or  Home/End   Jump to top / bottom
  Enter / Double-click  Relocate snippet and jump in Winc
  /                     Live fuzzy filter (Esc clears filter)

Manage Tags:
  Shift+↑/↓  or  K / J  Move tag up / down (when unfiltered)
  e  or  r              Rename selected tag
  n  or  a              Add new Comment tag
  y                     Copy reference link to clipboard
  d  or  Delete         Delete selected tag (with confirmation)
  o                     Open backing JSON file in Winc
  R                     Force reload from disk (auto-reloads on change)
  ?  /  q               Toggle help / Quit";
    let block = Block::default()
        .title(" Keybindings (press any key to close) ")
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::Cyan));
    let p = Paragraph::new(help_text).block(block);
    frame.render_widget(p, popup);
}

fn centered_rect(percent_x: u16, height: u16, area: Rect) -> Rect {
    let h = height.min(area.height.saturating_sub(2)).max(3);
    let top_margin = area.height.saturating_sub(h) / 2;
    let vertical = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(top_margin),
            Constraint::Length(h),
            Constraint::Min(0),
        ])
        .split(area);
    let side = (100u16.saturating_sub(percent_x)) / 2;
    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage(side),
            Constraint::Percentage(percent_x),
            Constraint::Percentage(side),
        ])
        .split(vertical[1])[1]
}

fn read_file_stamp(path: &Path) -> Option<FileStamp> {
    let meta = fs::metadata(path).ok()?;
    Some(FileStamp {
        modified: meta.modified().ok(),
        len: meta.len(),
    })
}

fn copy_to_clipboard(text: &str) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    let candidates: &[(&str, &[&str])] = &[("pbcopy", &[])];

    #[cfg(target_os = "windows")]
    let candidates: &[(&str, &[&str])] = &[("clip", &[])];

    #[cfg(all(unix, not(target_os = "macos")))]
    let candidates: &[(&str, &[&str])] = &[
        ("wl-copy", &[]),
        ("xclip", &["-selection", "clipboard"]),
        ("xsel", &["--clipboard", "--input"]),
    ];

    let mut last_err = "no clipboard tool found".to_string();
    for (bin, args) in candidates {
        match Command::new(bin)
            .args(*args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(mut child) => {
                if let Some(stdin) = child.stdin.as_mut() {
                    let _ = stdin.write_all(text.as_bytes());
                }
                if let Ok(status) = child.wait() {
                    if status.success() {
                        return Ok(());
                    }
                    last_err = format!("{bin} exited with {status}");
                }
            }
            Err(e) => last_err = e.to_string(),
        }
    }
    Err(last_err)
}

struct TerminalGuard {
    terminal: Terminal<CrosstermBackend<Stdout>>,
}

impl TerminalGuard {
    fn enter() -> Result<Self, String> {
        enable_raw_mode().map_err(|e| format!("failed to enable raw mode: {e}"))?;
        let mut stdout = io::stdout();
        if let Err(e) = execute!(stdout, EnterAlternateScreen, EnableMouseCapture) {
            let _ = disable_raw_mode();
            return Err(format!("failed to enter alternate screen: {e}"));
        }
        let backend = CrosstermBackend::new(stdout);
        let terminal = Terminal::new(backend).map_err(|e| {
            let _ = disable_raw_mode();
            format!("failed to initialize terminal: {e}")
        })?;
        Ok(Self { terminal })
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let _ = execute!(
            self.terminal.backend_mut(),
            LeaveAlternateScreen,
            DisableMouseCapture
        );
        let _ = self.terminal.show_cursor();
    }
}

pub fn run_tui(cfg: TuiConfig) -> Result<(), String> {
    if !io::stdout().is_terminal() {
        return Err("tui requires an interactive terminal".to_string());
    }
    let mut app = TuiApp::new(cfg)?;
    let mut guard = TerminalGuard::enter()?;

    while !app.should_quit {
        app.reload_if_changed(false);
        guard
            .terminal
            .draw(|f| app.render(f))
            .map_err(|e| format!("terminal draw error: {e}"))?;

        if event::poll(POLL_INTERVAL).map_err(|e| format!("event poll error: {e}"))? {
            match event::read().map_err(|e| format!("event read error: {e}"))? {
                Event::Key(key) => app.handle_key(key),
                Event::Mouse(mouse) => app.handle_mouse(mouse),
                Event::Resize(_, _) => {}
                _ => {}
            }
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::UNIX_EPOCH;

    fn temp_ws(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("winc-ref-tags-tui-{label}-{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    #[test]
    fn tui_state_supports_add_filter_rename_reorder_delete_and_preview() {
        let ws = temp_ws("state");
        fs::write(ws.join("main.rs"), "fn alpha() {}\nfn beta() {}\n").unwrap();
        let store_path = resolve_storage_path(&ws, StorageMode::Workspace).unwrap();
        let now = now_iso8601_utc();
        let store = TagStore {
            version: 1,
            tags: vec![
                RefTag {
                    id: "t_a".into(),
                    kind: TagKind::FileSnippet,
                    title: "Alpha fn".into(),
                    relative_path: Some("main.rs".into()),
                    start_line: Some(1),
                    start_column: Some(1),
                    end_line: Some(1),
                    end_column: Some(14),
                    snippet: Some("fn alpha() {}".into()),
                    context_before: None,
                    context_after: Some("fn beta() {}".into()),
                    created_at: now.clone(),
                    updated_at: now.clone(),
                },
                RefTag {
                    id: "t_b".into(),
                    kind: TagKind::File,
                    title: "Main file".into(),
                    relative_path: Some("main.rs".into()),
                    start_line: None,
                    start_column: None,
                    end_line: None,
                    end_column: None,
                    snippet: None,
                    context_before: None,
                    context_after: None,
                    created_at: now.clone(),
                    updated_at: now,
                },
            ],
        };
        save_store(&store_path, &store).unwrap();

        let mut app = TuiApp::new(TuiConfig {
            workspace: ws.clone(),
            storage_mode: StorageMode::Workspace,
            link_format: LinkFormat::PathLine,
            winc_bin: None,
        })
        .unwrap();

        // Preview highlights line 1 for Alpha fn
        let preview = app.preview_for_selected().unwrap();
        assert_eq!(preview.header, "main.rs:1");
        assert!(preview.lines[0].highlighted);

        // Filter to "Main file" (matches only t_b, not t_a which also lives in main.rs)
        app.handle_key(key(KeyCode::Char('/')));
        for c in "Main file".chars() {
            app.handle_key(key(KeyCode::Char(c)));
        }
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.filtered_indices().len(), 1);
        assert_eq!(app.selected_tag().unwrap().id, "t_b");

        // Clear filter with Esc
        app.handle_key(key(KeyCode::Esc));
        assert_eq!(app.filtered_indices().len(), 2);

        // Verify responsive render on both wide (bottom dock) and narrow (side dock) terminals
        for (w, h) in [(120, 30), (70, 28)] {
            let backend = ratatui::backend::TestBackend::new(w, h);
            let mut terminal = Terminal::new(backend).unwrap();
            terminal.draw(|f| app.render(f)).unwrap();
        }

        // Reorder first item down with Shift+J ('J')
        app.handle_key(key(KeyCode::Char('J')));
        assert_eq!(app.store.tags[1].id, "t_a");

        // Add comment via 'n'
        app.handle_key(key(KeyCode::Char('n')));
        for c in "Check error path".chars() {
            app.handle_key(key(KeyCode::Char(c)));
        }
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.store.tags.len(), 3);
        assert_eq!(app.selected_tag().unwrap().kind, TagKind::Comment);

        // Rename comment via 'e'
        app.handle_key(key(KeyCode::Char('e')));
        app.handle_key(key(KeyCode::Char('!')));
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.selected_tag().unwrap().title, "Check error path!");

        // Delete comment via 'd' + 'y'
        app.handle_key(key(KeyCode::Char('d')));
        app.handle_key(key(KeyCode::Char('y')));
        assert_eq!(app.store.tags.len(), 2);

        let _ = fs::remove_dir_all(&ws);
    }

    #[test]
    fn tui_auto_reloads_when_backing_json_changes_externally() {
        let ws = temp_ws("watch");
        let store_path = resolve_storage_path(&ws, StorageMode::Workspace).unwrap();
        ensure_store_file(&store_path).unwrap();

        let mut app = TuiApp::new(TuiConfig {
            workspace: ws.clone(),
            storage_mode: StorageMode::Workspace,
            link_format: LinkFormat::PathLine,
            winc_bin: None,
        })
        .unwrap();
        assert_eq!(app.store.tags.len(), 0);

        // Simulate external Winc command adding a tag
        let now = now_iso8601_utc();
        let updated = TagStore {
            version: 1,
            tags: vec![RefTag {
                id: "t_ext".into(),
                kind: TagKind::Comment,
                title: "Added externally".into(),
                relative_path: None,
                start_line: None,
                start_column: None,
                end_line: None,
                end_column: None,
                snippet: None,
                context_before: None,
                context_after: None,
                created_at: now.clone(),
                updated_at: now,
            }],
        };
        save_store(&store_path, &updated).unwrap();

        app.reload_if_changed(false);
        assert_eq!(app.store.tags.len(), 1);
        assert_eq!(app.selected_tag().unwrap().id, "t_ext");

        let _ = fs::remove_dir_all(&ws);
    }
}
