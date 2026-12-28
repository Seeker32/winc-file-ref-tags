mod json;
mod jump;
mod link;
mod locator;
mod model;
mod serve;
mod storage;
mod tui;

use jump::open_in_winc;
use link::{LinkFormat, format_location_link, format_tag_link};
use locator::{capture_context, extract_lines_snippet, locate_tag};
use model::{
    RefTag, TagKind, generate_tag_id, now_iso8601_utc, sanitize_single_line, truncate_chars,
};
use std::collections::HashMap;
use std::env;
use std::io::{self, IsTerminal, Read};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use storage::{
    StorageMode, ensure_store_file, load_store, resolve_storage_path, resolve_workspace_file,
    save_store, to_relative_path,
};

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("error: {msg}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() {
        if !io::stdin().is_terminal() {
            return serve::run_serve(serve::ServeConfig {
                workspace: None,
                storage_mode: StorageMode::Workspace,
                link_format: LinkFormat::PathLine,
                winc_bin: None,
                dry_run: false,
            });
        }
        print_help();
        return Ok(());
    }
    if matches!(args[0].as_str(), "-h" | "--help" | "help") {
        print_help();
        return Ok(());
    }
    if matches!(args[0].as_str(), "-v" | "--version") {
        println!("winc-file-ref-tags {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }

    let subcmd = args[0].as_str();
    let parsed = parse_flags(&args[1..])?;

    match subcmd {
        "add-file" => cmd_add_file(&parsed),
        "add-snippet" => cmd_add_snippet(&parsed),
        "add-global" => cmd_add_global(&parsed),
        "add-comment" => cmd_add_comment(&parsed),
        "list-choices" => cmd_list_choices(&parsed),
        "list-problems" => cmd_list_problems(&parsed),
        "jump" => cmd_jump(&parsed),
        "copy-link" => cmd_copy_link(&parsed),
        "copy-tag-link" => cmd_copy_tag_link(&parsed),
        "rename" => cmd_rename(&parsed),
        "move" => cmd_move(&parsed),
        "delete" => cmd_delete(&parsed),
        "open-storage" => cmd_open_storage(&parsed),
        "storage-path" => cmd_storage_path(&parsed),
        "tui" => cmd_tui(&parsed),
        "serve" => cmd_serve(&parsed),
        other => Err(format!("unknown subcommand '{other}' (run with --help)")),
    }
}

struct Flags {
    values: HashMap<String, String>,
    bools: HashMap<String, bool>,
}

impl Flags {
    fn get(&self, key: &str) -> Option<&str> {
        self.values
            .get(key)
            .map(String::as_str)
            .filter(|s| !s.is_empty())
    }

    fn require(&self, key: &str) -> Result<&str, String> {
        self.get(key)
            .ok_or_else(|| format!("missing required option --{key}"))
    }

    fn get_usize(&self, key: &str) -> Result<Option<usize>, String> {
        match self.get(key) {
            None => Ok(None),
            Some(v) => v
                .trim()
                .parse::<usize>()
                .map(Some)
                .map_err(|_| format!("invalid integer for --{key}: '{v}'")),
        }
    }

    fn flag(&self, key: &str) -> bool {
        self.bools.get(key).copied().unwrap_or(false)
    }

    fn workspace(&self) -> PathBuf {
        self.get("workspace")
            .map(PathBuf::from)
            .unwrap_or_else(|| env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
    }

    fn storage_mode(&self) -> Result<StorageMode, String> {
        StorageMode::from_str(self.get("storage").unwrap_or("workspace"))
    }
}

fn parse_flags(raw: &[String]) -> Result<Flags, String> {
    let mut values = HashMap::new();
    let mut bools = HashMap::new();
    let mut i = 0;
    while i < raw.len() {
        let arg = &raw[i];
        if let Some(rest) = arg.strip_prefix("--") {
            if let Some((k, v)) = rest.split_once('=') {
                values.insert(k.to_string(), v.to_string());
                i += 1;
            } else if rest == "dry-run" {
                bools.insert(rest.to_string(), true);
                i += 1;
            } else if i + 1 < raw.len() {
                values.insert(rest.to_string(), raw[i + 1].clone());
                i += 2;
            } else {
                // Allow trailing option with empty value when Winc passes an optional input.
                values.insert(rest.to_string(), String::new());
                i += 1;
            }
        } else {
            return Err(format!("unexpected positional argument '{arg}'"));
        }
    }
    Ok(Flags { values, bools })
}

fn read_piped_stdin() -> Option<String> {
    let stdin = io::stdin();
    if stdin.is_terminal() {
        return None;
    }
    let mut buf = String::new();
    if stdin.lock().read_to_string(&mut buf).is_ok() && !buf.trim().is_empty() {
        Some(buf)
    } else {
        None
    }
}

fn resolve_snippet_input(
    flags: &Flags,
    file_path: Option<&Path>,
    start_line: Option<usize>,
    end_line: Option<usize>,
) -> Option<String> {
    if let Some(s) = flags.get("snippet") {
        if !s.trim().is_empty() {
            return Some(s.to_string());
        }
    }
    if let Some(s) = read_piped_stdin() {
        return Some(s);
    }
    if let (Some(path), Some(sl)) = (file_path, start_line) {
        return extract_lines_snippet(path, sl, end_line.unwrap_or(sl));
    }
    None
}

fn cmd_add_file(flags: &Flags) -> Result<(), String> {
    let ws = flags.workspace();
    let mode = flags.storage_mode()?;
    let file_arg = flags.require("file")?;
    let file_path = Path::new(file_arg);
    let rel = to_relative_path(&ws, file_path);

    let title = flags
        .get("title")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .unwrap_or_else(|| {
            file_path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| rel.clone())
        });

    let store_path = resolve_storage_path(&ws, mode)?;
    let mut store = load_store(&store_path)?;
    let now = now_iso8601_utc();
    let tag = RefTag {
        id: generate_tag_id(&store.tags),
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
    };
    store.tags.push(tag);
    save_store(&store_path, &store)?;
    println!("Added [File] {title} ({rel})");
    Ok(())
}

fn cmd_add_snippet(flags: &Flags) -> Result<(), String> {
    let ws = flags.workspace();
    let mode = flags.storage_mode()?;
    let file_arg = flags.require("file")?;
    let file_path = Path::new(file_arg);
    let rel = to_relative_path(&ws, file_path);

    let start_line = flags.get_usize("start-line")?.unwrap_or(1).max(1);
    let start_col = flags.get_usize("start-col")?.unwrap_or(1).max(1);
    let end_line = flags
        .get_usize("end-line")?
        .unwrap_or(start_line)
        .max(start_line);
    let end_col = flags.get_usize("end-col")?;

    let snippet = resolve_snippet_input(flags, Some(file_path), Some(start_line), Some(end_line));
    let (ctx_before, ctx_after) = capture_context(file_path, start_line, end_line);

    let title = flags
        .get("title")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .unwrap_or_else(|| {
            snippet
                .as_deref()
                .and_then(|s| s.lines().find(|l| !l.trim().is_empty()))
                .map(|line| truncate_chars(&sanitize_single_line(line), 60))
                .unwrap_or_else(|| format!("{rel}:{start_line}"))
        });

    let store_path = resolve_storage_path(&ws, mode)?;
    let mut store = load_store(&store_path)?;
    let now = now_iso8601_utc();
    let tag = RefTag {
        id: generate_tag_id(&store.tags),
        kind: TagKind::FileSnippet,
        title: title.clone(),
        relative_path: Some(rel.clone()),
        start_line: Some(start_line),
        start_column: Some(start_col),
        end_line: Some(end_line),
        end_column: end_col,
        snippet,
        context_before: ctx_before,
        context_after: ctx_after,
        created_at: now.clone(),
        updated_at: now,
    };
    store.tags.push(tag);
    save_store(&store_path, &store)?;
    if end_line > start_line {
        println!("Added [Snippet] {title} ({rel}:{start_line}-{end_line})");
    } else {
        println!("Added [Snippet] {title} ({rel}:{start_line})");
    }
    Ok(())
}

fn cmd_add_global(flags: &Flags) -> Result<(), String> {
    let ws = flags.workspace();
    let mode = flags.storage_mode()?;
    let file_path = flags.get("file").map(Path::new);
    let start_line = flags.get_usize("start-line")?;
    let end_line = flags.get_usize("end-line")?;

    let snippet = resolve_snippet_input(flags, file_path, start_line, end_line)
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| "please select a non-empty code snippet for Global Snippet".to_string())?;

    let title = flags
        .get("title")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .unwrap_or_else(|| {
            snippet
                .lines()
                .find(|l| !l.trim().is_empty())
                .map(|line| truncate_chars(&sanitize_single_line(line), 60))
                .unwrap_or_else(|| "Global Snippet".to_string())
        });

    let rel = file_path.map(|p| to_relative_path(&ws, p));
    let store_path = resolve_storage_path(&ws, mode)?;
    let mut store = load_store(&store_path)?;
    let now = now_iso8601_utc();
    let tag = RefTag {
        id: generate_tag_id(&store.tags),
        kind: TagKind::GlobalSnippet,
        title: title.clone(),
        relative_path: rel,
        start_line,
        start_column: flags.get_usize("start-col")?,
        end_line,
        end_column: flags.get_usize("end-col")?,
        snippet: Some(snippet),
        context_before: None,
        context_after: None,
        created_at: now.clone(),
        updated_at: now,
    };
    store.tags.push(tag);
    save_store(&store_path, &store)?;
    println!("Added [Global] {title}");
    Ok(())
}

