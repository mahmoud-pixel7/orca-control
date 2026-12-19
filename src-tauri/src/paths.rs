use percent_encoding::percent_decode_str;
use std::path::{Path, PathBuf};

pub fn home_dir() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("."))
}

pub fn local_app_data() -> PathBuf {
    dirs::data_local_dir().unwrap_or_else(|| home_dir().join("AppData").join("Local"))
}

pub fn roaming_app_data() -> PathBuf {
    dirs::config_dir().unwrap_or_else(|| home_dir().join("AppData").join("Roaming"))
}

pub fn app_data_dir() -> PathBuf {
    let dir = local_app_data().join("OrcaControl");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

pub fn orca_cli() -> PathBuf {
    let default_path = local_app_data()
        .join("Programs")
        .join("orca")
        .join("resources")
        .join("bin")
        .join("orca.exe");
    if default_path.is_file() {
        return default_path;
    }
    if let Some(found) = find_on_path("orca.exe") {
        return found;
    }
    default_path
}

pub fn orca_desktop_exe() -> PathBuf {
    local_app_data()
        .join("Programs")
        .join("orca")
        .join("Orca.exe")
}

pub fn orca_runtime_json() -> PathBuf {
    roaming_app_data().join("orca").join("orca-runtime.json")
}

pub fn orca_profile_db() -> PathBuf {
    roaming_app_data()
        .join("orca")
        .join("profiles")
        .join("local-default")
        .join("profile-state.db")
}

pub fn orca_session_db() -> PathBuf {
    roaming_app_data()
        .join("orca")
        .join("agent-session-domain.db")
}

pub fn codex_sessions_dir() -> PathBuf {
    home_dir().join(".codex").join("sessions")
}

pub fn claude_projects_dir() -> PathBuf {
    home_dir().join(".claude").join("projects")
}

pub fn opencode_db() -> PathBuf {
    home_dir()
        .join(".local")
        .join("share")
        .join("opencode")
        .join("opencode.db")
}

/// Locates OpenCode Desktop's live SQLite state database (`%APPDATA%\rune-opencode.*\opencode.sqlite`),
/// preferring the stable channel and falling back to the most recently modified channel if present.
pub fn opencode_desktop_state_db() -> Option<PathBuf> {
    let roaming = roaming_app_data();
    let stable = roaming.join("rune-opencode.stable").join("opencode.sqlite");
    if stable.is_file() {
        return Some(stable);
    }
    let mut best: Option<(std::time::SystemTime, PathBuf)> = None;
    if let Ok(entries) = std::fs::read_dir(&roaming) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if !name.starts_with("rune-opencode") {
                continue;
            }
            let candidate = entry.path().join("opencode.sqlite");
            if candidate.is_file() {
                let mt = candidate
                    .metadata()
                    .and_then(|m| m.modified())
                    .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
                if best.as_ref().map_or(true, |(b, _)| mt > *b) {
                    best = Some((mt, candidate));
                }
            }
        }
    }
    best.map(|(_, p)| p)
}

pub fn antigravity_db() -> PathBuf {
    home_dir()
        .join(".gemini")
        .join("antigravity")
        .join("conversation_summaries.db")
}

