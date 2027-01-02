use crate::paths;
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::OnceLock;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserPrefs {
    #[serde(default = "default_theme")]
    pub theme: String,
    #[serde(default = "default_lang")]
    pub lang: String,
    #[serde(default)]
    pub pinned_providers: Vec<String>,
    #[serde(default)]
    pub pinned_sessions: Vec<String>,
    #[serde(default)]
    pub hidden_providers: Vec<String>,
    /// Agents left out of the lists for choosing one
    #[serde(default)]
    pub hidden_agents: Vec<String>,
    /// The order the person dragged the agents into, used wherever agents are listed
    #[serde(default)]
    pub agent_order: Vec<String>,
    #[serde(default)]
    pub recent_workspaces: Vec<String>,
    /// Last-used timestamp (epoch ms) for workspaces remembered by this app.
    #[serde(default)]
    pub workspace_timestamps: std::collections::HashMap<String, i64>,
    /// Workspaces hidden/removed from the project picker list (files on disk are never touched).
    #[serde(default)]
    pub hidden_workspaces: Vec<String>,
    /// Project picker memory source mode: "all" (this app + agents), "app" (this app only), or "agents".
    #[serde(default = "default_workspace_source_mode")]
    pub workspace_source_mode: String,
    /// When workspace_source_mode == "agents", selected agent source IDs (empty = all agents).
    #[serde(default)]
    pub workspace_source_agents: Vec<String>,
    #[serde(default)]
    pub last_workspace: Option<String>,
    /// Off: closing the window closes Orca Control and Orca. (Replaces `minimizeToTray`, which was on.)
    #[serde(default)]
    pub keep_in_tray: bool,
    #[serde(default = "default_true")]
    pub notifications: bool,
    #[serde(default = "default_orca_mode")]
    pub orca_preferred_mode: String,
    #[serde(default)]
    pub last_session_id: Option<String>,
    /// Allows paired Android phones on Wi-Fi or Tailscale to control Orca Control.
    #[serde(default = "default_true")]
    pub mobile_remote_enabled: bool,
    #[serde(default = "default_mobile_port")]
    pub mobile_port: u16,
}

fn default_theme() -> String {
    "dark".to_string()
}
fn default_lang() -> String {
    "ar".to_string()
}
fn default_true() -> bool {
    true
}
fn default_orca_mode() -> String {
    "headless".to_string()
}
fn default_mobile_port() -> u16 {
    38471
}
fn default_workspace_source_mode() -> String {
    "all".to_string()
}

impl Default for UserPrefs {
    fn default() -> Self {
        Self {
            theme: default_theme(),
            lang: default_lang(),
            pinned_providers: Vec::new(),
            pinned_sessions: Vec::new(),
            hidden_providers: Vec::new(),
            hidden_agents: Vec::new(),
            agent_order: Vec::new(),
            recent_workspaces: Vec::new(),
            workspace_timestamps: std::collections::HashMap::new(),
            hidden_workspaces: Vec::new(),
            workspace_source_mode: default_workspace_source_mode(),
            workspace_source_agents: Vec::new(),
            last_workspace: None,
            keep_in_tray: false,
            notifications: true,
            orca_preferred_mode: default_orca_mode(),
            last_session_id: None,
            mobile_remote_enabled: true,
            mobile_port: default_mobile_port(),
        }
    }
}

static PREFS_STATE: OnceLock<RwLock<UserPrefs>> = OnceLock::new();

fn prefs_file() -> PathBuf {
    paths::app_data_dir().join("prefs.json")
}

fn store() -> &'static RwLock<UserPrefs> {
    PREFS_STATE.get_or_init(|| RwLock::new(crate::storage::load_json(&prefs_file()).unwrap_or_default()))
}

pub fn get_prefs() -> UserPrefs {
    store().read().clone()
}

fn save_locked(prefs: &UserPrefs) -> Result<(), String> {
    let body = serde_json::to_string_pretty(prefs).map_err(|e| e.to_string())?;
    crate::storage::atomic_write(&prefs_file(), &body)
}

/// Saves what the settings screen owns. The workspace history is kept by the backend, so an older
/// copy held by the page never overwrites it.
pub fn save_prefs(next: UserPrefs) -> Result<UserPrefs, String> {
    let mut cleaned = next;
    if cleaned.theme != "light" && cleaned.theme != "dark" {
        cleaned.theme = default_theme();
    }
    if cleaned.lang != "ar" && cleaned.lang != "en" {
        cleaned.lang = default_lang();
    }
    if cleaned.orca_preferred_mode != "headless" && cleaned.orca_preferred_mode != "desktop" {
        cleaned.orca_preferred_mode = default_orca_mode();
    }
    if cleaned.mobile_port < 1024 {
        cleaned.mobile_port = default_mobile_port();
    }
    let mut guard = store().write();
    cleaned.recent_workspaces = guard.recent_workspaces.clone();
    cleaned.workspace_timestamps = guard.workspace_timestamps.clone();
    cleaned.hidden_workspaces = guard.hidden_workspaces.clone();
    cleaned.workspace_source_mode = guard.workspace_source_mode.clone();
    cleaned.workspace_source_agents = guard.workspace_source_agents.clone();
    cleaned.last_workspace = guard.last_workspace.clone();
    cleaned.pinned_sessions = guard.pinned_sessions.clone();
    cleaned.mobile_remote_enabled = guard.mobile_remote_enabled;
    cleaned.mobile_port = guard.mobile_port;
    *guard = cleaned.clone();
    save_locked(&cleaned)?;
    Ok(cleaned)
}

