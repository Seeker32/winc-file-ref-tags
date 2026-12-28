use crate::json::{self, JsonValue};
use crate::jump::open_in_winc;
use crate::link::{LinkFormat, copy_to_clipboard, format_tag_link, language_from_path};
use crate::locator::locate_tag;
use crate::model::{
    RefTag, TagKind, TagStore, generate_tag_id, now_iso8601_utc, sanitize_single_line,
    truncate_chars,
};
use crate::storage::{
    StorageMode, ensure_store_file, load_store, resolve_storage_path, resolve_workspace_file,
    save_store, to_relative_path,
};
use std::collections::BTreeSet;
use std::env;
use std::fs;
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime};

const WATCH_POLL_INTERVAL: Duration = Duration::from_millis(400);
const SIDEBAR_PREVIEW_MAX_LINES: usize = 8;
const BOARD_PREVIEW_MAX_LINES: usize = 18;

pub struct ServeConfig {
    pub workspace: Option<PathBuf>,
    pub storage_mode: StorageMode,
    pub link_format: LinkFormat,
    pub winc_bin: Option<String>,
    pub dry_run: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct FileStamp {
    modified: Option<SystemTime>,
    len: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KindFilter {
    All,
    File,
    FileSnippet,
    GlobalSnippet,
    Comment,
}

impl KindFilter {
    fn matches(self, kind: TagKind) -> bool {
        match self {
            KindFilter::All => true,
            KindFilter::File => kind == TagKind::File,
            KindFilter::FileSnippet => kind == TagKind::FileSnippet,
            KindFilter::GlobalSnippet => kind == TagKind::GlobalSnippet,
            KindFilter::Comment => kind == TagKind::Comment,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum EditMode {
    None,
    NewComment { value: String },
    Rename { tag_id: String, value: String },
    ConfirmDelete { tag_id: String, title: String },
}

#[derive(Clone, Copy)]
struct Labels {
    zh: bool,
}

impl Labels {
    fn heading(self) -> &'static str {
        if self.zh {
            "代码引用标签"
        } else {
            "File Ref Tags"
        }
    }

    fn search_placeholder(self) -> &'static str {
        if self.zh {
            "搜索标题、文件路径或代码片段…"
        } else {
            "Filter by title, path, or snippet..."
        }
    }

    fn clear(self) -> &'static str {
        if self.zh { "清除" } else { "Clear" }
    }

    fn add_note(self) -> &'static str {
        if self.zh { "+ 备注" } else { "+ Note" }
    }

    fn add_active_file(self) -> &'static str {
        if self.zh {
            "+ 当前文件"
        } else {
            "+ Current File"
        }
    }

    fn open_json(self) -> &'static str {
        if self.zh { "JSON" } else { "JSON" }
    }

    fn refresh(self) -> &'static str {
        if self.zh { "刷新" } else { "Refresh" }
    }

    fn filter_all(self) -> &'static str {
        if self.zh { "全部" } else { "All" }
    }

    fn filter_file(self) -> &'static str {
        if self.zh { "文件" } else { "File" }
    }

    fn filter_snippet(self) -> &'static str {
        if self.zh { "片段" } else { "Snippet" }
    }

    fn filter_global(self) -> &'static str {
        if self.zh { "全局" } else { "Global" }
    }

    fn filter_comment(self) -> &'static str {
        if self.zh { "备注" } else { "Note" }
    }

    fn jump(self) -> &'static str {
        if self.zh { "跳转" } else { "Jump" }
    }

    fn copy(self) -> &'static str {
        if self.zh { "复制链接" } else { "Copy Link" }
    }

    fn copy_short(self) -> &'static str {
        if self.zh { "复制" } else { "Copy" }
    }

    fn rename(self) -> &'static str {
        if self.zh { "改名" } else { "Rename" }
    }

    fn delete(self) -> &'static str {
        if self.zh { "删除" } else { "Delete" }
    }

    fn save(self) -> &'static str {
        if self.zh { "保存" } else { "Save" }
    }

    fn add(self) -> &'static str {
        if self.zh { "添加" } else { "Add" }
    }

    fn cancel(self) -> &'static str {
        if self.zh { "取消" } else { "Cancel" }
    }

    fn confirm_delete(self) -> &'static str {
        if self.zh {
            "确认删除"
        } else {
            "Confirm Delete"
        }
    }

    fn empty_store(self) -> &'static str {
        if self.zh {
            "还没有引用标签。在编辑器中选中代码后使用右键菜单或快捷键添加，或点击上方「+ 备注」。"
        } else {
            "No reference tags yet. Select code in the editor and use the context menu or shortcut to add one, or click '+ Note' above."
        }
    }

    fn empty_filtered(self) -> &'static str {
        if self.zh {
            "没有匹配当前筛选条件的引用标签。"
        } else {
            "No reference tags match the current filter."
        }
    }

    fn rename_label(self) -> &'static str {
        if self.zh {
            "重命名标签"
        } else {
            "Rename Tag"
        }
    }

    fn new_comment_label(self) -> &'static str {
        if self.zh {
            "新建备注标签"
        } else {
            "New Comment Tag"
        }
    }

    fn new_comment_placeholder(self) -> &'static str {
        if self.zh {
            "输入阅读备注或提示，回车保存…"
        } else {
            "Enter a reading note or reminder, press Enter to save..."
        }
    }

    fn preview_hint(self) -> &'static str {
        if self.zh {
            "双击条目或点击「跳转」可自动抗漂移定位到代码位置。"
        } else {
            "Double-click an item or click Jump for drift-resistant navigation."
        }
    }
}

pub struct ServeApp<W: Write> {
    workspace: PathBuf,
    storage_mode: StorageMode,
    link_format: LinkFormat,
    winc_bin: Option<String>,
    dry_run: bool,
    locale_zh: bool,
    store_path: PathBuf,
    store: TagStore,
    last_stamp: Option<FileStamp>,
    open_pages: BTreeSet<String>,
    filter: String,
    kind_filter: KindFilter,
    selected_id: Option<String>,
    edit_mode: EditMode,
    active_file: Option<PathBuf>,
    status_note: Option<String>,
    writer: W,
}

