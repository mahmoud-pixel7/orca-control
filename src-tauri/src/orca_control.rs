use crate::orca_rpc::{self, cache_get_or_load, cache_invalidate, CREATE_NO_WINDOW};
use crate::limits::agent_display_name;
use crate::paths;
use crate::processes;
use crate::sqlite_win::{SqlParam, SqliteConn};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime};
use parking_lot::Mutex;
use tauri::{AppHandle, Emitter};

const DETACHED_PROCESS: u32 = 0x0000_0008;
const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;

/// One start or stop at a time
static ENGINE: Mutex<()> = Mutex::new(());
/// Orca is on its way up; the page shows that instead of "off"
static STARTING: AtomicBool = AtomicBool::new(false);
/// The full Orca window was opened from here, so it is closed from here too
static OPENED_DESKTOP: AtomicBool = AtomicBool::new(false);

/// `(memory in MB, number of processes)` of Orca itself, without the agents it runs.
fn measure_orca() -> (f64, u32) {
    let v = cache_get_or_load("orca:proc_mem", Duration::from_secs(10), false, || {
        let list = processes::orca_processes();
        json!({ "ram": processes::memory_mb(&list), "count": list.len() })
    });
    (v["ram"].as_f64().unwrap_or(0.0), v["count"].as_u64().unwrap_or(0) as u32)
}

/// Process ID Orca wrote down for its server.
fn runtime_pid() -> Option<u32> {
    let raw = std::fs::read(paths::orca_runtime_json()).ok()?;
    let v: Value = serde_json::from_slice(&raw).ok()?;
    v.get("pid")?.as_u64().map(|p| p as u32)
}

pub fn load_status() -> Value {
    let (ram_mb, count) = measure_orca();
    let mut out = json!({
        "running": false,
        "reachable": false,
        "starting": STARTING.load(Ordering::Relaxed),
        "mode": "stopped",
        "ramMb": ram_mb,
        "processCount": count,
        "state": "not_running",
        "version": Value::Null,
        "pid": Value::Null,
        "runtimeId": Value::Null,
        "installed": paths::orca_cli().is_file(),
        "error": Value::Null,
    });
    match orca_rpc::runtime_rpc("status.get", json!({}), 5_000) {
        Ok(res) => {
            // The background server has no window to offer; the full app does
            let headless = res.get("desktopWindowStatus").and_then(|v| v.as_str()) == Some("blocked");
            out["running"] = json!(true);
            out["reachable"] = json!(true);
            out["mode"] = json!(if headless { "headless" } else { "desktop" });
            out["state"] = json!("ready");
            out["version"] = res.get("appVersion").cloned().unwrap_or(Value::Null);
            out["runtimeId"] = res.get("runtimeId").cloned().unwrap_or(Value::Null);
            out["pid"] = json!(runtime_pid());
        }
        Err(err) => out["error"] = json!(err),
    }
    out
}

pub fn get_status(force: bool) -> Value {
    cache_get_or_load("orca:status", Duration::from_secs(4), force, load_status)
}

const CLAUDE_REFRESH_AUTO_COOLDOWN: Duration = Duration::from_secs(10 * 60);
const CLAUDE_REFRESH_MANUAL_COOLDOWN: Duration = Duration::from_secs(15);
const CLAUDE_DOCTOR_TIMEOUT: Duration = Duration::from_secs(10);

struct ClaudeRefreshGate {
    in_flight: bool,
    last_attempt: Option<Instant>,
}

static CLAUDE_REFRESH_GATE: OnceLock<Mutex<ClaudeRefreshGate>> = OnceLock::new();

struct ClaudeRefreshGuard;

impl Drop for ClaudeRefreshGuard {
    fn drop(&mut self) {
        if let Some(gate) = CLAUDE_REFRESH_GATE.get() {
            gate.lock().in_flight = false;
        }
    }
}

fn begin_claude_refresh(force: bool) -> Option<ClaudeRefreshGuard> {
    let gate = CLAUDE_REFRESH_GATE.get_or_init(|| {
        Mutex::new(ClaudeRefreshGate {
            in_flight: false,
            last_attempt: None,
        })
    });
    let mut state = gate.lock();
    if state.in_flight {
        return None;
    }
    let cooldown = if force {
        CLAUDE_REFRESH_MANUAL_COOLDOWN
    } else {
        CLAUDE_REFRESH_AUTO_COOLDOWN
    };
    if state.last_attempt.is_some_and(|at| at.elapsed() < cooldown) {
        return None;
    }
    state.in_flight = true;
    state.last_attempt = Some(Instant::now());
    Some(ClaudeRefreshGuard)
}