fn cmd_add_comment(flags: &Flags) -> Result<(), String> {
    let ws = flags.workspace();
    let mode = flags.storage_mode()?;
    let title = flags.require("title")?.trim().to_string();
    if title.is_empty() {
        return Err("comment text cannot be empty".to_string());
    }

    let store_path = resolve_storage_path(&ws, mode)?;
    let mut store = load_store(&store_path)?;
    let now = now_iso8601_utc();
    let tag = RefTag {
        id: generate_tag_id(&store.tags),
        kind: TagKind::Comment,
        title: title.clone(),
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
    };
    store.tags.push(tag);
    save_store(&store_path, &store)?;
    println!("Added [Comment] {title}");
    Ok(())
}

fn cmd_list_choices(flags: &Flags) -> Result<(), String> {
    let ws = flags.workspace();
    let mode = flags.storage_mode()?;
    let store_path = resolve_storage_path(&ws, mode)?;
    let store = load_store(&store_path)?;
    for (idx, tag) in store.tags.iter().enumerate() {
        let label = tag.display_choice_label().replace(['\t', '\r', '\n'], " ");
        println!("{}\t{}. {}", tag.id, idx + 1, label);
    }
    Ok(())
}

fn cmd_list_problems(flags: &Flags) -> Result<(), String> {
    let ws = flags.workspace();
    let mode = flags.storage_mode()?;
    let store_path = resolve_storage_path(&ws, mode)?;
    let store = load_store(&store_path)?;

    for tag in &store.tags {
        if tag.kind == TagKind::Comment {
            continue;
        }
        match locate_tag(&ws, tag) {
            Ok(loc) => {
                let s_line = loc.start_line.unwrap_or(1);
                let s_col = loc.start_column.unwrap_or(1);
                let e_line = loc.end_line.unwrap_or(s_line).max(s_line);
                let e_col = loc.end_column.unwrap_or(s_col);
                let severity = if loc.fallback_used { "warning" } else { "info" };
                let title = sanitize_single_line(&tag.title);
                let suffix = if loc.fallback_used {
                    " (snippet drifted)"
                } else {
                    ""
                };
                println!(
                    "{}:{}:{}-{}:{}: {}: [{}] {}{}",
                    loc.relative_path,
                    s_line,
                    s_col,
                    e_line,
                    e_col,
                    severity,
                    tag.kind.badge(),
                    title,
                    suffix
                );
            }
            Err(err) => {
                if let Some(rel) = tag.relative_path.as_deref() {
                    let s_line = tag.start_line.unwrap_or(1);
                    println!(
                        "{}:{}:1-{}:1: warning: [{}] {} ({})",
                        rel,
                        s_line,
                        s_line,
                        tag.kind.badge(),
                        sanitize_single_line(&tag.title),
                        err
                    );
                }
            }
        }
    }
    Ok(())
}