impl<W: Write> ServeApp<W> {
    pub fn new(cfg: ServeConfig, writer: W) -> Result<Self, String> {
        let workspace = cfg
            .workspace
            .unwrap_or_else(|| env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
        let store_path = resolve_storage_path(&workspace, cfg.storage_mode)?;
        let store = load_store(&store_path).unwrap_or_default();
        let last_stamp = read_file_stamp(&store_path);
        let selected_id = store.tags.first().map(|t| t.id.clone());

        Ok(Self {
            workspace,
            storage_mode: cfg.storage_mode,
            link_format: cfg.link_format,
            winc_bin: cfg.winc_bin,
            dry_run: cfg.dry_run,
            locale_zh: false,
            store_path,
            store,
            last_stamp,
            open_pages: BTreeSet::new(),
            filter: String::new(),
            kind_filter: KindFilter::All,
            selected_id,
            edit_mode: EditMode::None,
            active_file: None,
            status_note: None,
            writer,
        })
    }

    fn labels(&self) -> Labels {
        Labels { zh: self.locale_zh }
    }

    pub fn handle_message(&mut self, msg: &JsonValue) -> Result<bool, String> {
        let Some(method) = msg.get("method").and_then(JsonValue::as_str) else {
            return Ok(true);
        };
        let empty = JsonValue::Object(Vec::new());
        let params = msg.get("params").unwrap_or(&empty);

        match method {
            "winc/exit" => return Ok(false),
            "winc/initialize" => {
                self.apply_locale(params.get("locale").and_then(JsonValue::as_str));
                self.apply_settings(params.get("settings"));
                self.apply_workspace_from_params(params);
                self.reload_store(true);
                self.render_all_open_pages()?;
            }
            "winc/settingsChanged" => {
                self.apply_settings(params.get("settings"));
                self.refresh_store_path();
                self.reload_store(true);
                self.render_all_open_pages()?;
            }
            "winc/workspaceChanged" | "winc/foldersChanged" => {
                self.apply_workspace_from_params(params);
                self.reload_store(true);
                self.render_all_open_pages()?;
            }
            "winc/pageOpened" => {
                if let Some(page) = params.get("page").and_then(JsonValue::as_str) {
                    self.open_pages.insert(page.to_string());
                    self.reload_store(false);
                    self.render_page(page)?;
                    self.send_badge(page)?;
                }
            }
            "winc/pageClosed" => {
                if let Some(page) = params.get("page").and_then(JsonValue::as_str) {
                    self.open_pages.remove(page);
                }
            }
            "winc/focused" | "winc/filesChanged" | "winc/documentSaved" => {
                if self.reload_store(false) {
                    self.render_all_open_pages()?;
                }
            }
            "winc/activeEditorChanged" => {
                let path = extract_editor_path(params);
                let changed_active = path != self.active_file;
                self.active_file = path;
                let reloaded = self.reload_store(false);
                if (changed_active || reloaded) && !self.open_pages.is_empty() {
                    self.render_all_open_pages()?;
                }
            }
            "winc/input" => {
                let id = params.get("id").and_then(JsonValue::as_str).unwrap_or("");
                let value = params
                    .get("value")
                    .and_then(JsonValue::as_str)
                    .unwrap_or("")
                    .to_string();
                match id {
                    "search" => {
                        self.filter = value;
                        self.ensure_valid_selection();
                        self.render_all_open_pages()?;
                    }
                    "inline_input" => match &mut self.edit_mode {
                        EditMode::NewComment { value: buf } => *buf = value,
                        EditMode::Rename { value: buf, .. } => *buf = value,
                        _ => {}
                    },
                    _ => {}
                }
            }
            "winc/submit" => {
                let id = params.get("id").and_then(JsonValue::as_str).unwrap_or("");
                let value = params.get("value").and_then(JsonValue::as_str);
                match id {
                    "search" => {
                        if let Some(v) = value {
                            self.filter = v.to_string();
                            self.ensure_valid_selection();
                        }
                        self.action_jump_selected()?;
                        self.render_all_open_pages()?;
                    }
                    "inline_input" => {
                        if let Some(v) = value {
                            match &mut self.edit_mode {
                                EditMode::NewComment { value: buf } => *buf = v.to_string(),
                                EditMode::Rename { value: buf, .. } => *buf = v.to_string(),
                                _ => {}
                            }
                        }
                        self.action_commit_inline()?;
                        self.render_all_open_pages()?;
                    }
                    _ => {}
                }
            }
            "winc/change" => {
                let id = params.get("id").and_then(JsonValue::as_str).unwrap_or("");
                if id == "tag_tree" {
                    if let Some(item) = params
                        .get("selected")
                        .or_else(|| params.get("item"))
                        .and_then(JsonValue::as_str)
                    {
                        self.selected_id = Some(item.to_string());
                        if matches!(self.edit_mode, EditMode::ConfirmDelete { .. }) {
                            self.edit_mode = EditMode::None;
                        }
                        self.render_all_open_pages()?;
                    }
                }
            }
            "winc/activate" => {
                let id = params.get("id").and_then(JsonValue::as_str).unwrap_or("");
                if id == "tag_tree" {
                    if let Some(item) = params
                        .get("item")
                        .or_else(|| params.get("selected"))
                        .and_then(JsonValue::as_str)
                    {
                        self.selected_id = Some(item.to_string());
                    }
                    self.action_jump_selected()?;
                    self.render_all_open_pages()?;
                }
            }
            "winc/click" => {
                self.handle_click(params)?;
            }
            "winc/action" => {
                let action = params
                    .get("action")
                    .and_then(JsonValue::as_str)
                    .unwrap_or("");
                match action {
                    "refresh" => {
                        self.reload_store(true);
                        self.render_all_open_pages()?;
                    }
                    "new-comment" => {
                        self.edit_mode = EditMode::NewComment {
                            value: String::new(),
                        };
                        self.render_all_open_pages()?;
                    }
                    _ => {}
                }
            }
            _ => {}
        }

        Ok(true)
    }

    pub fn poll_store_changes(&mut self) -> Result<(), String> {
        if self.open_pages.is_empty() {
            return Ok(());
        }
        if self.reload_store(false) {
            self.render_all_open_pages()?;
        }
        Ok(())
    }

    fn handle_click(&mut self, params: &JsonValue) -> Result<(), String> {
        let id = params.get("id").and_then(JsonValue::as_str).unwrap_or("");
        match id {
            "tag_tree" => {
                if let Some(item) = params
                    .get("item")
                    .or_else(|| params.get("selected"))
                    .and_then(JsonValue::as_str)
                {
                    self.selected_id = Some(item.to_string());
                    if matches!(self.edit_mode, EditMode::ConfirmDelete { .. }) {
                        self.edit_mode = EditMode::None;
                    }
                    self.render_all_open_pages()?;
                }
            }
            "filter:all" => {
                self.kind_filter = KindFilter::All;
                self.ensure_valid_selection();
                self.render_all_open_pages()?;
            }
            "filter:file" => {
                self.kind_filter = KindFilter::File;
                self.ensure_valid_selection();
                self.render_all_open_pages()?;
            }
            "filter:snippet" => {
                self.kind_filter = KindFilter::FileSnippet;
                self.ensure_valid_selection();
                self.render_all_open_pages()?;
            }
            "filter:global" => {
                self.kind_filter = KindFilter::GlobalSnippet;
                self.ensure_valid_selection();
                self.render_all_open_pages()?;
            }
            "filter:comment" => {
                self.kind_filter = KindFilter::Comment;
                self.ensure_valid_selection();
                self.render_all_open_pages()?;
            }
            "btn:clear_filter" => {
                self.filter.clear();
                self.kind_filter = KindFilter::All;
                self.ensure_valid_selection();
                self.render_all_open_pages()?;
            }
            "btn:jump" => {
                self.action_jump_selected()?;
                self.render_all_open_pages()?;
            }
            "btn:copy_link" => {
                self.action_copy_selected_link()?;
                self.render_all_open_pages()?;
            }
            "btn:move_up" => {
                self.action_move_selected(-1)?;
                self.render_all_open_pages()?;
            }
            "btn:move_down" => {
                self.action_move_selected(1)?;
                self.render_all_open_pages()?;
            }
            "btn:rename" => {
                if let Some(tag) = self.selected_tag().cloned() {
                    self.edit_mode = EditMode::Rename {
                        tag_id: tag.id,
                        value: tag.title,
                    };
                    self.render_all_open_pages()?;
                }
            }
            "btn:new_comment" => {
                self.edit_mode = EditMode::NewComment {
                    value: String::new(),
                };
                self.render_all_open_pages()?;
            }
            "btn:add_active_file" => {
                self.action_add_active_file()?;
                self.render_all_open_pages()?;
            }
            "btn:delete" => {
                if let Some(tag) = self.selected_tag().cloned() {
                    self.edit_mode = EditMode::ConfirmDelete {
                        tag_id: tag.id,
                        title: tag.title,
                    };
                    self.render_all_open_pages()?;
                }
            }
            "btn:confirm_delete" => {
                self.action_confirm_delete()?;
                self.render_all_open_pages()?;
            }
            "btn:inline_save" => {
                self.action_commit_inline()?;
                self.render_all_open_pages()?;
            }
            "btn:inline_cancel" => {
                self.edit_mode = EditMode::None;
                self.render_all_open_pages()?;
            }
            "btn:open_storage" => {
                self.action_open_storage()?;
                self.render_all_open_pages()?;
            }
            "btn:refresh" => {
                self.reload_store(true);
                let msg = if self.locale_zh {
                    format!("已刷新（共 {} 条引用标签）", self.store.tags.len())
                } else {
                    format!("Reloaded ({} tags)", self.store.tags.len())
                };
                self.status_note = Some(msg);
                self.render_all_open_pages()?;
            }
            _ => {}
        }
        Ok(())
    }

    fn apply_locale(&mut self, locale: Option<&str>) {
        if let Some(loc) = locale {
            self.locale_zh = loc.to_ascii_lowercase().starts_with("zh");
        }
    }

    fn apply_settings(&mut self, settings: Option<&JsonValue>) {
        let Some(settings) = settings else {
            return;
        };
        if let Some(mode_str) = settings.get("storageMode").and_then(JsonValue::as_str) {
            if let Ok(mode) = StorageMode::from_str(mode_str) {
                self.storage_mode = mode;
            }
        }
        if let Some(fmt_str) = settings
            .get("defaultLinkFormat")
            .and_then(JsonValue::as_str)
        {
            if let Ok(fmt) = LinkFormat::from_str(fmt_str) {
                self.link_format = fmt;
            }
        }
    }

    fn apply_workspace_from_params(&mut self, params: &JsonValue) {
        if let Some(ws) = extract_workspace_path(params) {
            self.workspace = ws;
            self.refresh_store_path();
        }
    }

    fn refresh_store_path(&mut self) {
        if let Ok(path) = resolve_storage_path(&self.workspace, self.storage_mode) {
            if path != self.store_path {
                self.store_path = path;
                self.last_stamp = None;
            }
        }
    }

    fn reload_store(&mut self, force: bool) -> bool {
        let stamp = read_file_stamp(&self.store_path);
        if !force && stamp == self.last_stamp {
            return false;
        }
        match load_store(&self.store_path) {
            Ok(store) => {
                self.store = store;
                self.last_stamp = stamp;
                self.ensure_valid_selection();
                true
            }
            Err(err) => {
                self.status_note = Some(format!("Load error: {err}"));
                false
            }
        }
    }

    fn save_current_store(&mut self) -> Result<(), String> {
        save_store(&self.store_path, &self.store)?;
        self.last_stamp = read_file_stamp(&self.store_path);
        Ok(())
    }

    fn filtered_indices(&self) -> Vec<usize> {
        let q = self.filter.trim().to_ascii_lowercase();
        let terms: Vec<&str> = q.split_whitespace().collect();
        self.store
            .tags
            .iter()
            .enumerate()
            .filter(|(_, tag)| {
                if !self.kind_filter.matches(tag.kind) {
                    return false;
                }
                if terms.is_empty() {
                    return true;
                }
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

    fn ensure_valid_selection(&mut self) {
        let filtered = self.filtered_indices();
        if filtered.is_empty() {
            self.selected_id = None;
            return;
        }
        if let Some(ref sel) = self.selected_id {
            if filtered.iter().any(|&i| self.store.tags[i].id == *sel) {
                return;
            }
        }
        self.selected_id = Some(self.store.tags[filtered[0]].id.clone());
    }

    fn selected_tag_index(&self) -> Option<usize> {
        let sel = self.selected_id.as_deref()?;
        self.store.tags.iter().position(|t| t.id == sel)
    }

    fn selected_tag(&self) -> Option<&RefTag> {
        self.selected_tag_index()
            .and_then(|idx| self.store.tags.get(idx))
    }

    fn action_jump_selected(&mut self) -> Result<(), String> {
        let Some(idx) = self.selected_tag_index() else {
            return Ok(());
        };
        if self.store.tags[idx].kind == TagKind::Comment {
            let msg = format!("[Comment] {}", self.store.tags[idx].title);
            self.status_note = Some(msg.clone());
            self.send_notify(&msg)?;
            return Ok(());
        }

        match locate_tag(&self.workspace, &self.store.tags[idx]) {
            Ok(loc) => {
                if loc.relocated && !loc.fallback_used {
                    let tag = &mut self.store.tags[idx];
                    tag.relative_path = Some(loc.relative_path.clone());
                    tag.start_line = loc.start_line;
                    tag.start_column = loc.start_column;
                    tag.end_line = loc.end_line;
                    tag.end_column = loc.end_column;
                    tag.updated_at = now_iso8601_utc();
                    let _ = self.save_current_store();
                }

                if !self.dry_run {
                    if let Err(err) = open_in_winc(
                        &loc.file_path,
                        loc.start_line,
                        loc.start_column,
                        loc.end_line,
                        self.winc_bin.as_deref(),
                    ) {
                        self.status_note = Some(err.clone());
                        self.send_notify(&err)?;
                        return Ok(());
                    }
                }

                let rel_display = match (loc.start_line, loc.end_line) {
                    (Some(s), Some(e)) if e > s => format!("{}:{s}-{e}", loc.relative_path),
                    (Some(s), _) => format!("{}:{s}", loc.relative_path),
                    _ => loc.relative_path.clone(),
                };
                let msg = if let Some(note) = loc.note {
                    let m = format!("Jumped to {rel_display} ({note})");
                    self.send_notify(&m)?;
                    m
                } else if self.locale_zh {
                    format!("已跳转：{rel_display}")
                } else {
                    format!("Jumped to {rel_display}")
                };
                self.status_note = Some(msg);
            }
            Err(err) => {
                self.status_note = Some(err.clone());
                self.send_notify(&err)?;
            }
        }
        Ok(())
    }

    fn action_copy_selected_link(&mut self) -> Result<(), String> {
        let Some(tag) = self.selected_tag().cloned() else {
            return Ok(());
        };
        let mut effective = tag.clone();
        let abs = if tag.kind != TagKind::Comment {
            if let Ok(loc) = locate_tag(&self.workspace, &tag) {
                effective.relative_path = Some(loc.relative_path);
                effective.start_line = loc.start_line;
                effective.end_line = loc.end_line;
                Some(loc.file_path.to_string_lossy().to_string())
            } else {
                tag.relative_path
                    .as_deref()
                    .map(|r| resolve_workspace_file(&self.workspace, r).to_string_lossy().to_string())
            }
        } else {
            None
        };

        let formatted = format_tag_link(&effective, abs.as_deref(), self.link_format);
        if self.dry_run {
            let msg = format!("Copied: {formatted}");
            self.status_note = Some(msg.clone());
            self.send_notify(&msg)?;
            return Ok(());
        }

        match copy_to_clipboard(&formatted) {
            Ok(()) => {
                let msg = if self.locale_zh {
                    format!("已复制链接：{}", truncate_chars(&formatted, 80))
                } else {
                    format!("Copied: {}", truncate_chars(&formatted, 80))
                };
                self.status_note = Some(msg.clone());
                self.send_notify(&msg)?;
            }
            Err(err) => {
                let msg = format!("Clipboard error: {err}");
                self.status_note = Some(msg.clone());
                self.send_notify(&msg)?;
            }
        }
        Ok(())
    }

    fn action_move_selected(&mut self, delta: isize) -> Result<(), String> {
        if !self.filter.trim().is_empty() || self.kind_filter != KindFilter::All {
            return Ok(());
        }
        let Some(idx) = self.selected_tag_index() else {
            return Ok(());
        };
        let target = if delta < 0 {
            if idx == 0 {
                return Ok(());
            }
            idx - 1
        } else {
            if idx + 1 >= self.store.tags.len() {
                return Ok(());
            }
            idx + 1
        };
        self.store.tags.swap(idx, target);
        if let Err(err) = self.save_current_store() {
            self.status_note = Some(err.clone());
            self.send_notify(&err)?;
        }
        Ok(())
    }

    fn action_commit_inline(&mut self) -> Result<(), String> {
        let mode = std::mem::replace(&mut self.edit_mode, EditMode::None);
        match mode {
            EditMode::NewComment { value } => {
                let text = value.trim().to_string();
                if text.is_empty() {
                    return Ok(());
                }
                let now = now_iso8601_utc();
                let id = generate_tag_id(&self.store.tags);
                self.store.tags.push(RefTag {
                    id: id.clone(),
                    kind: TagKind::Comment,
                    title: text.clone(),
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
                if let Err(err) = self.save_current_store() {
                    self.status_note = Some(err.clone());
                    self.send_notify(&err)?;
                    return Ok(());
                }
                self.selected_id = Some(id);
                let msg = if self.locale_zh {
                    format!("已添加备注：{text}")
                } else {
                    format!("Added [Comment] {text}")
                };
                self.status_note = Some(msg.clone());
                self.send_notify(&msg)?;
            }
            EditMode::Rename { tag_id, value } => {
                let text = value.trim().to_string();
                if text.is_empty() {
                    return Ok(());
                }
                if let Some(tag) = self.store.tags.iter_mut().find(|t| t.id == tag_id) {
                    tag.title = text.clone();
                    tag.updated_at = now_iso8601_utc();
                    if let Err(err) = self.save_current_store() {
                        self.status_note = Some(err.clone());
                        self.send_notify(&err)?;
                        return Ok(());
                    }
                    let msg = if self.locale_zh {
                        format!("已重命名为：{text}")
                    } else {
                        format!("Renamed tag to '{text}'")
                    };
                    self.status_note = Some(msg.clone());
                    self.send_notify(&msg)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn action_add_active_file(&mut self) -> Result<(), String> {
        let Some(file_path) = self.active_file.clone() else {
            return Ok(());
        };
        let rel = to_relative_path(&self.workspace, &file_path);
        let title = file_path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| rel.clone());
        let now = now_iso8601_utc();
        let id = generate_tag_id(&self.store.tags);
        self.store.tags.push(RefTag {
            id: id.clone(),
            kind: TagKind::File,
            title: title.clone(),
            relative_path: Some(rel.clone()),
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
        if let Err(err) = self.save_current_store() {
            self.status_note = Some(err.clone());
            self.send_notify(&err)?;
            return Ok(());
        }
        self.selected_id = Some(id);
        let msg = if self.locale_zh {
            format!("已添加文件：{title} ({rel})")
        } else {
            format!("Added [File] {title} ({rel})")
        };
        self.status_note = Some(msg.clone());
        self.send_notify(&msg)?;
        Ok(())
    }

    fn action_confirm_delete(&mut self) -> Result<(), String> {
        let mode = std::mem::replace(&mut self.edit_mode, EditMode::None);
        if let EditMode::ConfirmDelete { tag_id, .. } = mode {
            if let Some(idx) = self.store.tags.iter().position(|t| t.id == tag_id) {
                let removed = self.store.tags.remove(idx);
                if let Err(err) = self.save_current_store() {
                    self.status_note = Some(err.clone());
                    self.send_notify(&err)?;
                    return Ok(());
                }
                self.ensure_valid_selection();
                let msg = if self.locale_zh {
                    format!("已删除 [{}] {}", removed.kind.badge(), removed.title)
                } else {
                    format!("Deleted [{}] {}", removed.kind.badge(), removed.title)
                };
                self.status_note = Some(msg.clone());
                self.send_notify(&msg)?;
            }
        }
        Ok(())
    }

    fn action_open_storage(&mut self) -> Result<(), String> {
        if let Err(err) = ensure_store_file(&self.store_path) {
            self.status_note = Some(err.clone());
            self.send_notify(&err)?;
            return Ok(());
        }
        self.last_stamp = read_file_stamp(&self.store_path);
        if !self.dry_run {
            if let Err(err) = open_in_winc(
                &self.store_path,
                None,
                None,
                None,
                self.winc_bin.as_deref(),
            ) {
                self.status_note = Some(err.clone());
                self.send_notify(&err)?;
                return Ok(());
            }
        }
        let msg = if self.locale_zh {
            format!("已打开存储文件：{}", self.store_path.display())
        } else {
            format!("Opened {}", self.store_path.display())
        };
        self.status_note = Some(msg);
        Ok(())
    }

    fn render_all_open_pages(&mut self) -> Result<(), String> {
        let pages: Vec<String> = self.open_pages.iter().cloned().collect();
        for page in pages {
            self.render_page(&page)?;
            self.send_badge(&page)?;
        }
        Ok(())
    }

    fn render_page(&mut self, page: &str) -> Result<(), String> {
        let is_sidebar = page == "sidebar";
        let nodes = self.build_page_nodes(is_sidebar);
        self.send_notification(
            "winc/render",
            obj(vec![
                ("page", jstr(page)),
                ("nodes", JsonValue::Array(nodes)),
            ]),
        )
    }

    fn send_badge(&mut self, page: &str) -> Result<(), String> {
        let count = self.store.tags.len();
        let badge = if count > 0 {
            count.to_string()
        } else {
            String::new()
        };
        let tooltip = if self.locale_zh {
            format!("共 {count} 条代码引用标签")
        } else {
            format!("{count} reference tag(s)")
        };
        self.send_notification(
            "winc/setBadge",
            obj(vec![
                ("page", jstr(page)),
                ("badge", jstr(&badge)),
                ("tooltip", jstr(&tooltip)),
            ]),
        )
    }

    fn send_notify(&mut self, message: &str) -> Result<(), String> {
        self.send_notification("winc/notify", obj(vec![("message", jstr(message))]))
    }

    fn send_notification(&mut self, method: &str, params: JsonValue) -> Result<(), String> {
        let payload = obj(vec![
            ("jsonrpc", jstr("2.0")),
            ("method", jstr(method)),
            ("params", params),
        ]);
        write_rpc_message(&mut self.writer, &payload)
    }

    fn build_page_nodes(&self, is_sidebar: bool) -> Vec<JsonValue> {
        let labels = self.labels();
        let mut nodes = Vec::new();
        let filtered = self.filtered_indices();
        let total = self.store.tags.len();

        // Header
        let ws_name = self
            .workspace
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| self.workspace.to_string_lossy().to_string());
        let mode_str = match self.storage_mode {
            StorageMode::Workspace => {
                if self.locale_zh {
                    "工作区共享"
                } else {
                    "workspace"
                }
            }
            StorageMode::Local => {
                if self.locale_zh {
                    "本机私有"
                } else {
                    "local"
                }
            }
        };

        if !is_sidebar {
            nodes.push(obj(vec![
                ("type", jstr("heading")),
                ("text", jstr(labels.heading())),
            ]));
        }

        let summary = if self.filter.trim().is_empty() && self.kind_filter == KindFilter::All {
            format!("{ws_name} • {total} • {mode_str}")
        } else {
            format!("{ws_name} • {}/{total} • {mode_str}", filtered.len())
        };
        nodes.push(obj(vec![
            ("type", jstr("text")),
            ("text", jstr(&summary)),
            ("muted", JsonValue::Bool(true)),
        ]));

        // Top toolbar buttons
        let mut top_buttons = vec![make_button(
            "btn:new_comment",
            labels.add_note(),
            false,
            false,
            true,
            false,
            None,
            Some(labels.new_comment_label()),
        )];
        if self.active_file.is_some() {
            top_buttons.push(make_button(
                "btn:add_active_file",
                labels.add_active_file(),
                false,
                true,
                true,
                false,
                None,
                None,
            ));
        }
        top_buttons.push(make_button(
            "btn:open_storage",
            labels.open_json(),
            false,
            true,
            true,
            false,
            None,
            Some(&self.store_path.display().to_string()),
        ));
        top_buttons.push(make_button(
            "btn:refresh",
            labels.refresh(),
            false,
            true,
            true,
            false,
            None,
            None,
        ));
        nodes.push(make_row(top_buttons, 6));

        // Full-width search input (top-level so it stretches cleanly to the content column width)
        nodes.push(obj(vec![
            ("type", jstr("input")),
            ("id", jstr("search")),
            ("placeholder", jstr(labels.search_placeholder())),
            ("value", jstr(&self.filter)),
            ("submit", JsonValue::Bool(true)),
        ]));

        // Kind filter buttons
        let count_file = self
            .store
            .tags
            .iter()
            .filter(|t| t.kind == TagKind::File)
            .count();
        let count_snip = self
            .store
            .tags
            .iter()
            .filter(|t| t.kind == TagKind::FileSnippet)
            .count();
        let count_glob = self
            .store
            .tags
            .iter()
            .filter(|t| t.kind == TagKind::GlobalSnippet)
            .count();
        let count_comm = self
            .store
            .tags
            .iter()
            .filter(|t| t.kind == TagKind::Comment)
            .count();

        let filter_specs: [(&str, String, KindFilter); 5] = [
            (
                "filter:all",
                format!("{} ({total})", labels.filter_all()),
                KindFilter::All,
            ),
            (
                "filter:file",
                if count_file > 0 {
                    format!("{} ({count_file})", labels.filter_file())
                } else {
                    labels.filter_file().to_string()
                },
                KindFilter::File,
            ),
            (
                "filter:snippet",
                if count_snip > 0 {
                    format!("{} ({count_snip})", labels.filter_snippet())
                } else {
                    labels.filter_snippet().to_string()
                },
                KindFilter::FileSnippet,
            ),
            (
                "filter:global",
                if count_glob > 0 {
                    format!("{} ({count_glob})", labels.filter_global())
                } else {
                    labels.filter_global().to_string()
                },
                KindFilter::GlobalSnippet,
            ),
            (
                "filter:comment",
                if count_comm > 0 {
                    format!("{} ({count_comm})", labels.filter_comment())
                } else {
                    labels.filter_comment().to_string()
                },
                KindFilter::Comment,
            ),
        ];
        let mut filter_buttons: Vec<JsonValue> = filter_specs
            .into_iter()
            .map(|(id, text, kf)| {
                let active = self.kind_filter == kf;
                make_button(id, &text, active, !active, true, false, None, None)
            })
            .collect();
        if !self.filter.is_empty() || self.kind_filter != KindFilter::All {
            filter_buttons.push(make_button(
                "btn:clear_filter",
                labels.clear(),
                false,
                true,
                true,
                false,
                None,
                None,
            ));
        }
        nodes.push(make_row(filter_buttons, 4));

        // Inline editor / confirmation banner if active
        match &self.edit_mode {
            EditMode::None => {}
            EditMode::NewComment { value } => {
                nodes.push(obj(vec![("type", jstr("separator"))]));
                nodes.push(obj(vec![
                    ("type", jstr("input")),
                    ("id", jstr("inline_input")),
                    ("label", jstr(labels.new_comment_label())),
                    ("placeholder", jstr(labels.new_comment_placeholder())),
                    ("value", jstr(value)),
                    ("submit", JsonValue::Bool(true)),
                ]));
                nodes.push(make_row(
                    vec![
                        make_button(
                            "btn:inline_save",
                            labels.add(),
                            true,
                            false,
                            true,
                            false,
                            None,
                            None,
                        ),
                        make_button(
                            "btn:inline_cancel",
                            labels.cancel(),
                            false,
                            true,
                            true,
                            false,
                            None,
                            None,
                        ),
                    ],
                    6,
                ));
            }
            EditMode::Rename { value, .. } => {
                nodes.push(obj(vec![("type", jstr("separator"))]));
                nodes.push(obj(vec![
                    ("type", jstr("input")),
                    ("id", jstr("inline_input")),
                    ("label", jstr(labels.rename_label())),
                    ("value", jstr(value)),
                    ("submit", JsonValue::Bool(true)),
                ]));
                nodes.push(make_row(
                    vec![
                        make_button(
                            "btn:inline_save",
                            labels.save(),
                            true,
                            false,
                            true,
                            false,
                            None,
                            None,
                        ),
                        make_button(
                            "btn:inline_cancel",
                            labels.cancel(),
                            false,
                            true,
                            true,
                            false,
                            None,
                            None,
                        ),
                    ],
                    6,
                ));
            }
            EditMode::ConfirmDelete { title, .. } => {
                nodes.push(obj(vec![("type", jstr("separator"))]));
                let prompt = if self.locale_zh {
                    format!("确定删除「{}」？", sanitize_single_line(title))
                } else {
                    format!("Delete \"{}\"?", sanitize_single_line(title))
                };
                nodes.push(obj(vec![
                    ("type", jstr("text")),
                    ("text", jstr(&prompt)),
                ]));
                nodes.push(make_row(
                    vec![
                        make_button(
                            "btn:confirm_delete",
                            labels.confirm_delete(),
                            true,
                            false,
                            true,
                            false,
                            None,
                            None,
                        ),
                        make_button(
                            "btn:inline_cancel",
                            labels.cancel(),
                            false,
                            true,
                            true,
                            false,
                            None,
                            None,
                        ),
                    ],
                    6,
                ));
            }
        }

        nodes.push(obj(vec![("type", jstr("separator"))]));

        // Tag tree or empty state
        if filtered.is_empty() {
            let empty_msg = if total == 0 {
                labels.empty_store()
            } else {
                labels.empty_filtered()
            };
            nodes.push(obj(vec![
                ("type", jstr("text")),
                ("text", jstr(empty_msg)),
                ("muted", JsonValue::Bool(true)),
            ]));
        } else {
            let tree_items: Vec<JsonValue> = filtered
                .iter()
                .map(|&store_idx| build_tree_item(&self.store.tags[store_idx]))
                .collect();
            let mut tree_entries = vec![
                ("type".to_string(), jstr("tree")),
                ("id".to_string(), jstr("tag_tree")),
                ("items".to_string(), JsonValue::Array(tree_items)),
            ];
            if let Some(ref sel) = self.selected_id {
                tree_entries.push(("selected".to_string(), jstr(sel)));
            }
            // Wrap tree in a column box so it stays aligned with the page content column
            // instead of bleeding edge-to-edge when the sidebar is dragged wide.
            nodes.push(obj(vec![
                ("type", jstr("box")),
                ("direction", jstr("column")),
                ("children", JsonValue::Array(vec![JsonValue::Object(tree_entries)])),
            ]));
        }

        // Selected tag details, actions, and syntax-highlighted code preview
        if let Some(sel_idx) = self.selected_tag_index() {
            let tag = &self.store.tags[sel_idx];
            nodes.push(obj(vec![("type", jstr("separator"))]));

            let is_filtered =
                !self.filter.trim().is_empty() || self.kind_filter != KindFilter::All;
            let can_jump = tag.kind != TagKind::Comment;
            let can_up = !is_filtered && sel_idx > 0;
            let can_down = !is_filtered && sel_idx + 1 < self.store.tags.len();

            let detail_line = format_tag_location(tag);
            let title_text = format!("[{}] {}", tag.kind.badge(), sanitize_single_line(&tag.title));
            nodes.push(obj(vec![
                ("type", jstr("text")),
                ("text", jstr(&title_text)),
            ]));
            if !detail_line.is_empty() {
                nodes.push(obj(vec![
                    ("type", jstr("text")),
                    ("text", jstr(&detail_line)),
                    ("muted", JsonValue::Bool(true)),
                    ("mono", JsonValue::Bool(true)),
                ]));
            }

            let actions = vec![
                make_button(
                    "btn:jump",
                    labels.jump(),
                    true,
                    false,
                    true,
                    !can_jump,
                    None,
                    Some(labels.preview_hint()),
                ),
                make_button(
                    "btn:copy_link",
                    if is_sidebar {
                        labels.copy_short()
                    } else {
                        labels.copy()
                    },
                    false,
                    true,
                    true,
                    false,
                    None,
                    Some(labels.copy()),
                ),
                make_button(
                    "btn:move_up",
                    "↑",
                    false,
                    true,
                    true,
                    !can_up,
                    None,
                    None,
                ),
                make_button(
                    "btn:move_down",
                    "↓",
                    false,
                    true,
                    true,
                    !can_down,
                    None,
                    None,
                ),
                make_button(
                    "btn:rename",
                    labels.rename(),
                    false,
                    true,
                    true,
                    false,
                    None,
                    None,
                ),
                make_button(
                    "btn:delete",
                    labels.delete(),
                    false,
                    true,
                    true,
                    false,
                    None,
                    None,
                ),
            ];
            nodes.push(make_row(actions, 4));

            // Code / Comment preview
            let max_lines = if is_sidebar {
                SIDEBAR_PREVIEW_MAX_LINES
            } else {
                BOARD_PREVIEW_MAX_LINES
            };
            if let Some((lang, code_text, note)) = build_code_preview(&self.workspace, tag, max_lines)
            {
                if let Some(note_str) = note {
                    nodes.push(obj(vec![
                        ("type", jstr("text")),
                        ("text", jstr(&note_str)),
                        ("muted", JsonValue::Bool(true)),
                    ]));
                }
                nodes.push(obj(vec![
                    ("type", jstr("code")),
                    ("language", jstr(lang)),
                    ("text", jstr(&code_text)),
                ]));
            }
        } else if total > 0 {
            nodes.push(obj(vec![
                ("type", jstr("text")),
                ("text", jstr(labels.preview_hint())),
                ("muted", JsonValue::Bool(true)),
            ]));
        }

        if let Some(ref note) = self.status_note {
            nodes.push(obj(vec![
                ("type", jstr("text")),
                ("text", jstr(note)),
                ("muted", JsonValue::Bool(true)),
            ]));
        }

        nodes
    }
}

fn build_tree_item(tag: &RefTag) -> JsonValue {
    let icon = match tag.kind {
        TagKind::File => "winc:file-code",
        TagKind::FileSnippet => "winc:tag",
        TagKind::GlobalSnippet => "winc:globe",
        TagKind::Comment => "winc:document",
    };
    let text = if tag.title.trim().is_empty() {
        format_tag_location(tag)
    } else {
        sanitize_single_line(&tag.title)
    };
    let detail = match tag.kind {
        TagKind::Comment => "Note".to_string(),
        TagKind::GlobalSnippet => tag
            .relative_path
            .as_deref()
            .map(|_| format_tag_location(tag))
            .unwrap_or_else(|| "Global".to_string()),
        TagKind::File | TagKind::FileSnippet => format_tag_location(tag),
    };
    let tooltip = match tag.snippet.as_deref() {
        Some(sn) if !sn.trim().is_empty() => format!(
            "[{}] {}\n{}",
            tag.kind.badge(),
            if detail.is_empty() { &text } else { &detail },
            truncate_chars(&sanitize_single_line(sn), 140)
        ),
        _ => format!("[{}] {}", tag.kind.badge(), tag.title),
    };

    let mut entries = vec![
        ("id".to_string(), jstr(&tag.id)),
        ("text".to_string(), jstr(&text)),
        ("icon".to_string(), jstr(icon)),
        ("tooltip".to_string(), jstr(&tooltip)),
    ];
    if !detail.is_empty() {
        entries.push(("detail".to_string(), jstr(&detail)));
    }
    JsonValue::Object(entries)
}

fn format_tag_location(tag: &RefTag) -> String {
    match tag.kind {
        TagKind::Comment => String::new(),
        TagKind::File => tag.relative_path.clone().unwrap_or_default(),
        TagKind::FileSnippet | TagKind::GlobalSnippet => {
            let path = tag.relative_path.as_deref().unwrap_or("");
            if path.is_empty() {
                return String::new();
            }
            match (tag.start_line, tag.end_line) {
                (Some(s), Some(e)) if e > s => format!("{path}:{s}-{e}"),
                (Some(s), _) => format!("{path}:{s}"),
                _ => path.to_string(),
            }
        }
    }
}

fn build_code_preview(
    workspace: &Path,
    tag: &RefTag,
    max_lines: usize,
) -> Option<(&'static str, String, Option<String>)> {
    if tag.kind == TagKind::Comment {
        return None;
    }

    match locate_tag(workspace, tag) {
        Ok(loc) => {
            let lang = language_from_path(&loc.relative_path);
            let content = fs::read_to_string(&loc.file_path).ok()?;
            let all_lines: Vec<&str> = content.lines().collect();
            if all_lines.is_empty() {
                return Some((lang, String::new(), loc.note));
            }
            let s_line = loc.start_line.unwrap_or(1).max(1);
            let e_line = loc.end_line.unwrap_or(s_line).max(s_line);
            let start_idx = s_line.saturating_sub(2);
            let end_idx = (e_line + 3)
                .min(start_idx + max_lines)
                .min(all_lines.len());
            let slice = &all_lines[start_idx.min(all_lines.len())..end_idx];
            Some((lang, slice.join("\n"), loc.note))
        }
        Err(err) => {
            let fallback_sn = tag.snippet.as_deref()?;
            let lang = tag
                .relative_path
                .as_deref()
                .map(language_from_path)
                .unwrap_or("text");
            let truncated: Vec<&str> = fallback_sn.lines().take(max_lines).collect();
            Some((lang, truncated.join("\n"), Some(err)))
        }
    }
}

fn extract_workspace_path(params: &JsonValue) -> Option<PathBuf> {
    if let Some(ws) = params.get("workspace") {
        if let Some(s) = ws.as_str().filter(|s| !s.trim().is_empty()) {
            return Some(PathBuf::from(s));
        }
        if let Some(s) = ws
            .get("path")
            .and_then(JsonValue::as_str)
            .filter(|s| !s.trim().is_empty())
        {
            return Some(PathBuf::from(s));
        }
    }
    if let Some(folders) = params.get("folders").and_then(JsonValue::as_array) {
        for folder in folders {
            if let Some(s) = folder.as_str().filter(|s| !s.trim().is_empty()) {
                return Some(PathBuf::from(s));
            }
            if let Some(s) = folder
                .get("path")
                .and_then(JsonValue::as_str)
                .filter(|s| !s.trim().is_empty())
            {
                return Some(PathBuf::from(s));
            }
        }
    }
    None
}

fn extract_editor_path(params: &JsonValue) -> Option<PathBuf> {
    if let Some(s) = params
        .get("path")
        .and_then(JsonValue::as_str)
        .filter(|s| !s.trim().is_empty())
    {
        return Some(PathBuf::from(s));
    }
    if let Some(doc) = params.get("document") {
        if let Some(s) = doc.as_str().filter(|s| !s.trim().is_empty()) {
            return Some(PathBuf::from(s));
        }
        if let Some(s) = doc
            .get("path")
            .and_then(JsonValue::as_str)
            .filter(|s| !s.trim().is_empty())
        {
            return Some(PathBuf::from(s));
        }
    }
    None
}

fn read_file_stamp(path: &Path) -> Option<FileStamp> {
    let meta = fs::metadata(path).ok()?;
    Some(FileStamp {
        modified: meta.modified().ok(),
        len: meta.len(),
    })
}

fn jstr(s: &str) -> JsonValue {
    JsonValue::String(s.to_string())
}

fn obj(entries: Vec<(&str, JsonValue)>) -> JsonValue {
    JsonValue::Object(
        entries
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect(),
    )
}

fn make_row(children: Vec<JsonValue>, gap: i64) -> JsonValue {
    obj(vec![
        ("type", jstr("box")),
        ("direction", jstr("row")),
        ("gap", JsonValue::Number(gap)),
        ("children", JsonValue::Array(children)),
    ])
}

#[allow(clippy::too_many_arguments)]
fn make_button(
    id: &str,
    text: &str,
    primary: bool,
    subtle: bool,
    compact: bool,
    disabled: bool,
    icon: Option<&str>,
    tooltip: Option<&str>,
) -> JsonValue {
    let mut entries = vec![
        ("type".to_string(), jstr("button")),
        ("id".to_string(), jstr(id)),
        ("text".to_string(), jstr(text)),
    ];
    if primary {
        entries.push(("primary".to_string(), JsonValue::Bool(true)));
    }
    if subtle {
        entries.push(("subtle".to_string(), JsonValue::Bool(true)));
    }
    if compact {
        entries.push(("compact".to_string(), JsonValue::Bool(true)));
    }
    if disabled {
        entries.push(("disabled".to_string(), JsonValue::Bool(true)));
    }
    if let Some(ic) = icon {
        entries.push(("icon".to_string(), jstr(ic)));
    }
    if let Some(tip) = tooltip {
        entries.push(("tooltip".to_string(), jstr(tip)));
    }
    JsonValue::Object(entries)
}

pub fn read_rpc_message<R: BufRead>(reader: &mut R) -> Result<Option<JsonValue>, String> {
    let mut content_length: Option<usize> = None;
    let mut line = String::new();
    loop {
        line.clear();
        let n = reader
            .read_line(&mut line)
            .map_err(|e| format!("failed to read RPC header: {e}"))?;
        if n == 0 {
            return Ok(None);
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            if content_length.is_some() {
                break;
            }
            continue;
        }
        if let Some((name, val)) = trimmed.split_once(':') {
            if name.trim().eq_ignore_ascii_case("content-length") {
                content_length = Some(
                    val.trim()
                        .parse::<usize>()
                        .map_err(|_| format!("invalid Content-Length: '{}'", val.trim()))?,
                );
            }
        }
    }

    let length = content_length.ok_or_else(|| "missing Content-Length header".to_string())?;
    let mut body = vec![0u8; length];
    reader
        .read_exact(&mut body)
        .map_err(|e| format!("failed to read RPC body: {e}"))?;
    let body_str =
        String::from_utf8(body).map_err(|e| format!("RPC body is not valid UTF-8: {e}"))?;
    let parsed = json::parse(&body_str).map_err(|e| e.to_string())?;
    Ok(Some(parsed))
}

pub fn write_rpc_message<W: Write>(writer: &mut W, payload: &JsonValue) -> Result<(), String> {
    let body = payload.to_compact_string();
    let header = format!("Content-Length: {}\r\n\r\n", body.len());
    writer
        .write_all(header.as_bytes())
        .and_then(|()| writer.write_all(body.as_bytes()))
        .and_then(|()| writer.flush())
        .map_err(|e| format!("failed to write RPC message: {e}"))
}

pub fn run_serve(cfg: ServeConfig) -> Result<(), String> {
    let app = Arc::new(Mutex::new(ServeApp::new(cfg, io::stdout())?));
    let stop = Arc::new(AtomicBool::new(false));

    let watch_app = Arc::clone(&app);
    let watch_stop = Arc::clone(&stop);
    let watcher = thread::spawn(move || {
        while !watch_stop.load(Ordering::Relaxed) {
            thread::sleep(WATCH_POLL_INTERVAL);
            if watch_stop.load(Ordering::Relaxed) {
                break;
            }
            if let Ok(mut guard) = watch_app.lock() {
                if guard.poll_store_changes().is_err() {
                    break;
                }
            } else {
                break;
            }
        }
    });

    let stdin = io::stdin();
    let mut reader = BufReader::new(stdin.lock());
    loop {
        match read_rpc_message(&mut reader) {
            Ok(Some(msg)) => {
                let keep_going = {
                    let mut guard = app
                        .lock()
                        .map_err(|_| "internal mutex poisoned".to_string())?;
                    guard.handle_message(&msg)?
                };
                if !keep_going {
                    break;
                }
            }
            Ok(None) => break,
            Err(_) => {
                // Ignore malformed frame and keep serving unless stdin closed.
                continue;
            }
        }
    }

    stop.store(true, Ordering::Relaxed);
    let _ = watcher.join();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use std::time::UNIX_EPOCH;

    fn temp_ws(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("winc-ref-tags-serve-{label}-{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn parse_all_frames(bytes: &[u8]) -> Vec<JsonValue> {
        let mut cursor = Cursor::new(bytes);
        let mut frames = Vec::new();
        while let Ok(Some(msg)) = read_rpc_message(&mut cursor) {
            frames.push(msg);
        }
        frames
    }

    #[test]
    fn rpc_lifecycle_renders_sidebar_and_board_and_handles_crud_and_jump() {
        let ws = temp_ws("lifecycle");
        let src = ws.join("main.rs");
        fs::write(&src, "fn alpha() {\n    println!(\"hi\");\n}\n").unwrap();

        let store_path = resolve_storage_path(&ws, StorageMode::Workspace).unwrap();
        let now = now_iso8601_utc();
        let initial = TagStore {
            version: 1,
            tags: vec![RefTag {
                id: "t_alpha".into(),
                kind: TagKind::FileSnippet,
                title: "Alpha fn".into(),
                relative_path: Some("main.rs".into()),
                start_line: Some(1),
                start_column: Some(1),
                end_line: Some(3),
                end_column: Some(2),
                snippet: Some("fn alpha() {".into()),
                context_before: None,
                context_after: None,
                created_at: now.clone(),
                updated_at: now,
            }],
        };
        save_store(&store_path, &initial).unwrap();

        let mut app = ServeApp::new(
            ServeConfig {
                workspace: None,
                storage_mode: StorageMode::Workspace,
                link_format: LinkFormat::PathLine,
                winc_bin: None,
                dry_run: true,
            },
            Vec::<u8>::new(),
        )
        .unwrap();

        // 1. Initialize with workspace and zh-CN locale
        let init_msg = json::parse(&format!(
            r#"{{"jsonrpc":"2.0","method":"winc/initialize","params":{{"locale":"zh-CN","workspace":"{}","settings":{{"storageMode":"workspace","defaultLinkFormat":"markdown"}}}}}}"#,
            ws.to_string_lossy().replace('\\', "\\\\")
        ))
        .unwrap();
        assert!(app.handle_message(&init_msg).unwrap());

        // 2. Open sidebar page -> renders tree + sets badge "1"
        let open_msg = json::parse(
            r#"{"jsonrpc":"2.0","method":"winc/pageOpened","params":{"page":"sidebar"}}"#,
        )
        .unwrap();
        assert!(app.handle_message(&open_msg).unwrap());

        let frames = parse_all_frames(&app.writer);
        assert!(
            frames
                .iter()
                .any(|f| f.get("method").and_then(JsonValue::as_str) == Some("winc/render")),
            "expected winc/render frame"
        );
        let render_frame = frames
            .iter()
            .find(|f| f.get("method").and_then(JsonValue::as_str) == Some("winc/render"))
            .unwrap();
        let nodes = render_frame
            .get("params")
            .and_then(|p| p.get("nodes"))
            .and_then(JsonValue::as_array)
            .unwrap();
        let has_tree = nodes.iter().any(|n| {
            n.get("type").and_then(JsonValue::as_str) == Some("tree")
                || n.get("children")
                    .and_then(JsonValue::as_array)
                    .map(|kids| {
                        kids.iter()
                            .any(|c| c.get("type").and_then(JsonValue::as_str) == Some("tree"))
                    })
                    .unwrap_or(false)
        });
        assert!(has_tree, "expected native tree node");
        assert!(
            nodes
                .iter()
                .any(|n| n.get("type").and_then(JsonValue::as_str) == Some("code")),
            "expected syntax-highlighted code preview node"
        );
        let badge_frame = frames
            .iter()
            .find(|f| f.get("method").and_then(JsonValue::as_str) == Some("winc/setBadge"))
            .unwrap();
        assert_eq!(
            badge_frame
                .get("params")
                .and_then(|p| p.get("badge"))
                .and_then(JsonValue::as_str),
            Some("1")
        );

        // 3. Add a comment via inline editor
        app.writer.clear();
        assert!(
            app.handle_message(
                &json::parse(
                    r#"{"jsonrpc":"2.0","method":"winc/click","params":{"page":"sidebar","id":"btn:new_comment"}}"#
                )
                .unwrap()
            )
            .unwrap()
        );
        assert!(
            app.handle_message(
                &json::parse(
                    r#"{"jsonrpc":"2.0","method":"winc/submit","params":{"page":"sidebar","id":"inline_input","value":"Check edge cases"}}"#
                )
                .unwrap()
            )
            .unwrap()
        );
        let reloaded = load_store(&store_path).unwrap();
        assert_eq!(reloaded.tags.len(), 2);
        assert_eq!(reloaded.tags[1].kind, TagKind::Comment);
        assert_eq!(reloaded.tags[1].title, "Check edge cases");

        // 4. Activate original tag -> dry-run jump succeeds
        app.writer.clear();
        assert!(
            app.handle_message(
                &json::parse(
                    r#"{"jsonrpc":"2.0","method":"winc/activate","params":{"page":"sidebar","id":"tag_tree","item":"t_alpha"}}"#
                )
                .unwrap()
            )
            .unwrap()
        );
        assert_eq!(app.selected_id.as_deref(), Some("t_alpha"));

        // 5. Exit cleanly
        let exit_msg = json::parse(r#"{"jsonrpc":"2.0","method":"winc/exit"}"#).unwrap();
        assert!(!app.handle_message(&exit_msg).unwrap());

        let _ = fs::remove_dir_all(&ws);
    }
}