/// True when Orca skipped Claude usage because the host's default Claude Code login token expired.
fn claude_has_stale_system_token(data: &Value) -> bool {
    let uses_managed = data
        .pointer("/claude/activeAccountId")
        .and_then(|v| v.as_str())
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
    if uses_managed {
        return false;
    }
    let Some(rl) = data.pointer("/rateLimits/claude") else {
        return false;
    };
    if rl.get("status").and_then(|v| v.as_str()) == Some("ok") {
        return false;
    }
    let Some(meta) = rl.get("usageMetadata") else {
        return false;
    };
    if meta.get("failureKind").and_then(|v| v.as_str()) != Some("stale-token") {
        return false;
    }
    let provenance_ok = meta
        .get("authProvenance")
        .and_then(|v| v.as_str())
        .map_or(true, |p| p == "system");
    let runtime_ok = meta
        .pointer("/attemptedAccount/runtime")
        .and_then(|v| v.as_str())
        .map_or(true, |r| r == "host");
    provenance_ok && runtime_ok
}

fn claude_credentials_fresh(path: &Path, now_ms: i64) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if meta.len() == 0 || meta.len() > 1024 * 1024 {
        return false;
    }
    let Ok(text) = std::fs::read_to_string(path) else {
        return false;
    };
    let Ok(val) = serde_json::from_str::<Value>(&text) else {
        return false;
    };
    val.pointer("/claudeAiOauth/expiresAt")
        .and_then(|v| v.as_i64())
        .is_some_and(|exp| exp > now_ms + 60_000)
}

/// Runs `claude doctor` silently so Claude Code refreshes its own OAuth credentials file cleanly
/// without sending any prompt or consuming usage quota.
fn run_claude_doctor() -> bool {
    if cfg!(test) {
        return false;
    }
    let Some(exe) = paths::detect_claude_cli() else {
        return false;
    };
    let Ok(mut child) = Command::new(&exe)
        .arg("doctor")
        .current_dir(std::env::temp_dir())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
    else {
        return false;
    };
    let deadline = Instant::now() + CLAUDE_DOCTOR_TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return false;
                }
                std::thread::sleep(Duration::from_millis(40));
            }
            Err(_) => return false,
        }
    }
}

fn ensure_fresh_claude_credentials() -> bool {
    let cred_path = paths::claude_credentials_file();
    if claude_credentials_fresh(&cred_path, orca_rpc::now_ms()) {
        return true;
    }
    let _ = run_claude_doctor();
    claude_credentials_fresh(&cred_path, orca_rpc::now_ms())
}

fn spawn_claude_login_refresh() {
    let Some(guard) = begin_claude_refresh(false) else {
        return;
    };
    std::thread::spawn(move || {
        let _guard = guard;
        if ensure_fresh_claude_credentials() {
            let _ = orca_rpc::runtime_rpc(
                "accounts.list",
                json!({ "refreshUsage": true, "refreshStaleUsage": true }),
                14_000,
            );
            cache_invalidate("orca:accounts");
        }
    });
}

pub fn load_accounts(refresh_usage: bool) -> Value {
    // Same request `orca account list` makes, without starting the command line for it
    let direct = orca_rpc::runtime_rpc(
        "accounts.list",
        json!({ "refreshUsage": refresh_usage, "refreshStaleUsage": true }),
        14_000,
    );
    match direct {
        Ok(mut data) => {
            if !cfg!(test) && claude_has_stale_system_token(&data) {
                if refresh_usage {
                    if let Some(_guard) = begin_claude_refresh(true) {
                        if ensure_fresh_claude_credentials() {
                            if let Ok(fresh) = orca_rpc::runtime_rpc(
                                "accounts.list",
                                json!({ "refreshUsage": true, "refreshStaleUsage": true }),
                                14_000,
                            ) {
                                data = fresh;
                            }
                        }
                    }
                } else {
                    spawn_claude_login_refresh();
                }
            }
            return json!({ "ok": true, "data": data, "error": Value::Null });
        }
        Err(err) if err == "ORCA_NOT_RUNNING" => return json!({ "ok": false, "data": {}, "error": err }),
        Err(_) => {}
    }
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
    cache_get_or_load("orca:accounts", Duration::from_secs(12), force, || {
        load_accounts(force)
    })
}

