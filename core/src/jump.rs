use std::path::{Path, PathBuf};
use std::process::Command;

/// Formats a `winc` CLI location argument (`file`, `file:line`, `file:line:col`, or `file:start-end`).
pub fn format_winc_target(
    file_path: &Path,
    start_line: Option<usize>,
    start_column: Option<usize>,
    end_line: Option<usize>,
) -> String {
    let path_str = file_path.to_string_lossy();
    match (start_line, end_line) {
        (Some(s), Some(e)) if e > s => format!("{path_str}:{s}-{e}"),
        (Some(s), _) => match start_column {
            Some(c) if c > 1 => format!("{path_str}:{s}:{c}"),
            _ => format!("{path_str}:{s}"),
        },
        _ => path_str.to_string(),
    }
}

/// Resolves the `winc` CLI binary, handling minimal GUI PATH on macOS/Linux/Windows.
pub fn find_winc_binary(explicit: Option<&str>) -> PathBuf {
    if let Some(p) = explicit.filter(|s| !s.trim().is_empty()) {
        return PathBuf::from(p);
    }
    if let Ok(env_bin) = std::env::var("FILE_REF_TAGS_WINC_BIN") {
        if !env_bin.trim().is_empty() {
            return PathBuf::from(env_bin);
        }
    }

    if let Ok(path_var) = std::env::var("PATH") {
        let bin_name = if cfg!(windows) { "winc.exe" } else { "winc" };
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join(bin_name);
            if candidate.is_file() {
                return candidate;
            }
        }
    }

    #[cfg(target_os = "macos")]
    {
        let mut fallbacks = vec![
            PathBuf::from("/usr/local/bin/winc"),
            PathBuf::from("/opt/homebrew/bin/winc"),
            PathBuf::from("/Applications/winc.app/Contents/MacOS/winc"),
        ];
        if let Ok(home) = std::env::var("HOME") {
            fallbacks.push(PathBuf::from(home).join("Applications/winc.app/Contents/MacOS/winc"));
        }
        for candidate in fallbacks {
            if candidate.is_file() {
                return candidate;
            }
        }
    }

    #[cfg(target_os = "linux")]
    {
        for candidate in ["/usr/local/bin/winc", "/usr/bin/winc"] {
            let p = PathBuf::from(candidate);
            if p.is_file() {
                return p;
            }
        }
    }

    PathBuf::from("winc")
}

/// Invokes `winc <target>` to open the file and jump to the requested line/range in the running instance.
pub fn open_in_winc(
    file_path: &Path,
    start_line: Option<usize>,
    start_column: Option<usize>,
    end_line: Option<usize>,
    explicit_winc_bin: Option<&str>,
) -> Result<String, String> {
    let winc_bin = find_winc_binary(explicit_winc_bin);
    let target = format_winc_target(file_path, start_line, start_column, end_line);
    let output = Command::new(&winc_bin)
        .arg(&target)
        .output()
        .map_err(|e| format!("failed to execute '{}': {e}", winc_bin.display()))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(format!(
            "winc exited with status {}: {}",
            output.status,
            if stderr.is_empty() {
                "unknown error"
            } else {
                &stderr
            }
        ));
    }
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_targets_for_file_line_col_and_range() {
        let p = Path::new("/repo/src/main.rs");
        assert_eq!(format_winc_target(p, None, None, None), "/repo/src/main.rs");
        assert_eq!(
            format_winc_target(p, Some(12), Some(1), Some(12)),
            "/repo/src/main.rs:12"
        );
        assert_eq!(
            format_winc_target(p, Some(12), Some(5), Some(12)),
            "/repo/src/main.rs:12:5"
        );
        assert_eq!(
            format_winc_target(p, Some(12), Some(5), Some(20)),
            "/repo/src/main.rs:12-20"
        );
    }
}
