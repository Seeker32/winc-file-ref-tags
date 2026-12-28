use crate::model::{RefTag, TagKind, sanitize_single_line, truncate_chars};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkFormat {
    PathLine,
    Markdown,
    WincUri,
    Snippet,
}

impl LinkFormat {
    pub fn from_str(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "" | "path-line" => Ok(LinkFormat::PathLine),
            "markdown" => Ok(LinkFormat::Markdown),
            "winc-uri" => Ok(LinkFormat::WincUri),
            "snippet" => Ok(LinkFormat::Snippet),
            other => Err(format!(
                "invalid link format '{other}', expected path-line|markdown|winc-uri|snippet"
            )),
        }
    }
}

pub fn format_location_link(
    relative_path: &str,
    abs_path: Option<&str>,
    start_line: Option<usize>,
    end_line: Option<usize>,
    snippet: Option<&str>,
    title: Option<&str>,
    format: LinkFormat,
) -> String {
    let loc = match (start_line, end_line) {
        (Some(s), Some(e)) if e > s => format!("{relative_path}:{s}-{e}"),
        (Some(s), _) => format!("{relative_path}:{s}"),
        _ => relative_path.to_string(),
    };

    match format {
        LinkFormat::PathLine => loc,
        LinkFormat::Markdown => {
            let label = title
                .filter(|t| !t.trim().is_empty())
                .map(|t| format!("{} ({loc})", sanitize_single_line(t)))
                .unwrap_or_else(|| loc.clone());
            let anchor = match (start_line, end_line) {
                (Some(s), Some(e)) if e > s => format!("#L{s}-L{e}"),
                (Some(s), _) => format!("#L{s}"),
                _ => String::new(),
            };
            format!("[{label}]({relative_path}{anchor})")
        }
        LinkFormat::WincUri => {
            let path_for_uri = abs_path.unwrap_or(relative_path);
            let encoded_path = percent_encode_path(path_for_uri);
            let line_suffix = match (start_line, end_line) {
                (Some(s), Some(e)) if e > s => format!(":{s}-{e}"),
                (Some(s), _) => format!(":{s}"),
                _ => String::new(),
            };
            let mut uri = format!("winc://file{encoded_path}{line_suffix}");
            if let Some(sn) = snippet.filter(|s| !s.trim().is_empty()) {
                let first_line = truncate_chars(&sanitize_single_line(sn), 120);
                uri.push_str("?snippet=");
                uri.push_str(&percent_encode_query(&first_line));
            }
            uri
        }
        LinkFormat::Snippet => {
            let preview = snippet
                .filter(|s| !s.trim().is_empty())
                .map(|s| truncate_chars(&sanitize_single_line(s), 100));
            match preview {
                Some(p) => format!("{loc}  // {p}"),
                None => loc,
            }
        }
    }
}

pub fn format_tag_link(tag: &RefTag, abs_path: Option<&str>, format: LinkFormat) -> String {
    match tag.kind {
        TagKind::Comment => tag.title.clone(),
        TagKind::GlobalSnippet => {
            if let Some(rel) = tag.relative_path.as_deref() {
                format_location_link(
                    rel,
                    abs_path,
                    tag.start_line,
                    tag.end_line,
                    tag.snippet.as_deref(),
                    Some(&tag.title),
                    format,
                )
            } else {
                tag.snippet.clone().unwrap_or_else(|| tag.title.clone())
            }
        }
        TagKind::File | TagKind::FileSnippet => {
            let rel = tag.relative_path.as_deref().unwrap_or("");
            format_location_link(
                rel,
                abs_path,
                tag.start_line,
                tag.end_line,
                tag.snippet.as_deref(),
                Some(&tag.title),
                format,
            )
        }
    }
}

fn percent_encode_path(path: &str) -> String {
    let mut out = String::with_capacity(path.len() + 8);
    if !path.starts_with('/') {
        out.push('/');
    }
    for b in path.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => {
                out.push(b as char);
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn percent_encode_query(val: &str) -> String {
    let mut out = String::with_capacity(val.len() + 16);
    for b in val.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            b' ' => out.push_str("%20"),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Copies `text` to the system clipboard using platform-native utilities.
pub fn copy_to_clipboard(text: &str) -> Result<(), String> {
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

/// Best-effort syntax language identifier from a file path for Winc `code` nodes.
pub fn language_from_path(path: &str) -> &'static str {
    let ext = Path::new(path)
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase());
    match ext.as_deref() {
        Some("rs") => "rust",
        Some("ts" | "mts" | "cts") => "typescript",
        Some("tsx") => "tsx",
        Some("js" | "mjs" | "cjs") => "javascript",
        Some("jsx") => "jsx",
        Some("py" | "pyi") => "python",
        Some("go") => "go",
        Some("java") => "java",
        Some("kt" | "kts") => "kotlin",
        Some("swift") => "swift",
        Some("c" | "h") => "c",
        Some("cc" | "cpp" | "cxx" | "hpp" | "hxx") => "cpp",
        Some("cs") => "csharp",
        Some("rb") => "ruby",
        Some("php") => "php",
        Some("sh" | "bash" | "zsh") => "bash",
        Some("json" | "jsonc") => "json",
        Some("toml") => "toml",
        Some("yml" | "yaml") => "yaml",
        Some("md" | "markdown") => "markdown",
        Some("html" | "htm") => "html",
        Some("css" | "scss") => "css",
        Some("sql") => "sql",
        Some("xml" | "svg" | "plist") => "xml",
        Some("lua") => "lua",
        Some("zig") => "zig",
        _ => "text",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_all_link_styles() {
        let p = "src/auth.rs";
        let abs = "/repo/src/auth.rs";
        assert_eq!(
            format_location_link(
                p,
                Some(abs),
                Some(10),
                Some(15),
                Some("fn login()"),
                Some("Login"),
                LinkFormat::PathLine
            ),
            "src/auth.rs:10-15"
        );
        assert_eq!(
            format_location_link(
                p,
                Some(abs),
                Some(10),
                Some(15),
                None,
                Some("Login"),
                LinkFormat::Markdown
            ),
            "[Login (src/auth.rs:10-15)](src/auth.rs#L10-L15)"
        );
        assert_eq!(
            format_location_link(
                p,
                Some(abs),
                Some(10),
                Some(10),
                Some("fn a()"),
                None,
                LinkFormat::WincUri
            ),
            "winc://file/repo/src/auth.rs:10?snippet=fn%20a%28%29"
        );
        assert_eq!(
            format_location_link(
                p,
                Some(abs),
                Some(10),
                Some(12),
                Some("let x = 1;"),
                None,
                LinkFormat::Snippet
            ),
            "src/auth.rs:10-12  // let x = 1;"
        );
    }
}