pub fn find_on_path(binary_name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(binary_name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Auto-discovers the latest installed OpenCode CLI binary on Windows.
pub fn detect_opencode_cli() -> Option<PathBuf> {
    let base = local_app_data().join("Programs").join("@opencode-aidesktop");
    let candidates = [
        base.join("opencode-cli.exe"),
        base.join("resources").join("opencode-cli.exe"),
    ];
    for c in candidates {
        if c.is_file() {
            return Some(c);
        }
    }
    find_on_path("opencode.exe")
        .or_else(|| find_on_path("opencode-cli.exe"))
}

/// Auto-discovers the newest installed Claude Code CLI binary (survives Claude Desktop updates).
pub fn detect_claude_cli() -> Option<PathBuf> {
    let claude_data = local_app_data().join("Claude-Data");
    let mut best: Option<(std::time::SystemTime, PathBuf)> = None;
    if claude_data.is_dir() {
        if let Ok(entries) = std::fs::read_dir(&claude_data) {
            for entry in entries.flatten() {
                let cc_dir = entry.path().join("claude-code");
                if !cc_dir.is_dir() {
                    continue;
                }
                if let Ok(vers) = std::fs::read_dir(&cc_dir) {
                    for ver in vers.flatten() {
                        let direct = ver.path().join("claude.exe");
                        if direct.is_file() {
                            if let Ok(meta) = direct.metadata() {
                                if let Ok(mt) = meta.modified() {
                                    if best.as_ref().map_or(true, |(b, _)| mt > *b) {
                                        best = Some((mt, direct));
                                    }
                                }
                            }
                        }
                        if let Ok(sub) = std::fs::read_dir(ver.path()) {
                            for s in sub.flatten() {
                                let nested = s.path().join("claude.exe");
                                if nested.is_file() {
                                    if let Ok(meta) = nested.metadata() {
                                        if let Ok(mt) = meta.modified() {
                                            if best.as_ref().map_or(true, |(b, _)| mt > *b) {
                                                best = Some((mt, nested));
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    if let Some((_, p)) = best {
        return Some(p);
    }
    find_on_path("claude.exe").or_else(|| find_on_path("claude.cmd"))
}

/// Auto-discovers the Antigravity CLI (`agy.exe`).
pub fn detect_antigravity_cli() -> Option<PathBuf> {
    let default_agy = local_app_data().join("agy").join("bin").join("agy.exe");
    if default_agy.is_file() {
        return Some(default_agy);
    }
    find_on_path("agy.exe")
}

/// Returns a clean display label for a workspace path (`~` for home, basename otherwise).
pub fn path_label(raw: &str) -> String {
    let mut text = raw.trim().to_string();
    if text.is_empty() {
        return String::new();
    }
    if text.to_ascii_lowercase().starts_with("file://") {
        let stripped = text
            .trim_start_matches("file://")
            .trim_start_matches("FILE://");
        let decoded = percent_decode_str(stripped).decode_utf8_lossy().to_string();
        let bytes = decoded.as_bytes();
        if bytes.len() >= 3 && bytes[0] == b'/' && bytes[1].is_ascii_alphabetic() && bytes[2] == b':' {
            text = decoded[1..].to_string();
        } else {
            text = decoded;
        }
    }
    let normalized = text.replace('\\', "/");
    let trimmed = normalized.trim_end_matches('/');
    let candidate = Path::new(trimmed);
    let home = home_dir();
    if let (Ok(c_res), Ok(h_res)) = (candidate.canonicalize(), home.canonicalize()) {
        if c_res == h_res {
            return "~".to_string();
        }
    } else if trimmed.eq_ignore_ascii_case(&home.to_string_lossy().replace('\\', "/").trim_end_matches('/')) {
        return "~".to_string();
    }
    candidate
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| trimmed.to_string())
}

pub fn expand_workspace_path(raw: &str) -> PathBuf {
    let t = raw.trim();
    if t.is_empty() || t == "~" {
        return home_dir();
    }
    if let Some(rest) = t.strip_prefix("~/").or_else(|| t.strip_prefix("~\\")) {
        return home_dir().join(rest);
    }
    PathBuf::from(t)
}

/// Returns a clean canonical Windows path without the `\\?\` verbatim prefix or trailing slashes.
pub fn clean_windows_path(path: &Path) -> PathBuf {
    let resolved = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let s = resolved.to_string_lossy();
    let stripped = s.strip_prefix(r"\\?\").unwrap_or(&s);
    // Keep drive root like `C:\`, strip trailing slashes from subdirectories
    let trimmed = if stripped.len() > 3 {
        stripped.trim_end_matches(['\\', '/'])
    } else {
        stripped
    };
    PathBuf::from(trimmed)
}
