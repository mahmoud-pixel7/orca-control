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
    pub hidden_providers: Vec<String>,
    #[serde(default)]
    pub recent_workspaces: Vec<String>,
    #[serde(default)]
    pub last_workspace: Option<String>,
    #[serde(default = "default_true")]
    pub minimize_to_tray: bool,
    #[serde(default = "default_true")]
    pub notifications: bool,
    #[serde(default = "default_orca_mode")]
    pub orca_preferred_mode: String,
    #[serde(default)]
    pub last_session_id: Option<String>,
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

impl Default for UserPrefs {
    fn default() -> Self {
        Self {
            theme: default_theme(),
            lang: default_lang(),
            pinned_providers: Vec::new(),
            hidden_providers: Vec::new(),
            recent_workspaces: Vec::new(),
            last_workspace: None,
            minimize_to_tray: true,
            notifications: true,
            orca_preferred_mode: default_orca_mode(),
            last_session_id: None,
        }
    }
}

static PREFS_STATE: OnceLock<RwLock<UserPrefs>> = OnceLock::new();

fn prefs_file() -> PathBuf {
    paths::app_data_dir().join("prefs.json")
}

fn store() -> &'static RwLock<UserPrefs> {
    PREFS_STATE.get_or_init(|| {
        let loaded = std::fs::read_to_string(prefs_file())
            .ok()
            .and_then(|s| serde_json::from_str::<UserPrefs>(&s).ok())
            .unwrap_or_default();
        RwLock::new(loaded)
    })
}

pub fn get_prefs() -> UserPrefs {
    store().read().clone()
}

pub fn save_prefs(next: UserPrefs) -> Result<UserPrefs, String> {
    let mut cleaned = next;
    if cleaned.theme != "light" && cleaned.theme != "dark" {
        cleaned.theme = "dark".to_string();
    }
    if cleaned.lang != "ar" && cleaned.lang != "en" {
        cleaned.lang = "ar".to_string();
    }
    if cleaned.orca_preferred_mode != "headless" && cleaned.orca_preferred_mode != "desktop" {
        cleaned.orca_preferred_mode = "headless".to_string();
    }
    cleaned.recent_workspaces.truncate(8);
    {
        let mut guard = store().write();
        *guard = cleaned.clone();
    }
    let body = serde_json::to_string_pretty(&cleaned).map_err(|e| e.to_string())?;
    std::fs::write(prefs_file(), body).map_err(|e| e.to_string())?;
    Ok(cleaned)
}

pub fn remember_workspace(workspace: &str) {
    let trimmed = workspace.trim();
    if trimmed.is_empty() {
        return;
    }
    let mut prefs = get_prefs();
    prefs.last_workspace = Some(trimmed.to_string());
    prefs
        .recent_workspaces
        .retain(|w| !w.eq_ignore_ascii_case(trimmed));
    prefs.recent_workspaces.insert(0, trimmed.to_string());
    prefs.recent_workspaces.truncate(8);
    let _ = save_prefs(prefs);
}
