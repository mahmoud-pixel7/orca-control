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
    // Tests must never touch the real rooms, rules and settings
    let dir = if cfg!(test) {
        std::env::temp_dir().join(format!("OrcaControl-test-{}", std::process::id()))
    } else {
        local_app_data().join("OrcaControl")
    };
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

pub fn codex_home_dir() -> PathBuf {
    home_dir().join(".codex")
}

pub fn codex_sessions_dir() -> PathBuf {
    codex_home_dir().join("sessions")
}

pub fn codex_locks_dir() -> PathBuf {
    codex_home_dir().join("thread-writer-locks")
}

pub fn codex_state_db() -> Option<PathBuf> {
    let dir = codex_home_dir();
    let preferred = dir.join("state_5.sqlite");
    if preferred.is_file() {
        return Some(preferred);
    }
    let mut best: Option<(std::time::SystemTime, PathBuf)> = None;
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if name.starts_with("state_") && name.ends_with(".sqlite") {
                let p = entry.path();
                if p.is_file() {
                    let mt = p
                        .metadata()
                        .and_then(|m| m.modified())
                        .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
                    if best.as_ref().map_or(true, |(b, _)| mt > *b) {
                        best = Some((mt, p));
                    }
                }
            }
        }
    }
    best.map(|(_, p)| p)
}

pub fn codex_global_state_file() -> PathBuf {
    codex_home_dir().join(".codex-global-state.json")
}

pub fn codex_config_file() -> PathBuf {
    codex_home_dir().join("config.toml")
}

pub fn claude_projects_dir() -> PathBuf {
    home_dir().join(".claude").join("projects")
}

pub fn claude_credentials_file() -> PathBuf {
    home_dir().join(".claude").join(".credentials.json")
}

pub fn claude_config_file() -> PathBuf {
    home_dir().join(".claude.json")
}

fn claude_desktop_data_files(filename: &str) -> Vec<PathBuf> {
    if cfg!(test) {
        return Vec::new();
    }
    let mut files = Vec::new();
    if let Ok(entries) = std::fs::read_dir(local_app_data().join("Claude-Data")) {
        for entry in entries.flatten() {
            let candidate = entry.path().join(filename);
            if candidate.is_file() {
                files.push(candidate);
            }
        }
    }
    let roaming_candidate = roaming_app_data().join("Claude").join(filename);
    if roaming_candidate.is_file() {
        files.push(roaming_candidate);
    }
    files
}

/// Locates Claude Desktop's local `plan-usage-history.json` files (empty in unit tests).
pub fn claude_usage_history_files() -> Vec<PathBuf> {
    claude_desktop_data_files("plan-usage-history.json")
}

/// Locates Claude Desktop's local `ccd-limit-auto-resume.json` files (empty in unit tests).
pub fn claude_auto_resume_files() -> Vec<PathBuf> {
    claude_desktop_data_files("ccd-limit-auto-resume.json")
}

/// Locates Claude Desktop's local `ccd-session-presets.json` files (empty in unit tests).
pub fn claude_session_preset_files() -> Vec<PathBuf> {
    claude_desktop_data_files("ccd-session-presets.json")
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

pub fn antigravity_vscdb() -> PathBuf {
    roaming_app_data()
        .join("Antigravity")
        .join("User")
        .join("globalStorage")
        .join("state.vscdb")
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

/// Version of a Claude Code executable from its folder: `...\\claude-code\\2.1.354\\...\\claude.exe`.
pub fn claude_code_version(exe: &Path) -> Option<Vec<u32>> {
    let mut parts = exe.components().map(|c| c.as_os_str().to_string_lossy().to_string());
    parts.find(|p| p.eq_ignore_ascii_case("claude-code"))?;
    parts.next()?.split('.').map(|n| n.parse().ok()).collect()
}

/// Auto-discovers the newest installed Claude Code CLI binary (survives Claude Desktop updates).
/// The version number decides, because an update can leave older folders with newer dates.
pub fn detect_claude_cli() -> Option<PathBuf> {
    let subdirs = |dir: PathBuf| -> Vec<PathBuf> {
        std::fs::read_dir(dir)
            .map(|rows| rows.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect())
            .unwrap_or_default()
    };
    subdirs(local_app_data().join("Claude-Data"))
        .into_iter()
        .flat_map(|profile| subdirs(profile.join("claude-code")))
        .flat_map(|version| {
            let nested = subdirs(version.clone());
            std::iter::once(version).chain(nested)
        })
        .map(|dir| dir.join("claude.exe"))
        .filter(|exe| exe.is_file())
        .max_by_key(|exe| {
            let modified = exe.metadata().and_then(|m| m.modified()).ok();
            (claude_code_version(exe), modified)
        })
        .or_else(|| find_on_path("claude.exe"))
        .or_else(|| find_on_path("claude.cmd"))
}

/// Auto-discovers the Antigravity CLI (`agy.exe`).
pub fn detect_antigravity_cli() -> Option<PathBuf> {
    let default_agy = local_app_data().join("agy").join("bin").join("agy.exe");
    if default_agy.is_file() {
        return Some(default_agy);
    }
    find_on_path("agy.exe")
}

/// Extracts `CODEX_CLI_PATH` recorded by Codex Desktop inside `~/.codex/config.toml`.
pub fn codex_cli_from_config(config_text: &str) -> Option<PathBuf> {
    for line in config_text.lines() {
        let trimmed = line.trim();
        let Some(rest) = trimmed.strip_prefix("CODEX_CLI_PATH") else {
            continue;
        };
        let Some((_, rhs)) = rest.split_once('=') else {
            continue;
        };
        let val = rhs.trim();
        let unquoted = if val.starts_with('\'') && val.ends_with('\'') && val.len() >= 2 {
            val[1..val.len() - 1].to_string()
        } else if val.starts_with('"') && val.ends_with('"') && val.len() >= 2 {
            val[1..val.len() - 1].replace("\\\\", "\\")
        } else {
            val.to_string()
        };
        if !unquoted.is_empty() {
            return Some(PathBuf::from(unquoted));
        }
    }
    None
}

/// Auto-discovers the active Codex CLI executable, preferring Codex Desktop's bundled binary
/// so resumed Desktop threads use the exact same version and storage format.
pub fn detect_codex_cli() -> Option<PathBuf> {
    let cfg_path = codex_home_dir().join("config.toml");
    if let Ok(cfg) = std::fs::read_to_string(&cfg_path) {
        if let Some(exe) = codex_cli_from_config(&cfg) {
            if exe.is_file() {
                return Some(exe);
            }
        }
    }

    // Fallback: query the installed OpenAI.Codex WindowsApp package location dynamically
    if !cfg!(test) {
        use std::os::windows::process::CommandExt;
        use std::process::{Command, Stdio};
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        if let Ok(out) = Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-Command",
                "(Get-AppxPackage -Name 'OpenAI.Codex' -ErrorAction SilentlyContinue | Sort-Object Version -Descending | Select-Object -First 1).InstallLocation",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .output()
        {
            let loc = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !loc.is_empty() {
                let candidate = PathBuf::from(loc)
                    .join("app")
                    .join("resources")
                    .join("codex.exe");
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }

    let npm_vendor = roaming_app_data()
        .join("npm")
        .join("node_modules")
        .join("@openai")
        .join("codex")
        .join("node_modules")
        .join("@openai")
        .join("codex-win32-x64")
        .join("vendor")
        .join("x86_64-pc-windows-msvc")
        .join("bin")
        .join("codex.exe");
    if npm_vendor.is_file() {
        return Some(npm_vendor);
    }

    find_on_path("codex.exe")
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