fn cmd_jump(flags: &Flags) -> Result<(), String> {
    let ws = flags.workspace();
    let mode = flags.storage_mode()?;
    let id = flags.require("id")?;
    let store_path = resolve_storage_path(&ws, mode)?;
    let mut store = load_store(&store_path)?;

    let idx = store
        .tags
        .iter()
        .position(|t| t.id == id)
        .ok_or_else(|| format!("reference tag '{id}' not found"))?;

    if store.tags[idx].kind == TagKind::Comment {
        println!("[Comment] {}", store.tags[idx].title);
        return Ok(());
    }

    let located = locate_tag(&ws, &store.tags[idx])?;
    if located.relocated && !located.fallback_used {
        let tag = &mut store.tags[idx];
        tag.relative_path = Some(located.relative_path.clone());
        tag.start_line = located.start_line;
        tag.start_column = located.start_column;
        tag.end_line = located.end_line;
        tag.end_column = located.end_column;
        tag.updated_at = now_iso8601_utc();
        let _ = save_store(&store_path, &store);
    }

    let target = if flags.flag("dry-run") {
        jump::format_winc_target(
            &located.file_path,
            located.start_line,
            located.start_column,
            located.end_line,
        )
    } else {
        open_in_winc(
            &located.file_path,
            located.start_line,
            located.start_column,
            located.end_line,
            flags.get("winc-bin"),
        )?
    };

    if let Some(note) = located.note {
        println!("Jumped to {target} ({note})");
    } else {
        println!("Jumped to {target}");
    }
    Ok(())
}

