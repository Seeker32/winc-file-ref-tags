use crate::model::{RefTag, TagKind, sanitize_single_line, truncate_chars};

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
