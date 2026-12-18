use crate::orca_rpc::{self, cache_get_or_load, cache_invalidate, CREATE_NO_WINDOW};
use crate::paths;
use crate::sqlite_win::{SqlParam, SqliteConn};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::time::Duration;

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
    cache_invalidate("orca:status");
    cache_invalidate("orca:proc_mem");
    cache_invalidate("orca:accounts");
    cache_invalidate("orca:installed");
    orca_rpc::cache_invalidate_prefix("models:");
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

    cache_invalidate("orca:status");
    cache_invalidate("orca:proc_mem");
    cache_invalidate("orca:accounts");
    cache_invalidate("orca:installed");
    orca_rpc::cache_invalidate_prefix("models:");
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

    let probes: [(&str, Option<std::path::PathBuf>); 3] = [
        ("opencode2", paths::detect_opencode_cli()),
        ("claude", paths::detect_claude_cli()),
        ("antigravity", paths::detect_antigravity_cli()),
    ];

    let mut items = Vec::new();
    let mut stale_count = 0usize;
    for (agent_id, detected) in probes {
        let configured = overrides
            .get(agent_id)
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let configured_exists = !configured.is_empty() && std::path::Path::new(&configured).is_file();
        let detected_str = detected
            .as_ref()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();
        let needs_fix = if !configured.is_empty() && !configured_exists && !detected_str.is_empty() {
            true
        } else if configured.is_empty() && !detected_str.is_empty() && agent_id != "codex" {
            // If binary isn't on PATH, registering it ensures Orca discovers it reliably
            let on_path = match agent_id {
                "opencode2" => paths::find_on_path("opencode.exe").is_some(),
                "claude" => paths::find_on_path("claude.exe").is_some(),
                "antigravity" => paths::find_on_path("agy.exe").is_some(),
                _ => true,
            };
            !on_path
        } else {
            false
        };
        if needs_fix {
            stale_count += 1;
        }
        items.push(json!({
            "agent": agent_id,
            "configured": configured,
            "configuredOk": configured_exists,
            "detected": detected_str,
            "needsFix": needs_fix,
        }));
    }

    let low_ram_applied = settings
        .get("pluginSystemEnabled")
        .and_then(|v| v.as_bool())
        == Some(false)
        && settings
            .get("agentBrowserUseEnabled")
            .and_then(|v| v.as_bool())
            == Some(false)
        && settings
            .get("experimentalAgentHibernation")
            .and_then(|v| v.as_bool())
            == Some(true);

    json!({
        "ok": true,
        "staleCount": stale_count,
        "items": items,
        "lowRamApplied": low_ram_applied,
        "permissionDefault": settings.get("agentPermissionDefault").and_then(|v| v.as_str()).unwrap_or("default"),
        "autoContinue": settings.get("nativeChatAutoContinueAfterUsageLimit").and_then(|v| v.as_bool()).unwrap_or(false),
        "keepAwake": settings.get("keepComputerAwakeWhileAgentsRun").and_then(|v| v.as_bool()).unwrap_or(false),
    })
}

/// Safely patches Orca's `profile-state.db` settings row (with backup + exact SHA-256 `content_hash`).
/// Briefly restarts Orca in its previous mode so changes apply cleanly.
pub fn patch_orca_settings(repair_paths: bool, apply_low_ram: bool) -> Result<Value, String> {
    let status_before = get_status(true);
    let was_running = status_before
        .get("running")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let prev_mode = status_before
        .get("mode")
        .and_then(|v| v.as_str())
        .unwrap_or("headless")
        .to_string();

    if was_running {
        let _ = stop_orca();
    }

    let db_path = paths::orca_profile_db();
    if !db_path.is_file() {
        return Err("Orca profile database not found".to_string());
    }

    // Create timestamped safety backup
    let backup_dir = paths::app_data_dir().join("backups");
    let _ = std::fs::create_dir_all(&backup_dir);
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let _ = std::fs::copy(&db_path, backup_dir.join(format!("profile-state-{stamp}.db")));

    let con = SqliteConn::open_readwrite(&db_path)?;
    let rows = con.query(
        "select payload, revision from profile_state_documents where domain = 'settings'",
        &[],
    )?;
    let row = rows
        .first()
        .ok_or_else(|| "Orca settings row missing".to_string())?;
    let payload_str = row.first().and_then(|v| v.as_str()).unwrap_or("{}");
    let revision = row.get(1).and_then(|v| v.as_i64()).unwrap_or(1);

    let mut settings: Map<String, Value> =
        serde_json::from_str::<Value>(payload_str)
            .ok()
            .and_then(|v| v.as_object().cloned())
            .ok_or_else(|| "Invalid Orca settings JSON".to_string())?;

    let mut fixed_agents = Vec::new();
    if repair_paths {
        let mut overrides = settings
            .get("agentCmdOverrides")
            .and_then(|v| v.as_object())
            .cloned()
            .unwrap_or_default();

        for (agent_id, detected) in [
            ("opencode2", paths::detect_opencode_cli()),
            ("claude", paths::detect_claude_cli()),
            ("antigravity", paths::detect_antigravity_cli()),
        ] {
            if let Some(p) = detected {
                let p_str = p.to_string_lossy().to_string();
                let current = overrides
                    .get(agent_id)
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                if current != p_str {
                    overrides.insert(agent_id.to_string(), json!(p_str));
                    fixed_agents.push(agent_id.to_string());
                }
            }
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

    let next_payload =
        serde_json::to_string(&Value::Object(settings)).map_err(|e| e.to_string())?;
    let mut hasher = Sha256::new();
    hasher.update(next_payload.as_bytes());
    let next_hash = hex::encode(hasher.finalize());
    let now = orca_rpc::now_ms();

    con.execute(
        "update profile_state_documents set payload = ?, content_hash = ?, revision = ?, updated_at = ? where domain = 'settings'",
        &[
            SqlParam::Text(&next_payload),
            SqlParam::Text(&next_hash),
            SqlParam::Int(revision + 1),
            SqlParam::Int(now),
        ],
    )?;
    drop(con);

    if was_running {
        let mode_to_start = if prev_mode == "desktop" {
            "desktop"
        } else {
            "headless"
        };
        let _ = start_orca(mode_to_start);
    }

    cache_invalidate("orca:status");
    cache_invalidate("orca:proc_mem");
    cache_invalidate("orca:accounts");
    cache_invalidate("orca:installed");
    orca_rpc::cache_invalidate_prefix("models:");

    Ok(json!({
        "ok": true,
        "fixedAgents": fixed_agents,
        "lowRamApplied": apply_low_ram,
        "restarted": was_running,
    }))
}