fn cmd_copy_link(flags: &Flags) -> Result<(), String> {
    let ws = flags.workspace();
    let file_arg = flags.require("file")?;
    let file_path = Path::new(file_arg);
    let rel = to_relative_path(&ws, file_path);
    let abs = std::fs::canonicalize(file_path)
        .unwrap_or_else(|_| file_path.to_path_buf())
        .to_string_lossy()
        .to_string();

    let start_line = flags.get_usize("start-line")?;
    let end_line = flags.get_usize("end-line")?;
    let format = LinkFormat::from_str(flags.get("format").unwrap_or("path-line"))?;
    let snippet = resolve_snippet_input(flags, Some(file_path), start_line, end_line);

    let formatted = format_location_link(
        &rel,
        Some(&abs),
        start_line,
        end_line,
        snippet.as_deref(),
        flags.get("title"),
        format,
    );
    print!("{formatted}");
    Ok(())
}

fn cmd_copy_tag_link(flags: &Flags) -> Result<(), String> {
    let ws = flags.workspace();
    let mode = flags.storage_mode()?;
    let id = flags.require("id")?;
    let format = LinkFormat::from_str(flags.get("format").unwrap_or("path-line"))?;
    let store_path = resolve_storage_path(&ws, mode)?;
    let store = load_store(&store_path)?;

    let tag = store
        .tags
        .iter()
        .find(|t| t.id == id)
        .ok_or_else(|| format!("reference tag '{id}' not found"))?;

    let mut effective = tag.clone();
    let abs = if tag.kind != TagKind::Comment {
        if let Ok(loc) = locate_tag(&ws, tag) {
            effective.relative_path = Some(loc.relative_path);
            effective.start_line = loc.start_line;
            effective.end_line = loc.end_line;
            Some(loc.file_path.to_string_lossy().to_string())
        } else {
            tag.relative_path
                .as_deref()
                .map(|r| resolve_workspace_file(&ws, r).to_string_lossy().to_string())
        }
    } else {
        None
    };

    let formatted = format_tag_link(&effective, abs.as_deref(), format);
    print!("{formatted}");
    Ok(())
}

fn cmd_rename(flags: &Flags) -> Result<(), String> {
    let ws = flags.workspace();
    let mode = flags.storage_mode()?;
    let id = flags.require("id")?;
    let new_title = flags.require("title")?.trim().to_string();
    if new_title.is_empty() {
        return Err("new title cannot be empty".to_string());
    }

    let store_path = resolve_storage_path(&ws, mode)?;
    let mut store = load_store(&store_path)?;
    let tag = store
        .tags
        .iter_mut()
        .find(|t| t.id == id)
        .ok_or_else(|| format!("reference tag '{id}' not found"))?;
    tag.title = new_title.clone();
    tag.updated_at = now_iso8601_utc();
    save_store(&store_path, &store)?;
    println!("Renamed tag to '{new_title}'");
    Ok(())
}

fn cmd_move(flags: &Flags) -> Result<(), String> {
    let ws = flags.workspace();
    let mode = flags.storage_mode()?;
    let id = flags.require("id")?;
    let dir = flags.require("direction")?;
    let store_path = resolve_storage_path(&ws, mode)?;
    let mut store = load_store(&store_path)?;

    let idx = store
        .tags
        .iter()
        .position(|t| t.id == id)
        .ok_or_else(|| format!("reference tag '{id}' not found"))?;

    match dir {
        "up" => {
            if idx == 0 {
                println!("Tag is already at the top");
                return Ok(());
            }
            store.tags.swap(idx, idx - 1);
            save_store(&store_path, &store)?;
            println!("Moved tag up to position {}", idx);
        }
        "down" => {
            if idx + 1 >= store.tags.len() {
                println!("Tag is already at the bottom");
                return Ok(());
            }
            store.tags.swap(idx, idx + 1);
            save_store(&store_path, &store)?;
            println!("Moved tag down to position {}", idx + 2);
        }
        other => {
            return Err(format!(
                "invalid direction '{other}', expected 'up' or 'down'"
            ));
        }
    }
    Ok(())
}

