use crate::model::{TagStore, fnv1a_64};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StorageMode {
    Workspace,
    Local,
}

impl StorageMode {
    pub fn from_str(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "" | "workspace" => Ok(StorageMode::Workspace),
            "local" => Ok(StorageMode::Local),
            other => Err(format!(
                "invalid storage mode '{other}', expected 'workspace' or 'local'"
            )),
        }
    }
}

pub fn resolve_storage_path(workspace: &Path, mode: StorageMode) -> Result<PathBuf, String> {
    match mode {
        StorageMode::Workspace => Ok(workspace.join(".winc").join("file-ref-tags.json")),
        StorageMode::Local => {
            let base = local_config_dir()?;
            let canonical = fs::canonicalize(workspace).unwrap_or_else(|_| workspace.to_path_buf());
            let key = canonical.to_string_lossy();
            let hash = fnv1a_64(&key);
            Ok(base.join(format!("{hash:016x}.json")))
        }
    }
}

fn local_config_dir() -> Result<PathBuf, String> {
    if let Ok(override_dir) = std::env::var("FILE_REF_TAGS_LOCAL_DIR") {
        if !override_dir.trim().is_empty() {
            return Ok(PathBuf::from(override_dir));
        }
    }
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
        if !xdg.trim().is_empty() {
            return Ok(PathBuf::from(xdg).join("winc-file-ref-tags"));
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        if !home.trim().is_empty() {
            return Ok(PathBuf::from(home)
                .join(".config")
                .join("winc-file-ref-tags"));
        }
    }
    if let Ok(appdata) = std::env::var("APPDATA") {
        if !appdata.trim().is_empty() {
            return Ok(PathBuf::from(appdata).join("winc-file-ref-tags"));
        }
    }
    Err("unable to determine user config directory for local storage".to_string())
}

pub fn load_store(path: &Path) -> Result<TagStore, String> {
    if !path.exists() {
        return Ok(TagStore::default());
    }
    let content =
        fs::read_to_string(path).map_err(|e| format!("failed to read {}: {e}", path.display()))?;
    if content.trim().is_empty() {
        return Ok(TagStore::default());
    }
    TagStore::from_json_str(&content)
}

pub fn save_store(path: &Path, store: &TagStore) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create directory {}: {e}", parent.display()))?;
    }
    let serialized = store.to_json_string();
    let tmp_path = path.with_extension(format!("json.tmp.{}", std::process::id()));
    fs::write(&tmp_path, serialized)
        .map_err(|e| format!("failed to write {}: {e}", tmp_path.display()))?;
    fs::rename(&tmp_path, path)
        .map_err(|e| format!("failed to replace {}: {e}", path.display()))?;
    Ok(())
}

pub fn ensure_store_file(path: &Path) -> Result<(), String> {
    if !path.exists() {
        save_store(path, &TagStore::default())?;
    }
    Ok(())
}

/// Converts a file path to a normalized POSIX-style workspace-relative path when inside `workspace`.
pub fn to_relative_path(workspace: &Path, file_path: &Path) -> String {
    let ws_canon = fs::canonicalize(workspace).unwrap_or_else(|_| workspace.to_path_buf());
    let file_canon = fs::canonicalize(file_path).unwrap_or_else(|_| file_path.to_path_buf());
    let rel = file_canon
        .strip_prefix(&ws_canon)
        .or_else(|_| file_path.strip_prefix(workspace))
        .unwrap_or(file_path);
    rel.to_string_lossy().replace('\\', "/")
}

pub fn resolve_workspace_file(workspace: &Path, stored_path: &str) -> PathBuf {
    let p = PathBuf::from(stored_path);
    if p.is_absolute() {
        p
    } else {
        workspace.join(p)
    }
}