/// The agents Orca found and the user did not switch off, in Orca's own order.
fn enabled_agents(res: &Value) -> Vec<Value> {
    let off: Vec<&str> = res
        .pointer("/settings/disabledTuiAgents")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|v| v.as_str()).collect())
        .unwrap_or_default();
    let default = res.pointer("/settings/defaultTuiAgent").and_then(|v| v.as_str());
    res.get("agents")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str())
        .filter(|id| !off.contains(id))
        .map(|id| json!({ "id": id, "name": agent_display_name(id), "default": default == Some(id) }))
        .collect()
}

pub fn load_installed_agents() -> Value {
    match orca_rpc::runtime_rpc("preflight.installedAgents", json!({}), 10_000) {
        Ok(res) => {
            let rows = enabled_agents(&res);
            if !rows.is_empty() {
                return json!({ "ok": true, "agents": rows, "error": Value::Null });
            }
        }
        Err(err) if err == "ORCA_NOT_RUNNING" => return json!({ "ok": false, "agents": [], "error": err }),
        Err(_) => {}
    }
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

pub fn is_starting() -> bool {
    STARTING.load(Ordering::Relaxed)
}

pub fn stop_orca() -> Result<Value, String> {
    let _one = ENGINE.lock();
    stop_locked();
    Ok(json!({ "ok": true, "stopped": true }))
}

fn stop_locked() {
    let running = processes::orca_processes();
    // The background server finishes cleanly when asked; the full app has no such request
    if let Some(server) = runtime_pid().filter(|pid| running.iter().any(|p| p.pid == *pid)) {
        if processes::press_ctrl_c(server) {
            processes::wait_exit(server, Duration::from_secs(5));
        }
    }
    for _ in 0..3 {
        let left: Vec<u32> = processes::orca_processes().iter().map(|p| p.pid).collect();
        if left.is_empty() {
            break;
        }
        processes::kill_trees(&left);
        std::thread::sleep(Duration::from_millis(200));
    }
    OPENED_DESKTOP.store(false, Ordering::Relaxed);
    forget_cached_state();
}

/// Starts Orca in either `"headless"` (`orca serve`, without its window and hidden browser) or
/// `"desktop"` (`Orca.exe`) mode. Safely switches modes if already running in the other mode.
pub fn start_orca(mode: &str) -> Result<Value, String> {
    let _one = ENGINE.lock();
    let target_mode = if mode == "desktop" { "desktop" } else { "headless" };
    let current = get_status(true);
    if current["running"] == json!(true) {
        if current["mode"] == json!(target_mode) {
            return Ok(json!({ "ok": true, "already": true, "mode": target_mode }));
        }
        stop_locked();
    }
    STARTING.store(true, Ordering::Relaxed);
    let started = launch(target_mode);
    let started = started.and_then(|()| wait_until_up());
    STARTING.store(false, Ordering::Relaxed);
    forget_cached_state();
    started?;
    if target_mode == "headless" {
        std::thread::spawn(|| {
            // The browser comes up on its own a moment after the server
            for _ in 0..40 {
                drop_hidden_browser();
                std::thread::sleep(Duration::from_secs(1));
            }
        });
    }
    Ok(json!({ "ok": true, "started": true, "mode": target_mode }))
}

/// Waits for Orca to answer. An Orca that gave up on its own is a failure; one that is only slow is not.
fn wait_until_up() -> Result<(), String> {
    let end = Instant::now() + Duration::from_secs(25);
    while Instant::now() < end && orca_rpc::runtime_rpc("status.get", json!({}), 2_000).is_err() {
        if processes::orca_processes().is_empty() {
            return Err("ORCA_START_FAILED".to_string());
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    Ok(())
}

fn launch(mode: &str) -> Result<(), String> {
    // Agents updated while Orca was closed are pointed at their new location first
    let _ = prepare_settings_offline(mode == "headless");

    if mode == "headless" {
        let cli = paths::orca_cli();
        if !cli.is_file() {
            return Err("ORCA_NOT_INSTALLED".to_string());
        }
        // Its own hidden console, so it can be asked to finish with Ctrl+C
        Command::new(&cli)
            .args(["serve", "--no-pairing", "--bind", "127.0.0.1"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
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
        OPENED_DESKTOP.store(true, Ordering::Relaxed);
    }
    Ok(())
}

fn drop_hidden_browser() {
    let found = processes::hidden_browser();
    if !found.is_empty() {
        processes::kill_trees(&found);
        cache_invalidate("orca:proc_mem");
        cache_invalidate("orca:status");
    }
}

/// Opens Orca in the background together with Orca Control.
pub fn start_with_app(app: AppHandle) {
    if !paths::orca_cli().is_file() {
        return;
    }
    STARTING.store(true, Ordering::Relaxed);
    std::thread::spawn(move || {
        // An Orca that is already open, window or not, is used as it is
        let open = get_status(true)["running"] == json!(true);
        let result = if open { Ok(Value::Null) } else { start_orca("headless") };
        STARTING.store(false, Ordering::Relaxed);
        cache_invalidate("orca:status");
        let _ = app.emit("orca-changed", json!({ "ok": result.is_ok(), "error": result.err() }));
    });
}

/// Closes Orca together with Orca Control. A full Orca window the user opened on their own stays.
pub fn stop_with_app() {
    let status = get_status(true);
    let someone_elses = status["mode"] == json!("desktop") && !OPENED_DESKTOP.load(Ordering::Relaxed);
    if !someone_elses {
        let _ = stop_orca();
    }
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

/// Repairs paths and turns off what Orca Control never uses, straight in Orca's saved settings.
/// Writes only when something differs, and only while Orca is closed.
fn prepare_settings_offline(low_ram: bool) -> Result<Vec<String>, String> {
    if !processes::orca_processes().is_empty() {
        return Ok(Vec::new());
    }
    repair_profile_revision()?;
    let settings = read_orca_settings()?;
    let overrides = settings
        .get("agentCmdOverrides")
        .and_then(|v| v.as_object())
        .cloned()
        .unwrap_or_default();
    let trim = low_ram && !is_trimmed(&settings);
    if stale_paths(&overrides).is_empty() && !trim {
        return Ok(Vec::new());
    }
    write_orca_settings(true, trim)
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
                drop_hidden_browser();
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
        "lowRamApplied": is_trimmed(&settings),
        "permissionDefault": settings.get("agentPermissionDefault").and_then(|v| v.as_str()).unwrap_or("default"),
        "autoContinue": flag("nativeChatAutoContinueAfterUsageLimit").unwrap_or(false),
        "keepAwake": flag("keepComputerAwakeWhileAgentsRun").unwrap_or(false),
    })
}

/// Orca features that cost memory or processor time and that Orca Control never uses. An agent that
/// has been quiet for three minutes is closed; its chat picks up where it was on the next message.
fn low_ram_settings() -> [(&'static str, Value); 15] {
    [
        // Work cut off by closing waits for the user, instead of using up limits on its own next time
        ("nativeChatResumeWorkOnRestart", json!(false)),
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
        ("nativeChatIdleStopMinutes", json!(3)),
        ("terminalScrollbackRows", json!(1000)),
    ]
}

fn is_trimmed(settings: &Map<String, Value>) -> bool {
    low_ram_settings().iter().all(|(k, v)| settings.get(*k) == Some(v))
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
        "select payload from profile_state_documents where domain = 'settings'",
        &[],
    )?;
    let row = rows.first().ok_or_else(|| "Orca settings row missing".to_string())?;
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
        for (k, v) in low_ram_settings() {
            settings.insert(k.to_string(), v);
        }
    }

    let payload = serde_json::to_string(&Value::Object(settings)).map_err(|e| e.to_string())?;
    save_settings(&con, &payload)?;
    Ok(fixed)
}

/// (the profile's revision, the highest revision among its documents)
fn profile_revisions(con: &SqliteConn) -> Result<(i64, i64), String> {
    let meta = con.query("select value from profile_state_meta where key = 'revision'", &[])?;
    let docs = con.query("select max(revision) from profile_state_documents", &[])?;
    let profile = meta.first().and_then(|r| r.first()).and_then(|v| v.as_str()).and_then(|s| s.parse().ok());
    let highest = docs.first().and_then(|r| r.first()).and_then(|v| v.as_i64());
    Ok((profile.unwrap_or(0), highest.unwrap_or(0)))
}

fn set_profile_revision(con: &SqliteConn, revision: i64) -> Result<(), String> {
    con.execute(
        "insert or replace into profile_state_meta (key, value) values ('revision', ?)",
        &[SqlParam::Text(&revision.to_string())],
    )
}

/// Orca refuses to open a profile holding a document newer than the profile itself, so both move
/// together or not at all.
fn save_settings(con: &SqliteConn, payload: &str) -> Result<(), String> {
    let hash = hex::encode(Sha256::digest(payload.as_bytes()));
    con.execute("begin immediate", &[])?;
    let saved = profile_revisions(con).and_then(|(profile, highest)| {
        let next = profile.max(highest) + 1;
        con.execute(
            "update profile_state_documents set payload = ?, content_hash = ?, revision = ?, updated_at = ? where domain = 'settings'",
            &[
                SqlParam::Text(payload),
                SqlParam::Text(&hash),
                SqlParam::Int(next),
                SqlParam::Int(orca_rpc::now_ms()),
            ],
        )?;
        set_profile_revision(con, next)
    });
    let end = if saved.is_ok() { "commit" } else { "rollback" };
    saved.and(con.execute(end, &[]))
}

/// Earlier versions of Orca Control could leave the settings one step ahead of the profile, and Orca
/// then would not start at all.
fn repair_profile_revision() -> Result<(), String> {
    let db_path = paths::orca_profile_db();
    let (profile, highest) = profile_revisions(&SqliteConn::open_readonly(&db_path)?)?;
    if highest <= profile {
        return Ok(());
    }
    backup_orca_db(&db_path)?;
    set_profile_revision(&SqliteConn::open_readwrite(&db_path)?, highest)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Orca answers "document revision 102 exceeds profile revision 101" and does not start otherwise.
    #[test]
    fn saved_settings_never_get_ahead_of_the_profile() {
        let path = std::env::temp_dir().join(format!("orca-control-revision-{}.db", std::process::id()));
        std::fs::write(&path, b"").unwrap();
        let con = SqliteConn::open_readwrite(&path).unwrap();
        for sql in [
            "create table profile_state_meta (key text primary key, value text)",
            "create table profile_state_documents (domain text primary key, payload text, revision integer, updated_at integer, content_hash text)",
            "insert into profile_state_meta values ('revision', '101')",
            "insert into profile_state_documents values ('settings', '{}', 101, 0, ''), ('ui', '{}', 40, 0, '')",
        ] {
            con.execute(sql, &[]).unwrap();
        }
        save_settings(&con, r#"{"a":1}"#).unwrap();
        assert_eq!(profile_revisions(&con).unwrap(), (102, 102));
        set_profile_revision(&con, 90).unwrap();
        save_settings(&con, "{}").unwrap();
        assert_eq!(profile_revisions(&con).unwrap(), (103, 103), "a profile left behind catches up");
        drop(con);
        let _ = std::fs::remove_file(&path);
    }

    /// Shape taken from a live answer.
    #[test]
    fn switched_off_agents_are_left_out() {
        let rows = enabled_agents(&json!({
            "agents": ["openclaude", "codex", "claude", "grok"],
            "settings": { "disabledTuiAgents": ["grok", "openclaude"], "defaultTuiAgent": "codex" }
        }));
        assert_eq!(rows.iter().map(|r| r["id"].as_str().unwrap()).collect::<Vec<_>>(), ["codex", "claude"]);
        assert_eq!((&rows[0]["default"], &rows[1]["default"]), (&json!(true), &json!(false)));
        assert_eq!(enabled_agents(&json!({ "agents": ["codex"], "settings": null })).len(), 1);
    }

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

    #[test]
    fn stale_claude_system_token_detection_and_cred_freshness() {
        let stale = json!({
            "claude": { "activeAccountId": null },
            "rateLimits": {
                "claude": {
                    "status": "error",
                    "usageMetadata": {
                        "failureKind": "stale-token",
                        "authProvenance": "system",
                        "attemptedAccount": { "runtime": "host" }
                    }
                }
            }
        });
        assert!(claude_has_stale_system_token(&stale));

        let managed = json!({
            "claude": { "activeAccountId": "acct-1" },
            "rateLimits": stale["rateLimits"]
        });
        assert!(!claude_has_stale_system_token(&managed));

        let wsl = json!({
            "claude": { "activeAccountId": null },
            "rateLimits": {
                "claude": {
                    "status": "error",
                    "usageMetadata": {
                        "failureKind": "stale-token",
                        "authProvenance": "system",
                        "attemptedAccount": { "runtime": "wsl" }
                    }
                }
            }
        });
        assert!(!claude_has_stale_system_token(&wsl));

        let missing = json!({
            "claude": { "activeAccountId": null },
            "rateLimits": {
                "claude": {
                    "status": "error",
                    "usageMetadata": { "failureKind": "missing-credentials" }
                }
            }
        });
        assert!(!claude_has_stale_system_token(&missing));

        let path = std::env::temp_dir().join(format!("orca-claude-cred-test-{}.json", std::process::id()));
        let now: i64 = 1_800_000_000_000;
        std::fs::write(&path, json!({ "claudeAiOauth": { "expiresAt": now + 120_000 } }).to_string()).unwrap();
        assert!(claude_credentials_fresh(&path, now));
        std::fs::write(&path, json!({ "claudeAiOauth": { "expiresAt": now + 30_000 } }).to_string()).unwrap();
        assert!(!claude_credentials_fresh(&path, now));
        let _ = std::fs::remove_file(&path);
    }
}