pub fn pinned_sessions() -> Vec<String> {
    store().read().pinned_sessions.clone()
}

pub fn set_session_pinned(id: &str, pinned: bool) -> Result<Vec<String>, String> {
    let trimmed = id.trim();
    if trimmed.is_empty() {
        return Err("INVALID_SESSION_ID".to_string());
    }
    let mut guard = store().write();
    guard.pinned_sessions.retain(|s| s != trimmed);
    if pinned {
        guard.pinned_sessions.insert(0, trimmed.to_string());
        guard.pinned_sessions.truncate(100);
    }
    let out = guard.pinned_sessions.clone();
    save_locked(&guard)?;
    Ok(out)
}

pub fn set_mobile_remote_enabled(enabled: bool) -> Result<u16, String> {
    let mut guard = store().write();
    guard.mobile_remote_enabled = enabled;
    let port = guard.mobile_port;
    save_locked(&guard)?;
    Ok(port)
}

fn normalize_workspace_key(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let expanded = paths::expand_workspace_path(trimmed);
    let cleaned = if expanded.exists() {
        paths::clean_windows_path(&expanded)
    } else {
        let s = trimmed
            .strip_prefix(r"\\?\")
            .unwrap_or(trimmed)
            .replace('/', "\\");
        let s = if s.len() > 3 {
            s.trim_end_matches('\\')
        } else {
            s.as_str()
        };
        PathBuf::from(s)
    };
    cleaned.to_string_lossy().to_string()
}

pub fn remember_workspace(workspace: &str) {
    let cleaned = normalize_workspace_key(workspace);
    if cleaned.is_empty() {
        return;
    }
    let mut guard = store().write();
    guard.last_workspace = Some(cleaned.clone());
    guard
        .recent_workspaces
        .retain(|w| !normalize_workspace_key(w).eq_ignore_ascii_case(&cleaned));
    guard.recent_workspaces.insert(0, cleaned.clone());
    guard.recent_workspaces.truncate(40);
    let now_ms = chrono::Utc::now().timestamp_millis();
    guard
        .workspace_timestamps
        .retain(|k, _| !normalize_workspace_key(k).eq_ignore_ascii_case(&cleaned));
    guard.workspace_timestamps.insert(cleaned.clone(), now_ms);
    guard
        .hidden_workspaces
        .retain(|w| !normalize_workspace_key(w).eq_ignore_ascii_case(&cleaned));
    let _ = save_locked(&guard);
    crate::workspaces::invalidate_cache();
}

pub fn hide_workspace(workspace: &str) -> Result<UserPrefs, String> {
    let cleaned = normalize_workspace_key(workspace);
    if cleaned.is_empty() {
        return Err("INVALID_WORKSPACE".to_string());
    }
    let mut guard = store().write();
    if !guard
        .hidden_workspaces
        .iter()
        .any(|w| normalize_workspace_key(w).eq_ignore_ascii_case(&cleaned))
    {
        guard.hidden_workspaces.insert(0, cleaned);
        guard.hidden_workspaces.truncate(200);
    }
    let out = guard.clone();
    save_locked(&out)?;
    drop(guard);
    crate::workspaces::invalidate_cache();
    Ok(out)
}

pub fn unhide_workspace(workspace: &str) -> Result<UserPrefs, String> {
    let cleaned = normalize_workspace_key(workspace);
    if cleaned.is_empty() {
        return Err("INVALID_WORKSPACE".to_string());
    }
    let mut guard = store().write();
    guard
        .hidden_workspaces
        .retain(|w| !normalize_workspace_key(w).eq_ignore_ascii_case(&cleaned));
    let out = guard.clone();
    save_locked(&out)?;
    drop(guard);
    crate::workspaces::invalidate_cache();
    Ok(out)
}

pub fn clear_hidden_workspaces() -> Result<UserPrefs, String> {
    let mut guard = store().write();
    guard.hidden_workspaces.clear();
    let out = guard.clone();
    save_locked(&out)?;
    drop(guard);
    crate::workspaces::invalidate_cache();
    Ok(out)
}

pub fn set_workspace_sources(mode: &str, agents: Vec<String>) -> Result<UserPrefs, String> {
    const VALID_AGENTS: [&str; 5] = ["orca", "codex", "claude", "opencode", "antigravity"];
    let clean_mode = match mode.trim().to_ascii_lowercase().as_str() {
        "app" => "app",
        "agents" => "agents",
        _ => "all",
    };
    let mut clean_agents = Vec::new();
    for a in agents {
        let low = a.trim().to_ascii_lowercase();
        let mapped = if low == "opencode2" {
            "opencode".to_string()
        } else {
            low
        };
        if VALID_AGENTS.contains(&mapped.as_str()) && !clean_agents.contains(&mapped) {
            clean_agents.push(mapped);
        }
    }
    if clean_agents.len() == VALID_AGENTS.len() {
        clean_agents.clear();
    }
    let mut guard = store().write();
    guard.workspace_source_mode = clean_mode.to_string();
    guard.workspace_source_agents = clean_agents;
    let out = guard.clone();
    save_locked(&out)?;
    drop(guard);
    crate::workspaces::invalidate_cache();
    Ok(out)
}
