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

pub fn remember_workspace(workspace: &str) {
    let trimmed = workspace.trim();
    if trimmed.is_empty() {
        return;
    }
    let mut guard = store().write();
    guard.last_workspace = Some(trimmed.to_string());
    guard.recent_workspaces.retain(|w| !w.eq_ignore_ascii_case(trimmed));
    guard.recent_workspaces.insert(0, trimmed.to_string());
    guard.recent_workspaces.truncate(8);
    let _ = save_locked(&guard);
}