fn cmd_delete(flags: &Flags) -> Result<(), String> {
    let ws = flags.workspace();
    let mode = flags.storage_mode()?;
    let id = flags.require("id")?;
    let store_path = resolve_storage_path(&ws, mode)?;
    let mut store = load_store(&store_path)?;

    let idx = store
        .tags
        .iter()
        .position(|t| t.id == id)
        .ok_or_else(|| format!("reference tag '{id}' not found"))?;
    let removed = store.tags.remove(idx);
    save_store(&store_path, &store)?;
    println!("Deleted [{}] {}", removed.kind.badge(), removed.title);
    Ok(())
}

fn cmd_open_storage(flags: &Flags) -> Result<(), String> {
    let ws = flags.workspace();
    let mode = flags.storage_mode()?;
    let store_path = resolve_storage_path(&ws, mode)?;
    ensure_store_file(&store_path)?;

    if flags.flag("dry-run") {
        println!("{}", store_path.display());
    } else {
        open_in_winc(&store_path, None, None, None, flags.get("winc-bin"))?;
        println!("Opened {}", store_path.display());
    }
    Ok(())
}

fn cmd_storage_path(flags: &Flags) -> Result<(), String> {
    let ws = flags.workspace();
    let mode = flags.storage_mode()?;
    let store_path = resolve_storage_path(&ws, mode)?;
    println!("{}", store_path.display());
    Ok(())
}

fn cmd_tui(flags: &Flags) -> Result<(), String> {
    let ws = flags.workspace();
    let mode = flags.storage_mode()?;
    let format = LinkFormat::from_str(flags.get("format").unwrap_or("path-line"))?;
    let winc_bin = flags.get("winc-bin").map(ToString::to_string);
    tui::run_tui(tui::TuiConfig {
        workspace: ws,
        storage_mode: mode,
        link_format: format,
        winc_bin,
    })
}

fn cmd_serve(flags: &Flags) -> Result<(), String> {
    let workspace = flags.get("workspace").map(PathBuf::from);
    let storage_mode = flags.storage_mode()?;
    let link_format = LinkFormat::from_str(flags.get("format").unwrap_or("path-line"))?;
    let winc_bin = flags.get("winc-bin").map(ToString::to_string);
    serve::run_serve(serve::ServeConfig {
        workspace,
        storage_mode,
        link_format,
        winc_bin,
        dry_run: flags.flag("dry-run"),
    })
}

fn print_help() {
    println!(
        "\
winc-file-ref-tags {}
Core CLI engine for the Winc File Ref Tags plugin.

Subcommands:
  add-file       --workspace DIR --file PATH [--title TEXT] [--storage workspace|local]
  add-snippet    --workspace DIR --file PATH --start-line N [--start-col N] [--end-line N] [--end-col N] [--title TEXT] [--snippet TEXT]
  add-global     --workspace DIR [--file PATH] [--start-line N] [--end-line N] [--title TEXT] [--snippet TEXT]
  add-comment    --workspace DIR --title TEXT
  list-choices   --workspace DIR [--storage workspace|local]
  list-problems  --workspace DIR [--storage workspace|local]
  jump           --workspace DIR --id ID [--winc-bin PATH] [--dry-run]
  copy-link      --workspace DIR --file PATH [--start-line N] [--end-line N] [--format path-line|markdown|winc-uri|snippet]
  copy-tag-link  --workspace DIR --id ID [--format path-line|markdown|winc-uri|snippet]
  rename         --workspace DIR --id ID --title TEXT
  move           --workspace DIR --id ID --direction up|down
  delete         --workspace DIR --id ID
  open-storage   --workspace DIR [--storage workspace|local] [--winc-bin PATH] [--dry-run]
  storage-path   --workspace DIR [--storage workspace|local]
  tui            --workspace DIR [--storage workspace|local] [--format path-line|markdown|winc-uri|snippet] [--winc-bin PATH]
  serve          [--workspace DIR] [--storage workspace|local] [--format path-line|markdown|winc-uri|snippet] [--winc-bin PATH] [--dry-run]
",
        env!("CARGO_PKG_VERSION")
    );
}
