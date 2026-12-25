use crate::json::{self, JsonValue};
use std::time::{SystemTime, UNIX_EPOCH};

pub const STORE_VERSION: i64 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TagKind {
    File,
    FileSnippet,
    GlobalSnippet,
    Comment,
}

impl TagKind {
    pub fn as_str(self) -> &'static str {
        match self {
            TagKind::File => "file",
            TagKind::FileSnippet => "file-snippet",
            TagKind::GlobalSnippet => "global-snippet",
            TagKind::Comment => "comment",
        }
    }

    pub fn from_str(s: &str) -> Result<Self, String> {
        match s {
            "file" => Ok(TagKind::File),
            "file-snippet" => Ok(TagKind::FileSnippet),
            "global-snippet" => Ok(TagKind::GlobalSnippet),
            "comment" => Ok(TagKind::Comment),
            other => Err(format!("unknown tag kind: {other}")),
        }
    }

    pub fn badge(self) -> &'static str {
        match self {
            TagKind::File => "File",
            TagKind::FileSnippet => "Snippet",
            TagKind::GlobalSnippet => "Global",
            TagKind::Comment => "Comment",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefTag {
    pub id: String,
    pub kind: TagKind,
    pub title: String,
    pub relative_path: Option<String>,
    pub start_line: Option<usize>,
    pub start_column: Option<usize>,
    pub end_line: Option<usize>,
    pub end_column: Option<usize>,
    pub snippet: Option<String>,
    pub context_before: Option<String>,
    pub context_after: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagStore {
    pub version: i64,
    pub tags: Vec<RefTag>,
}

impl Default for TagStore {
    fn default() -> Self {
        Self {
            version: STORE_VERSION,
            tags: Vec::new(),
        }
    }
}

impl TagStore {
    pub fn to_json_string(&self) -> String {
        let tags_json = self.tags.iter().map(RefTag::to_json).collect();
        let root = JsonValue::Object(vec![
            ("version".to_string(), JsonValue::Number(self.version)),
            ("tags".to_string(), JsonValue::Array(tags_json)),
        ]);
        root.to_pretty_string()
    }

    pub fn from_json_str(content: &str) -> Result<Self, String> {
        let root = json::parse(content).map_err(|e| e.to_string())?;
        let version = root
            .get("version")
            .and_then(JsonValue::as_i64)
            .unwrap_or(STORE_VERSION);
        let tags_val = root
            .get("tags")
            .and_then(JsonValue::as_array)
            .ok_or_else(|| "missing or invalid 'tags' array".to_string())?;
        let mut tags = Vec::with_capacity(tags_val.len());
        for item in tags_val {
            tags.push(RefTag::from_json(item)?);
        }
        Ok(Self { version, tags })
    }
}

impl RefTag {
    pub fn to_json(&self) -> JsonValue {
        let mut entries = vec![
            ("id".to_string(), JsonValue::String(self.id.clone())),
            (
                "kind".to_string(),
                JsonValue::String(self.kind.as_str().to_string()),
            ),
            ("title".to_string(), JsonValue::String(self.title.clone())),
        ];
        if let Some(ref p) = self.relative_path {
            entries.push(("relativePath".to_string(), JsonValue::String(p.clone())));
        }
        if let Some(n) = self.start_line {
            entries.push(("startLine".to_string(), JsonValue::Number(n as i64)));
        }
        if let Some(n) = self.start_column {
            entries.push(("startColumn".to_string(), JsonValue::Number(n as i64)));
        }
        if let Some(n) = self.end_line {
            entries.push(("endLine".to_string(), JsonValue::Number(n as i64)));
        }
        if let Some(n) = self.end_column {
            entries.push(("endColumn".to_string(), JsonValue::Number(n as i64)));
        }
        if let Some(ref s) = self.snippet {
            entries.push(("snippet".to_string(), JsonValue::String(s.clone())));
        }
        if let Some(ref s) = self.context_before {
            entries.push(("contextBefore".to_string(), JsonValue::String(s.clone())));
        }
        if let Some(ref s) = self.context_after {
            entries.push(("contextAfter".to_string(), JsonValue::String(s.clone())));
        }
        entries.push((
            "createdAt".to_string(),
            JsonValue::String(self.created_at.clone()),
        ));
        entries.push((
            "updatedAt".to_string(),
            JsonValue::String(self.updated_at.clone()),
        ));
        JsonValue::Object(entries)
    }

    pub fn from_json(v: &JsonValue) -> Result<Self, String> {
        let id = v
            .get("id")
            .and_then(JsonValue::as_str)
            .ok_or_else(|| "tag missing 'id'".to_string())?
            .to_string();
        let kind_str = v
            .get("kind")
            .and_then(JsonValue::as_str)
            .ok_or_else(|| format!("tag '{id}' missing 'kind'"))?;
        let kind = TagKind::from_str(kind_str)?;
        let title = v
            .get("title")
            .and_then(JsonValue::as_str)
            .unwrap_or("")
            .to_string();
        let relative_path = v
            .get("relativePath")
            .and_then(JsonValue::as_str)
            .map(ToString::to_string);
        let start_line = opt_usize(v.get("startLine"));
        let start_column = opt_usize(v.get("startColumn"));
        let end_line = opt_usize(v.get("endLine"));
        let end_column = opt_usize(v.get("endColumn"));
        let snippet = v
            .get("snippet")
            .and_then(JsonValue::as_str)
            .map(ToString::to_string);
        let context_before = v
            .get("contextBefore")
            .and_then(JsonValue::as_str)
            .map(ToString::to_string);
        let context_after = v
            .get("contextAfter")
            .and_then(JsonValue::as_str)
            .map(ToString::to_string);
        let created_at = v
            .get("createdAt")
            .and_then(JsonValue::as_str)
            .unwrap_or("")
            .to_string();
        let updated_at = v
            .get("updatedAt")
            .and_then(JsonValue::as_str)
            .unwrap_or("")
            .to_string();

        Ok(Self {
            id,
            kind,
            title,
            relative_path,
            start_line,
            start_column,
            end_line,
            end_column,
            snippet,
            context_before,
            context_after,
            created_at,
            updated_at,
        })
    }

    pub fn display_choice_label(&self) -> String {
        let badge = self.kind.badge();
        match self.kind {
            TagKind::Comment => format!("[{badge}] {}", sanitize_single_line(&self.title)),
            TagKind::GlobalSnippet => {
                let preview = self
                    .snippet
                    .as_deref()
                    .map(|s| truncate_chars(&sanitize_single_line(s), 48))
                    .unwrap_or_default();
                if self.title.is_empty() || self.title == preview {
                    format!("[{badge}] {preview}")
                } else {
                    format!(
                        "[{badge}] {} — {preview}",
                        sanitize_single_line(&self.title)
                    )
                }
            }
            TagKind::File => {
                let path = self.relative_path.as_deref().unwrap_or("");
                if self.title.is_empty() || self.title == path {
                    format!("[{badge}] {path}")
                } else {
                    format!("[{badge}] {} ({path})", sanitize_single_line(&self.title))
                }
            }
            TagKind::FileSnippet => {
                let path = self.relative_path.as_deref().unwrap_or("");
                let loc = match (self.start_line, self.end_line) {
                    (Some(s), Some(e)) if e > s => format!("{path}:{s}-{e}"),
                    (Some(s), _) => format!("{path}:{s}"),
                    _ => path.to_string(),
                };
                if self.title.is_empty() {
                    format!("[{badge}] {loc}")
                } else {
                    format!("[{badge}] {} ({loc})", sanitize_single_line(&self.title))
                }
            }
        }
    }
}

fn opt_usize(val: Option<&JsonValue>) -> Option<usize> {
    val.and_then(JsonValue::as_i64)
        .and_then(|n| usize::try_from(n).ok())
}

pub fn sanitize_single_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut chars = s.chars();
    let collected: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{collected}…")
    } else {
        collected
    }
}

pub fn generate_tag_id(existing: &[RefTag]) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id() as u128;
    let mut seq = 0u32;
    loop {
        let hash = fnv1a_64(&format!("{nanos}:{pid}:{seq}"));
        let id = format!("t_{hash:012x}");
        if !existing.iter().any(|t| t.id == id) {
            return id;
        }
        seq = seq.wrapping_add(1);
    }
}

pub fn now_iso8601_utc() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let hour = rem / 3600;
    let min = (rem % 3600) / 60;
    let sec = rem % 60;
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{min:02}:{sec:02}Z")
}

/// Howard Hinnant's civil-from-days algorithm (UTC Gregorian calendar).
fn civil_from_days(days_since_epoch: i64) -> (i64, u32, u32) {
    let z = days_since_epoch + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    (year, m as u32, d as u32)
}

pub fn fnv1a_64(input: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in input.as_bytes() {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}
