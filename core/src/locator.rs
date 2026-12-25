use crate::model::{RefTag, TagKind};
use crate::storage::resolve_workspace_file;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const NEARBY_WINDOW: usize = 5;
const MAX_SEARCH_FILE_BYTES: u64 = 2 * 1024 * 1024;
const SKIP_DIRS: &[&str] = &[
    ".git",
    ".hg",
    ".svn",
    ".winc",
    "node_modules",
    "target",
    "dist",
    "build",
    ".next",
    ".venv",
    "venv",
    "__pycache__",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocatedTarget {
    pub file_path: PathBuf,
    pub relative_path: String,
    pub start_line: Option<usize>,
    pub start_column: Option<usize>,
    pub end_line: Option<usize>,
    pub end_column: Option<usize>,
    pub relocated: bool,
    pub fallback_used: bool,
    pub note: Option<String>,
}

/// Captures the non-empty line immediately before `start_line` and after `end_line` (1-based).
pub fn capture_context(
    file_path: &Path,
    start_line: usize,
    end_line: usize,
) -> (Option<String>, Option<String>) {
    let Ok(content) = fs::read_to_string(file_path) else {
        return (None, None);
    };
    let lines: Vec<&str> = content.lines().collect();
    if lines.is_empty() {
        return (None, None);
    }

    let before = if start_line >= 2 {
        let mut idx = (start_line - 2).min(lines.len() - 1);
        loop {
            let trimmed = lines[idx].trim();
            if !trimmed.is_empty() {
                break Some(trimmed.to_string());
            }
            if idx == 0 {
                break None;
            }
            idx -= 1;
        }
    } else {
        None
    };

    let after = if end_line < lines.len() {
        let mut idx = end_line;
        loop {
            if idx >= lines.len() {
                break None;
            }
            let trimmed = lines[idx].trim();
            if !trimmed.is_empty() {
                break Some(trimmed.to_string());
            }
            idx += 1;
        }
    } else {
        None
    };

    (before, after)
}

/// Extracts a snippet from `file_path` for lines `start_line..=end_line` (1-based) when stdin selection is empty.
pub fn extract_lines_snippet(
    file_path: &Path,
    start_line: usize,
    end_line: usize,
) -> Option<String> {
    let content = fs::read_to_string(file_path).ok()?;
    let lines: Vec<&str> = content.lines().collect();
    if lines.is_empty() || start_line == 0 {
        return None;
    }
    let s = (start_line - 1).min(lines.len() - 1);
    let e = end_line
        .max(start_line)
        .saturating_sub(1)
        .min(lines.len() - 1);
    let joined = lines[s..=e].join("\n");
    if joined.trim().is_empty() {
        None
    } else {
        Some(joined)
    }
}

/// Resolves a tag's current location using 4-tier anti-drift relocation.
pub fn locate_tag(workspace: &Path, tag: &RefTag) -> Result<LocatedTarget, String> {
    match tag.kind {
        TagKind::Comment => Err("comment tags have no file location to jump to".to_string()),
        TagKind::File => {
            let rel = tag
                .relative_path
                .as_deref()
                .ok_or_else(|| format!("tag '{}' has no relativePath", tag.id))?;
            let abs = resolve_workspace_file(workspace, rel);
            if !abs.exists() {
                return Err(format!("file not found: {}", abs.display()));
            }
            Ok(LocatedTarget {
                file_path: abs,
                relative_path: rel.to_string(),
                start_line: tag.start_line,
                start_column: tag.start_column,
                end_line: tag.end_line,
                end_column: tag.end_column,
                relocated: false,
                fallback_used: false,
                note: None,
            })
        }
        TagKind::FileSnippet => locate_file_snippet(workspace, tag),
        TagKind::GlobalSnippet => locate_global_snippet(workspace, tag),
    }
}

fn locate_file_snippet(workspace: &Path, tag: &RefTag) -> Result<LocatedTarget, String> {
    let rel = tag
        .relative_path
        .as_deref()
        .ok_or_else(|| format!("tag '{}' has no relativePath", tag.id))?;
    let abs = resolve_workspace_file(workspace, rel);
    if !abs.exists() {
        return Err(format!("file not found: {}", abs.display()));
    }

    let snippet = match tag.snippet.as_deref().map(str::trim) {
        Some(s) if !s.is_empty() => tag.snippet.as_deref().unwrap(),
        _ => {
            return Ok(LocatedTarget {
                file_path: abs,
                relative_path: rel.to_string(),
                start_line: tag.start_line,
                start_column: tag.start_column,
                end_line: tag.end_line,
                end_column: tag.end_column,
                relocated: false,
                fallback_used: false,
                note: None,
            });
        }
    };

    let content =
        fs::read_to_string(&abs).map_err(|e| format!("failed to read {}: {e}", abs.display()))?;
    let normalized_content = normalize_newlines(&content);
    let normalized_snippet = normalize_newlines(snippet);

    // Tier 1: Fast nearby exact check around last known start line.
    if let Some(last_start) = tag.start_line {
        if let Some(hit) = find_nearby_exact(&normalized_content, &normalized_snippet, last_start) {
            let relocated = hit.start_line != last_start || tag.end_line != Some(hit.end_line);
            return Ok(LocatedTarget {
                file_path: abs,
                relative_path: rel.to_string(),
                start_line: Some(hit.start_line),
                start_column: Some(hit.start_column),
                end_line: Some(hit.end_line),
                end_column: Some(hit.end_column),
                relocated,
                fallback_used: false,
                note: None,
            });
        }
    }

    // Tier 2: Full-file exact search, then trimmed-line search; disambiguate with context + distance.
    let mut candidates = find_all_exact(&normalized_content, &normalized_snippet);
    if candidates.is_empty() {
        candidates = find_all_trimmed_lines(&normalized_content, &normalized_snippet);
    }

    if !candidates.is_empty() {
        let lines: Vec<&str> = normalized_content.lines().collect();
        let best = pick_best_candidate(
            &candidates,
            &lines,
            tag.start_line,
            tag.context_before.as_deref(),
            tag.context_after.as_deref(),
        );
        let relocated =
            tag.start_line != Some(best.start_line) || tag.end_line != Some(best.end_line);
        return Ok(LocatedTarget {
            file_path: abs,
            relative_path: rel.to_string(),
            start_line: Some(best.start_line),
            start_column: Some(best.start_column),
            end_line: Some(best.end_line),
            end_column: Some(best.end_column),
            relocated,
            fallback_used: false,
            note: if relocated {
                Some(format!(
                    "relocated snippet to line {}-{}",
                    best.start_line, best.end_line
                ))
            } else {
                None
            },
        });
    }

    // Tier 4: Fallback to last known line with warning.
    Ok(LocatedTarget {
        file_path: abs,
        relative_path: rel.to_string(),
        start_line: tag.start_line.or(Some(1)),
        start_column: tag.start_column.or(Some(1)),
        end_line: tag.end_line.or(tag.start_line).or(Some(1)),
        end_column: tag.end_column,
        relocated: false,
        fallback_used: true,
        note: Some("snippet no longer matched; jumped to last known line".to_string()),
    })
}

fn locate_global_snippet(workspace: &Path, tag: &RefTag) -> Result<LocatedTarget, String> {
    let snippet = tag
        .snippet
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| format!("global snippet tag '{}' has empty snippet", tag.id))?;
    let normalized_snippet = normalize_newlines(snippet);

    // Fast path: check cached path first if present.
    if let Some(rel) = tag.relative_path.as_deref() {
        let abs = resolve_workspace_file(workspace, rel);
        if abs.is_file() {
            if let Ok(content) = fs::read_to_string(&abs) {
                let norm = normalize_newlines(&content);
                let hits = find_all_exact(&norm, &normalized_snippet);
                if let Some(hit) = hits.first() {
                    let relocated = tag.start_line != Some(hit.start_line)
                        || tag.end_line != Some(hit.end_line);
                    return Ok(LocatedTarget {
                        file_path: abs,
                        relative_path: rel.to_string(),
                        start_line: Some(hit.start_line),
                        start_column: Some(hit.start_column),
                        end_line: Some(hit.end_line),
                        end_column: Some(hit.end_column),
                        relocated,
                        fallback_used: false,
                        note: None,
                    });
                }
            }
        }
    }

    // Tier 3: Workspace-wide search respecting .gitignore.
    let files = list_workspace_files(workspace);
    let mut matches: Vec<(PathBuf, String, SnippetMatch)> = Vec::new();
    for (abs, rel) in files {
        let Ok(meta) = fs::metadata(&abs) else {
            continue;
        };
        if !meta.is_file() || meta.len() > MAX_SEARCH_FILE_BYTES {
            continue;
        }
        let Ok(bytes) = fs::read(&abs) else {
            continue;
        };
        if bytes.contains(&0) {
            continue;
        }
        let Ok(text) = String::from_utf8(bytes) else {
            continue;
        };
        let norm = normalize_newlines(&text);
        let hits = find_all_exact(&norm, &normalized_snippet);
        for hit in hits {
            matches.push((abs.clone(), rel.clone(), hit));
            if matches.len() >= 20 {
                break;
            }
        }
        if matches.len() >= 20 {
            break;
        }
    }

    if let Some((abs, rel, hit)) = matches.first() {
        let note = if matches.len() > 1 {
            Some(format!(
                "found {} matches across workspace; jumped to first ({rel}:{})",
                matches.len(),
                hit.start_line
            ))
        } else {
            None
        };
        return Ok(LocatedTarget {
            file_path: abs.clone(),
            relative_path: rel.clone(),
            start_line: Some(hit.start_line),
            start_column: Some(hit.start_column),
            end_line: Some(hit.end_line),
            end_column: Some(hit.end_column),
            relocated: true,
            fallback_used: false,
            note,
        });
    }

    Err(format!(
        "global snippet not found in workspace '{}'",
        workspace.display()
    ))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SnippetMatch {
    start_line: usize,
    start_column: usize,
    end_line: usize,
    end_column: usize,
}

fn normalize_newlines(s: &str) -> String {
    if s.contains('\r') {
        s.replace("\r\n", "\n").replace('\r', "\n")
    } else {
        s.to_string()
    }
}

fn find_nearby_exact(content: &str, snippet: &str, approx_line: usize) -> Option<SnippetMatch> {
    let min_line = approx_line.saturating_sub(NEARBY_WINDOW).max(1);
    let max_line = approx_line.saturating_add(NEARBY_WINDOW);
    let hits = find_all_exact(content, snippet);
    hits.into_iter()
        .filter(|h| h.start_line >= min_line && h.start_line <= max_line)
        .min_by_key(|h| h.start_line.abs_diff(approx_line))
}

fn find_all_exact(content: &str, snippet: &str) -> Vec<SnippetMatch> {
    if snippet.is_empty() {
        return Vec::new();
    }
    let mut results = Vec::new();
    let mut search_from = 0usize;
    while let Some(rel_idx) = content[search_from..].find(snippet) {
        let start_byte = search_from + rel_idx;
        let end_byte = start_byte + snippet.len();
        let (start_line, start_column) = byte_offset_to_line_col(content, start_byte);
        let (end_line, end_column) = byte_offset_to_line_col(content, end_byte);
        results.push(SnippetMatch {
            start_line,
            start_column,
            end_line,
            end_column,
        });
        let step = content[start_byte..]
            .chars()
            .next()
            .map(char::len_utf8)
            .unwrap_or(1);
        search_from = start_byte + step;
    }
    results
}

fn find_all_trimmed_lines(content: &str, snippet: &str) -> Vec<SnippetMatch> {
    let needle_lines: Vec<&str> = snippet.lines().map(str::trim).collect();
    if needle_lines.is_empty() || needle_lines.iter().all(|l| l.is_empty()) {
        return Vec::new();
    }
    let hay_lines: Vec<&str> = content.lines().collect();
    if needle_lines.len() > hay_lines.len() {
        return Vec::new();
    }

    let mut results = Vec::new();
    for i in 0..=(hay_lines.len() - needle_lines.len()) {
        let matched = if needle_lines.len() == 1 {
            hay_lines[i].trim().contains(needle_lines[0])
        } else {
            needle_lines
                .iter()
                .enumerate()
                .all(|(k, n)| hay_lines[i + k].trim() == *n)
        };
        if matched {
            let start_line = i + 1;
            let end_line = i + needle_lines.len();
            let first_non_ws = hay_lines[i]
                .chars()
                .take_while(|c| c.is_whitespace())
                .count();
            let end_col = hay_lines[end_line - 1].chars().count() + 1;
            results.push(SnippetMatch {
                start_line,
                start_column: first_non_ws + 1,
                end_line,
                end_column: end_col,
            });
        }
    }
    results
}

fn byte_offset_to_line_col(content: &str, byte_offset: usize) -> (usize, usize) {
    let prefix = &content[..byte_offset];
    let line = prefix.bytes().filter(|&b| b == b'\n').count() + 1;
    let line_start = prefix.rfind('\n').map(|idx| idx + 1).unwrap_or(0);
    let col = content[line_start..byte_offset].chars().count() + 1;
    (line, col)
}

fn pick_best_candidate(
    candidates: &[SnippetMatch],
    lines: &[&str],
    old_start_line: Option<usize>,
    ctx_before: Option<&str>,
    ctx_after: Option<&str>,
) -> SnippetMatch {
    *candidates
        .iter()
        .max_by_key(|cand| {
            let mut score: i64 = 0;
            if let Some(before) = ctx_before {
                if has_nearby_line(lines, cand.start_line.saturating_sub(1), before, true) {
                    score += 100;
                }
            }
            if let Some(after) = ctx_after {
                if has_nearby_line(lines, cand.end_line, after, false) {
                    score += 100;
                }
            }
            let dist = old_start_line
                .map(|old| cand.start_line.abs_diff(old) as i64)
                .unwrap_or(0);
            (score, -dist)
        })
        .expect("candidates is non-empty")
}

fn has_nearby_line(lines: &[&str], anchor_idx: usize, expected: &str, backwards: bool) -> bool {
    let expected = expected.trim();
    if expected.is_empty() || lines.is_empty() {
        return false;
    }
    if backwards {
        let mut idx = anchor_idx;
        let mut checked = 0;
        while idx > 0 && checked < 3 {
            idx -= 1;
            let trimmed = lines[idx].trim();
            if !trimmed.is_empty() {
                return trimmed == expected;
            }
            checked += 1;
        }
    } else {
        let mut idx = anchor_idx;
        let mut checked = 0;
        while idx < lines.len() && checked < 3 {
            let trimmed = lines[idx].trim();
            if !trimmed.is_empty() {
                return trimmed == expected;
            }
            idx += 1;
            checked += 1;
        }
    }
    false
}

fn list_workspace_files(workspace: &Path) -> Vec<(PathBuf, String)> {
    // Prefer git ls-files when inside a Git repository to respect .gitignore accurately.
    if workspace.join(".git").exists() {
        if let Ok(output) = Command::new("git")
            .args([
                "ls-files",
                "-z",
                "--cached",
                "--others",
                "--exclude-standard",
            ])
            .current_dir(workspace)
            .output()
        {
            if output.status.success() {
                let mut files = Vec::new();
                for part in output.stdout.split(|&b| b == 0) {
                    if part.is_empty() {
                        continue;
                    }
                    if let Ok(rel) = std::str::from_utf8(part) {
                        let abs = workspace.join(rel);
                        files.push((abs, rel.replace('\\', "/")));
                    }
                }
                return files;
            }
        }
    }

    let mut files = Vec::new();
    walk_dir(workspace, workspace, &mut files);
    files
}

fn walk_dir(root: &Path, dir: &Path, out: &mut Vec<(PathBuf, String)>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut sorted: Vec<_> = entries.filter_map(Result::ok).collect();
    sorted.sort_by_key(|e| e.file_name());
    for entry in sorted {
        let path = entry.path();
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_symlink() {
            continue;
        }
        if file_type.is_dir() {
            if SKIP_DIRS.contains(&name_str.as_ref()) {
                continue;
            }
            walk_dir(root, &path, out);
        } else if file_type.is_file() {
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            out.push((path, rel));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::now_iso8601_utc;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn make_temp_dir(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("winc-ref-tags-{name}-{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn relocates_drifted_snippet_using_context_and_distance() {
        let ws = make_temp_dir("drift");
        let file = ws.join("auth.rs");
        fs::write(
            &file,
            "\
// header 1
// header 2
// header 3
// header 4
// header 5
// header 6
// header 7
// header 8
fn other() {
    validate();
}
// auth context
fn login() {
    validate();
}
",
        )
        .unwrap();

        let now = now_iso8601_utc();
        let tag = RefTag {
            id: "t_1".into(),
            kind: TagKind::FileSnippet,
            title: "Login validate".into(),
            relative_path: Some("auth.rs".into()),
            start_line: Some(4),
            start_column: Some(5),
            end_line: Some(4),
            end_column: Some(16),
            snippet: Some("validate();".into()),
            context_before: Some("fn login() {".into()),
            context_after: Some("}".into()),
            created_at: now.clone(),
            updated_at: now,
        };

        let target = locate_tag(&ws, &tag).unwrap();
        assert_eq!(target.start_line, Some(14));
        assert_eq!(target.end_line, Some(14));
        assert!(target.relocated);
        assert!(!target.fallback_used);

        let _ = fs::remove_dir_all(&ws);
    }

    #[test]
    fn falls_back_to_last_known_line_when_snippet_deleted() {
        let ws = make_temp_dir("fallback");
        let file = ws.join("app.rs");
        fs::write(&file, "fn main() {}\n").unwrap();

        let now = now_iso8601_utc();
        let tag = RefTag {
            id: "t_2".into(),
            kind: TagKind::FileSnippet,
            title: "Removed".into(),
            relative_path: Some("app.rs".into()),
            start_line: Some(12),
            start_column: Some(1),
            end_line: Some(15),
            end_column: Some(1),
            snippet: Some("does_not_exist_anymore()".into()),
            context_before: None,
            context_after: None,
            created_at: now.clone(),
            updated_at: now,
        };

        let target = locate_tag(&ws, &tag).unwrap();
        assert_eq!(target.start_line, Some(12));
        assert!(target.fallback_used);

        let _ = fs::remove_dir_all(&ws);
    }

    #[test]
    fn locates_global_snippet_across_workspace() {
        let ws = make_temp_dir("global");
        fs::create_dir_all(ws.join("src")).unwrap();
        fs::write(
            ws.join("src/errors.rs"),
            "pub enum UniqueSentinelCode {\n    Timeout,\n}\n",
        )
        .unwrap();

        let now = now_iso8601_utc();
        let tag = RefTag {
            id: "t_3".into(),
            kind: TagKind::GlobalSnippet,
            title: "Error Enum".into(),
            relative_path: None,
            start_line: None,
            start_column: None,
            end_line: None,
            end_column: None,
            snippet: Some("pub enum UniqueSentinelCode".into()),
            context_before: None,
            context_after: None,
            created_at: now.clone(),
            updated_at: now,
        };

        let target = locate_tag(&ws, &tag).unwrap();
        assert_eq!(target.relative_path, "src/errors.rs");
        assert_eq!(target.start_line, Some(1));

        let _ = fs::remove_dir_all(&ws);
    }
}
