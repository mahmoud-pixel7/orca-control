use crate::orca_rpc::{self, cache_get_or_load, cache_invalidate, CREATE_NO_WINDOW};
use crate::paths;
use crate::sqlite_win::{SqlParam, SqliteConn};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime};
use tauri::{AppHandle, Emitter};

const DETACHED_PROCESS: u32 = 0x0000_0008;
const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;

/// Detects whether Orca is running in `headless`, `desktop`, or `stopped` mode
/// and measures real Orca working-set memory (MB).
pub fn inspect_orca_processes(force: bool) -> (String, f64, u32) {
    let val = cache_get_or_load("orca:proc_mem", Duration::from_secs(15), force, || {
        let ps = r#"
$procs = Get-CimInstance Win32_Process -Filter "Name='Orca.exe' OR Name='orca.exe'" -ErrorAction SilentlyContinue
$mode = 'stopped'
$ram = 0
$cnt = 0
foreach ($p in $procs) {
  $cnt++
  $gp = Get-Process -Id $p.ProcessId -ErrorAction SilentlyContinue
  if ($gp) { $ram += $gp.WorkingSet64 }
  $cmd = [string]$p.CommandLine
  if ($cmd -match '--type=renderer' -and $cmd -notmatch 'browser-sidecar') { $mode = 'desktop' }
  elseif ($mode -eq 'stopped' -and ($cmd -match 'orcad|serve|daemon|browser-sidecar')) { $mode = 'headless' }
}
if ($cnt -gt 0 -and $mode -eq 'stopped') { $mode = 'headless' }
Write-Output ("$mode|" + [math]::Round($ram / 1MB, 1) + "|$cnt")
"#;
        let out = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", ps])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .output();

        if let Ok(o) = out {
            let s = String::from_utf8_lossy(&o.stdout).trim().to_string();
            let parts: Vec<&str> = s.split('|').collect();
            if parts.len() >= 3 {
                let mode = parts[0].to_string();
                let mb = parts[1].parse::<f64>().unwrap_or(0.0);
                let cnt = parts[2].parse::<u32>().unwrap_or(0);
                return json!({ "mode": mode, "ram": mb, "cnt": cnt });
            }
        }
        json!({ "mode": "stopped", "ram": 0.0, "cnt": 0 })
    });
    let mode = val
        .get("mode")
        .and_then(|v| v.as_str())
        .unwrap_or("stopped")
        .to_string();
    let ram = val.get("ram").and_then(|v| v.as_f64()).unwrap_or(0.0);
    let cnt = val.get("cnt").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
    (mode, ram, cnt)
}

pub fn load_status() -> Value {
    let (proc_mode, ram_mb, proc_count) = inspect_orca_processes(false);
    match orca_rpc::run_orca_json(&["status".into(), "--json".into()], 8) {
        Ok(data) => {
            let result = data.get("result").cloned().unwrap_or_else(|| json!({}));
            let app = result.get("app").cloned().unwrap_or_else(|| json!({}));
            let runtime = result.get("runtime").cloned().unwrap_or_else(|| json!({}));
            let running = app.get("running").and_then(|v| v.as_bool()).unwrap_or(false)
                || runtime.get("reachable").and_then(|v| v.as_bool()).unwrap_or(false);
            let reachable = runtime
                .get("reachable")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let mode = if !running {
                "stopped".to_string()
            } else if proc_mode == "stopped" {
                "headless".to_string()
            } else {
                proc_mode
            };
            json!({
                "running": running,
                "reachable": reachable,
                "mode": mode,
                "ramMb": ram_mb,
                "processCount": proc_count,
                "state": runtime.get("state").and_then(|v| v.as_str()).unwrap_or("unknown"),
                "version": runtime.get("appVersion").and_then(|v| v.as_str()),
                "pid": app.get("pid").and_then(|v| v.as_i64()),
                "runtimeId": runtime.get("runtimeId").and_then(|v| v.as_str()),
                "installed": paths::orca_cli().is_file(),
                "error": Value::Null,
            })
        }
        // The CLI can time out on a busy machine; a live connection proves Orca is up
        Err(_) if proc_count > 0 && orca_rpc::runtime_rpc("agent.list", json!({}), 4_000).is_ok() => json!({
            "running": true,
            "reachable": true,
            "mode": if proc_mode == "stopped" { "headless".to_string() } else { proc_mode },
            "ramMb": ram_mb,
            "processCount": proc_count,
            "state": "ready",
            "version": Value::Null,
            "pid": Value::Null,
            "runtimeId": Value::Null,
            "installed": true,
            "error": Value::Null,
        }),
        Err(err) => json!({
            "running": false,
            "reachable": false,
            "mode": "stopped",
            "ramMb": ram_mb,
            "processCount": proc_count,
            "state": "not_running",
            "version": Value::Null,
            "pid": Value::Null,
            "runtimeId": Value::Null,
            "installed": paths::orca_cli().is_file(),
            "error": err,
        }),
    }
}

pub fn get_status(force: bool) -> Value {
    cache_get_or_load("orca:status", Duration::from_secs(4), force, load_status)
}

pub fn load_accounts() -> Value {
    match orca_rpc::run_orca_json(&["account".into(), "list".into(), "--json".into()], 14) {
        Ok(data) => {
            if data.get("ok").and_then(|v| v.as_bool()) == Some(false) {
                let err = data
                    .get("error")
                    .and_then(|e| e.get("message"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("Account query failed");
                return json!({ "ok": false, "data": {}, "error": err });
            }
            let result = data.get("result").cloned().unwrap_or_else(|| json!({}));
            json!({ "ok": true, "data": result, "error": Value::Null })
        }
        Err(err) => json!({ "ok": false, "data": {}, "error": err }),
    }
}

pub fn get_accounts(force: bool) -> Value {
    cache_get_or_load("orca:accounts", Duration::from_secs(12), force, load_accounts)
}

pub fn load_installed_agents() -> Value {
    match orca_rpc::run_orca_json(&["agent".into(), "installed".into(), "--json".into()], 10)
        .and_then(orca_rpc::unwrap_cli_result)
    {
        Ok(res) => {
            let mut rows = Vec::new();
            if let Some(arr) = res.get("agents").and_then(|v| v.as_array()) {
                for row in arr {
                    if let Some(id) = row.get("id").and_then(|v| v.as_str()) {
                        rows.push(json!({
                            "id": id,
                            "name": row.get("name").and_then(|v| v.as_str()).unwrap_or(id),
                            "default": row.get("default").and_then(|v| v.as_bool()).unwrap_or(false),
                        }));
                    }
                }
            }
            json!({ "ok": true, "agents": rows, "error": Value::Null })
        }
        Err(err) => json!({ "ok": false, "agents": [], "error": err }),
    }
}

pub fn get_installed_agents(force: bool) -> Value {
    cache_get_or_load(
        "orca:installed",
        Duration::from_secs(60),
        force,
        load_installed_agents,
    )
}

fn forget_cached_state() {
    cache_invalidate("orca:status");
    cache_invalidate("orca:proc_mem");
    cache_invalidate("orca:accounts");
    cache_invalidate("orca:installed");
    orca_rpc::cache_invalidate_prefix("models:");
}

pub fn stop_orca() -> Result<Value, String> {
    let _ = Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "Get-Process -Name 'Orca','orca','orca-terminal-host' -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .status();
    std::thread::sleep(Duration::from_millis(900));
    forget_cached_state();
    Ok(json!({ "ok": true, "stopped": true }))
}

/// Starts Orca in either `"headless"` (low-RAM `orca serve --no-pairing --bind 127.0.0.1`)
/// or `"desktop"` (`Orca.exe`) mode. Safely switches modes if already running in the other mode.
pub fn start_orca(mode: &str) -> Result<Value, String> {
    let target_mode = if mode == "desktop" { "desktop" } else { "headless" };
    let current = get_status(true);
    let running = current
        .get("running")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let cur_mode = current
        .get("mode")
        .and_then(|v| v.as_str())
        .unwrap_or("stopped");

    if running && cur_mode == target_mode {
        return Ok(json!({ "ok": true, "already": true, "mode": target_mode }));
    }
    if running && cur_mode != target_mode {
        let _ = stop_orca();
    }
    // Agents updated while Orca was closed are pointed at their new location first
    let _ = heal_agent_paths_offline();

    if target_mode == "headless" {
        let cli = paths::orca_cli();
        if !cli.is_file() {
            return Err("ORCA_NOT_INSTALLED".to_string());
        }
        Command::new(&cli)
            .args(["serve", "--no-pairing", "--bind", "127.0.0.1"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP)
            .spawn()
            .map_err(|e| format!("Failed to start headless Orca: {e}"))?;
    } else {
        let exe = paths::orca_desktop_exe();
        if !exe.is_file() {
            return Err("ORCA_NOT_INSTALLED".to_string());
        }
        let mut cmd = Command::new(&exe);
        if let Some(parent) = exe.parent() {
            cmd.current_dir(parent);
        }
        cmd.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP)
            .spawn()
            .map_err(|e| format!("Failed to start Orca Desktop: {e}"))?;
    }

    forget_cached_state();
    Ok(json!({ "ok": true, "started": true, "mode": target_mode }))
}

// ---------------------------------------------------------------------------
// Orca Settings Inspection, Agent Path Auto-Healing, and Low-RAM Trimmer
// ---------------------------------------------------------------------------

pub fn read_orca_settings() -> Result<Map<String, Value>, String> {
    let db_path = paths::orca_profile_db();
    let con = SqliteConn::open_readonly(&db_path)?;
    let rows = con.query(
        "select payload from profile_state_documents where domain = 'settings'",
        &[],
    )?;
    let payload = rows
        .first()
        .and_then(|r| r.first())
        .and_then(|v| v.as_str())
        .ok_or_else(|| "Orca settings record not found".to_string())?;
    let val: Value = serde_json::from_str(payload).map_err(|e| e.to_string())?;
    val.as_object()
        .cloned()
        .ok_or_else(|| "Invalid Orca settings JSON".to_string())
}

/// Agents whose executable can move when their own app updates.
fn detected_clis() -> [(&'static str, Option<PathBuf>); 3] {
    [
        ("opencode2", paths::detect_opencode_cli()),
        ("claude", paths::detect_claude_cli()),
        ("antigravity", paths::detect_antigravity_cli()),
    ]
}

/// Whether Orca should be pointed at `detected`. A path the user picked elsewhere is left alone as
/// long as it exists; a deleted one, or an older version in Claude's own folder, is replaced.
fn needs_new_path(configured: &str, detected: &Path, configured_exists: bool, on_path: bool) -> bool {
    if configured.is_empty() {
        return !on_path;
    }
    if !configured_exists {
        return true;
    }
    match (paths::claude_code_version(Path::new(configured)), paths::claude_code_version(detected)) {
        (Some(old), Some(new)) => new > old,
        _ => false,
    }
}

fn stale_paths(overrides: &Map<String, Value>) -> Vec<(&'static str, String)> {
    detected_clis()
        .into_iter()
        .filter_map(|(agent, detected)| {
            let detected = detected?;
            let configured = overrides.get(agent).and_then(|v| v.as_str()).unwrap_or("");
            let on_path = match agent {
                "opencode2" => paths::find_on_path("opencode.exe"),
                "claude" => paths::find_on_path("claude.exe"),
                _ => paths::find_on_path("agy.exe"),
            }
            .is_some();
            needs_new_path(configured, &detected, Path::new(configured).is_file(), on_path)
                .then(|| (agent, detected.to_string_lossy().to_string()))
        })
        .collect()
}

/// Repoints Orca at agents that moved, while it keeps running. Returns the agents that changed.
pub fn heal_agent_paths_live() -> Result<Vec<String>, String> {
    let res = orca_rpc::runtime_rpc("settings.getAgentLaunch", Value::Null, 5_000)?;
    let overrides = res
        .pointer("/settings/agentCmdOverrides")
        .and_then(|v| v.as_object())
        .cloned()
        .unwrap_or_default();
    let mut fixed = Vec::new();
    for (agent, path) in stale_paths(&overrides) {
        orca_rpc::set_agent_command(agent, &path)?;
        orca_rpc::cache_invalidate_prefix(&format!("models:{agent}"));
        fixed.push(agent.to_string());
    }
    if !fixed.is_empty() {
        cache_invalidate("orca:installed");
        cache_invalidate("orca:accounts");
    }
    Ok(fixed)
}

/// Same repair straight in Orca's saved settings. Only safe while Orca is closed.
fn heal_agent_paths_offline() -> Result<Vec<String>, String> {
    let overrides = read_orca_settings()?
        .get("agentCmdOverrides")
        .and_then(|v| v.as_object())
        .cloned()
        .unwrap_or_default();
    if stale_paths(&overrides).is_empty() {
        return Ok(Vec::new());
    }
    write_orca_settings(true, false)
}

/// Size and time of the agents' executables. When one changes, its model list is read again.
fn cli_fingerprint(path: &Path) -> Option<(u64, SystemTime)> {
    let meta = path.metadata().ok()?;
    Some((meta.len(), meta.modified().ok()?))
}

/// Keeps agents working across their own updates, for as long as the app is open.
pub fn spawn_agent_update_watcher(app: AppHandle) {
    std::thread::spawn(move || {
        let mut known: HashMap<&'static str, (PathBuf, Option<(u64, SystemTime)>)> = HashMap::new();
        loop {
            let mut updated: Vec<String> = Vec::new();
            for (agent, detected) in detected_clis() {
                let Some(path) = detected else { continue };
                let now = (path.clone(), cli_fingerprint(&path));
                if known.insert(agent, now.clone()).map_or(false, |before| before != now) {
                    orca_rpc::cache_invalidate_prefix(&format!("models:{agent}"));
                    updated.push(agent.to_string());
                }
            }
            if paths::orca_runtime_json().is_file() {
                updated.extend(heal_agent_paths_live().unwrap_or_default());
            }
            if !updated.is_empty() {
                updated.sort();
                updated.dedup();
                let _ = app.emit("agents-updated", json!({ "agents": updated }));
            }
            std::thread::sleep(Duration::from_secs(45));
        }
    });
}

pub fn check_agent_paths() -> Value {
    let settings = match read_orca_settings() {
        Ok(s) => s,
        Err(e) => return json!({ "ok": false, "staleCount": 0, "items": [], "error": e }),
    };
    let overrides = settings
        .get("agentCmdOverrides")
        .and_then(|v| v.as_object())
        .cloned()
        .unwrap_or_default();
    let stale = stale_paths(&overrides);
    let items: Vec<Value> = detected_clis()
        .into_iter()
        .map(|(agent, detected)| {
            let configured = overrides.get(agent).and_then(|v| v.as_str()).unwrap_or("");
            json!({
                "agent": agent,
                "configured": configured,
                "configuredOk": Path::new(configured).is_file(),
                "detected": detected.map(|p| p.to_string_lossy().to_string()).unwrap_or_default(),
                "needsFix": stale.iter().any(|(a, _)| *a == agent),
            })
        })
        .collect();
    let flag = |key: &str| settings.get(key).and_then(|v| v.as_bool());
    json!({
        "ok": true,
        "staleCount": stale.len(),
        "items": items,
        "lowRamApplied": flag("pluginSystemEnabled") == Some(false)
            && flag("agentBrowserUseEnabled") == Some(false)
            && flag("experimentalAgentHibernation") == Some(true),
        "permissionDefault": settings.get("agentPermissionDefault").and_then(|v| v.as_str()).unwrap_or("default"),
        "autoContinue": flag("nativeChatAutoContinueAfterUsageLimit").unwrap_or(false),
        "keepAwake": flag("keepComputerAwakeWhileAgentsRun").unwrap_or(false),
    })
}

/// Repairs agent paths and/or applies the low-memory profile. Paths alone never interrupt running
/// agents; the memory profile needs Orca closed for a moment, and it is always started again.
pub fn patch_orca_settings(repair_paths: bool, apply_low_ram: bool) -> Result<Value, String> {
    let status = get_status(true);
    let was_running = status.get("running").and_then(|v| v.as_bool()).unwrap_or(false);

    let (fixed, restarted) = if was_running && !apply_low_ram {
        (heal_agent_paths_live()?, false)
    } else {
        if was_running {
            let _ = stop_orca();
        }
        let written = write_orca_settings(repair_paths, apply_low_ram);
        if was_running {
            let mode = status.get("mode").and_then(|v| v.as_str()).unwrap_or("headless");
            start_orca(mode)?;
        }
        (written?, was_running)
    };
    forget_cached_state();
    Ok(json!({
        "ok": true,
        "fixedAgents": fixed,
        "lowRamApplied": apply_low_ram,
        "restarted": restarted,
    }))
}

const KEEP_BACKUPS: usize = 10;

fn backup_orca_db(db_path: &Path) -> Result<(), String> {
    let dir = paths::app_data_dir().join("backups");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    std::fs::copy(db_path, dir.join(format!("profile-state-{stamp}.db"))).map_err(|e| e.to_string())?;
    let mut old: Vec<PathBuf> = std::fs::read_dir(&dir)
        .map_err(|e| e.to_string())?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            name.starts_with("profile-state-") && name.ends_with(".db")
        })
        .collect();
    old.sort();
    let extra = old.len().saturating_sub(KEEP_BACKUPS);
    for p in old.into_iter().take(extra) {
        let _ = std::fs::remove_file(p);
    }
    Ok(())
}

/// Edits Orca's settings row in `profile-state.db`, after a backup and with the matching SHA-256
/// `content_hash`. Orca must be closed.
fn write_orca_settings(repair_paths: bool, apply_low_ram: bool) -> Result<Vec<String>, String> {
    let db_path = paths::orca_profile_db();
    if !db_path.is_file() {
        return Err("Orca profile database not found".to_string());
    }
    backup_orca_db(&db_path)?;

    let con = SqliteConn::open_readwrite(&db_path)?;
    let rows = con.query(
        "select payload, revision from profile_state_documents where domain = 'settings'",
        &[],
    )?;
    let row = rows.first().ok_or_else(|| "Orca settings row missing".to_string())?;
    let revision = row.get(1).and_then(|v| v.as_i64()).unwrap_or(1);
    let mut settings: Map<String, Value> = row
        .first()
        .and_then(|v| v.as_str())
        .and_then(|s| serde_json::from_str::<Value>(s).ok())
        .and_then(|v| v.as_object().cloned())
        .ok_or_else(|| "Invalid Orca settings JSON".to_string())?;

    let mut fixed = Vec::new();
    if repair_paths {
        let mut overrides = settings
            .get("agentCmdOverrides")
            .and_then(|v| v.as_object())
            .cloned()
            .unwrap_or_default();
        for (agent, path) in stale_paths(&overrides) {
            overrides.insert(agent.to_string(), json!(path));
            fixed.push(agent.to_string());
        }
        settings.insert("agentCmdOverrides".to_string(), Value::Object(overrides));
    }
    if apply_low_ram {
        let trim_pairs: [(&str, Value); 14] = [
            ("pluginSystemEnabled", json!(false)),
            ("agentBrowserUseEnabled", json!(false)),
            ("browserExtensionsEnabled", json!(false)),
            ("browserClientHostedRemoteEnabled", json!(false)),
            ("mobileEmulatorEnabled", json!(false)),
            ("artifactsEnabled", json!(false)),
            ("artifactSharingEnabled", json!(false)),
            ("richMarkdownSpellcheckEnabled", json!(false)),
            ("nativeChatLinkPreviews", json!(false)),
            ("reduceVisualEffects", json!(true)),
            ("experimentalAgentHibernation", json!(true)),
            ("agentHibernationIdleMs", json!(600_000)),
            ("nativeChatIdleStopMinutes", json!(10)),
            ("terminalScrollbackRows", json!(1000)),
        ];
        for (k, v) in trim_pairs {
            settings.insert(k.to_string(), v);
        }
    }

    let payload = serde_json::to_string(&Value::Object(settings)).map_err(|e| e.to_string())?;
    let hash = hex::encode(Sha256::digest(payload.as_bytes()));
    con.execute(
        "update profile_state_documents set payload = ?, content_hash = ?, revision = ?, updated_at = ? where domain = 'settings'",
        &[
            SqlParam::Text(&payload),
            SqlParam::Text(&hash),
            SqlParam::Int(revision + 1),
            SqlParam::Int(orca_rpc::now_ms()),
        ],
    )?;
    Ok(fixed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agent_paths_follow_updates_but_respect_a_custom_choice() {
        let base = r"C:\U\AppData\Local\Claude-Data\claude_x\claude-code";
        let old = format!(r"{base}\2.1.99\claude.exe");
        let new = PathBuf::from(format!(r"{base}\2.1.354\3c0bcad9fa80\claude.exe"));
        assert!(needs_new_path(&old, &new, false, true), "the old version was deleted");
        assert!(needs_new_path(&old, &new, true, true), "the old version is still there");
        assert!(!needs_new_path(&new.to_string_lossy(), &new, true, true));
        assert!(!needs_new_path(&new.to_string_lossy(), Path::new(&old), true, true), "never go back");
        assert!(!needs_new_path(r"D:\tools\claude.exe", &new, true, true));
        assert!(needs_new_path(r"D:\tools\claude.exe", &new, false, true));
        assert!(!needs_new_path("", &new, false, true));
        assert!(needs_new_path("", &new, false, false));
    }
}
