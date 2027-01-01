//! Direct continuation for conversations started inside the Codex Desktop app.
//!
//! Codex Desktop stores each conversation as a JSONL rollout under `~/.codex/sessions/` and holds
//! an exclusive writer lock (`~/.codex/thread-writer-locks/<thread-id>.lock`) while open.
//! This module reads thread metadata/status directly from the rollout file, safely releases the
//! Desktop lock when no other Codex turn is running, and runs `codex.exe exec resume` directly on
//! the same original thread ID so replies appear seamlessly in both Orca Control and Codex Desktop.

use crate::auto_continue;
use crate::notifications;
use crate::orca_rpc::{now_ms, CREATE_NO_WINDOW};
use crate::paths;
use crate::processes;
use crate::sessions;
use chrono::{Local, TimeZone};
use parking_lot::RwLock;
use regex::Regex;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter};

#[derive(Debug, Clone)]
pub struct CodexTailInfo {
    pub thread_id: String,
    pub cwd: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// `"active"` | `"idle"`
    pub last_lifecycle: String,
    pub found_lifecycle: bool,
    pub is_limit_stop: bool,
    pub limit_resets_at: Option<i64>,
    pub last_error: Option<String>,
    pub turn_sig: String,
    pub last_updated_ms: i64,
    pub current_activity: Option<Value>,
}

#[derive(Debug, Clone)]
pub struct RunSnapshot {
    pub prompt: String,
    pub started_at: i64,
    pub finished_at: Option<i64>,
    /// `"working"` | `"done"` | `"limit"` | `"error"` | `"stopped"`
    pub state: String,
    pub limit_resets_at: Option<i64>,
    pub error_text: Option<String>,
    pub pid: Option<u32>,
    pub was_cancelled: bool,
    pub run_seq: u64,
}

static APP_HANDLE: OnceLock<RwLock<Option<AppHandle>>> = OnceLock::new();
static RUNS: OnceLock<RwLock<HashMap<String, RunSnapshot>>> = OnceLock::new();
static RUN_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn app_slot() -> &'static RwLock<Option<AppHandle>> {
    APP_HANDLE.get_or_init(|| RwLock::new(None))
}

fn runs_store() -> &'static RwLock<HashMap<String, RunSnapshot>> {
    RUNS.get_or_init(|| RwLock::new(HashMap::new()))
}

pub fn set_app_handle(app: AppHandle) {
    *app_slot().write() = Some(app);
}

fn emit_updated(chat_id: &str) {
    if let Some(app) = app_slot().read().clone() {
        let _ = app.emit("codex-direct-updated", json!({ "id": chat_id }));
    }
}

pub fn is_codex_chat_id(id: &str) -> bool {
    id.starts_with("codex:")
}

pub fn working_count() -> usize {
    runs_store()
        .read()
        .values()
        .filter(|r| r.state == "working")
        .count()
}

pub fn get_run_snapshot(chat_id: &str) -> Option<RunSnapshot> {
    runs_store().read().get(chat_id).cloned()
}

pub fn resolve_codex_rollout(raw_id: &str) -> Result<PathBuf, String> {
    let rest = raw_id
        .strip_prefix("codex:")
        .ok_or_else(|| "CODEX_SESSION_INVALID".to_string())?;
    let norm = rest.replace('\\', "/").trim().to_string();
    if norm.is_empty() || norm.starts_with('/') || norm.split('/').any(|p| p == "..") {
        return Err("CODEX_SESSION_INVALID".to_string());
    }
    let base = paths::codex_sessions_dir();
    let mut cand = base.join(&norm);
    if !cand.to_string_lossy().ends_with(".jsonl") {
        cand = PathBuf::from(format!("{}.jsonl", cand.to_string_lossy()));
    }
    let base_res = base
        .canonicalize()
        .map_err(|_| "CODEX_SESSION_INVALID".to_string())?;
    let cand_res = cand
        .canonicalize()
        .map_err(|_| "CODEX_SESSION_INVALID".to_string())?;
    if !cand_res.starts_with(&base_res) || !cand_res.is_file() {
        return Err("CODEX_SESSION_INVALID".to_string());
    }
    Ok(cand_res)
}

fn read_head_lines(path: &Path, max_bytes: usize) -> Vec<String> {
    let Ok(f) = File::open(path) else {
        return Vec::new();
    };
    let mut reader = BufReader::new(f);
    let mut lines = Vec::new();
    let mut read_bytes = 0usize;
    let mut buf = String::new();
    while read_bytes < max_bytes {
        buf.clear();
        match reader.read_line(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                read_bytes += n;
                lines.push(buf.trim_end_matches(&['\r', '\n'][..]).to_string());
            }
            Err(_) => break,
        }
    }
    lines
}

fn read_tail_lines(path: &Path, max_bytes: u64) -> Vec<String> {
    let Ok(mut f) = File::open(path) else {
        return Vec::new();
    };
    let Ok(meta) = f.metadata() else {
        return Vec::new();
    };
    let len = meta.len();
    let start = len.saturating_sub(max_bytes);
    if start > 0 && f.seek(SeekFrom::Start(start)).is_err() {
        return Vec::new();
    }
    let mut bytes = Vec::new();
    if f.read_to_end(&mut bytes).is_err() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&bytes);
    let mut lines: Vec<String> = text.lines().map(|s| s.to_string()).collect();
    if start > 0 && !lines.is_empty() {
        lines.remove(0);
    }
    lines
}

fn file_mtime_ms(path: &Path) -> i64 {
    path.metadata()
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Extracts UUID suffix from `rollout-2026-12-30T23-35-42-<uuid>.jsonl`.
pub fn thread_id_from_filename(path: &Path) -> Option<String> {
    static RE_UUID: OnceLock<Regex> = OnceLock::new();
    let re = RE_UUID.get_or_init(|| {
        Regex::new(r"([0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12})$")
            .unwrap()
    });
    let stem = path.file_stem()?.to_string_lossy();
    re.captures(&stem)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_lowercase())
}

/// Parses `"try again at 4:02 AM"` from a Codex usage-limit error message into a local epoch ms timestamp.
pub fn parse_clock_reset_ms(text: &str, now_local_ms: i64) -> Option<i64> {
    static RE_CLOCK: OnceLock<Regex> = OnceLock::new();
    let re = RE_CLOCK.get_or_init(|| {
        Regex::new(r"(?i)try again[^\r\n]{0,40}?(\d{1,2}):(\d{2})\s*(AM|PM)?").unwrap()
    });
    let caps = re.captures(text)?;
    let mut hour: u32 = caps.get(1)?.as_str().parse().ok()?;
    let min: u32 = caps.get(2)?.as_str().parse().ok()?;
    if min >= 60 || hour > 23 {
        return None;
    }
    if let Some(ap) = caps.get(3).map(|m| m.as_str().to_ascii_uppercase()) {
        if hour == 0 || hour > 12 {
            return None;
        }
        if ap == "PM" && hour < 12 {
            hour += 12;
        } else if ap == "AM" && hour == 12 {
            hour = 0;
        }
    }

    let now_dt = Local.timestamp_millis_opt(now_local_ms).single()?;
    let today = now_dt.date_naive();
    let naive = today.and_hms_opt(hour, min, 0)?;
    let mut target = Local.from_local_datetime(&naive).earliest()?;
    let diff_ms = target.timestamp_millis() - now_local_ms;
    // If the wall-clock time is more than 15 minutes in the past, it refers to tomorrow.
    if diff_ms < -15 * 60_000 {
        let tomorrow = today.succ_opt()?.and_hms_opt(hour, min, 0)?;
        target = Local.from_local_datetime(&tomorrow).earliest()?;
    }
    Some(target.timestamp_millis())
}

fn extract_rate_limit_resets_ms(rate_limits: &Value) -> Option<i64> {
    let mut exhausted: Vec<i64> = Vec::new();
    let mut fallback: Vec<i64> = Vec::new();
    for key in ["primary", "secondary"] {
        let Some(win) = rate_limits.get(key) else {
            continue;
        };
        if win.is_null() {
            continue;
        }
        let used = win.get("used_percent").and_then(|v| v.as_f64()).unwrap_or(0.0);
        let reset_sec = win.get("resets_at").and_then(|v| v.as_i64());
        if let Some(sec) = reset_sec {
            let ms = if sec > 10_000_000_000 { sec } else { sec * 1000 };
            if used >= 98.5 {
                exhausted.push(ms);
            } else {
                fallback.push(ms);
            }
        }
    }
    exhausted.into_iter().max().or_else(|| fallback.into_iter().min())
}

fn short_path_leaf(raw: &str) -> String {
    let trimmed = raw.trim().trim_end_matches(['\\', '/']);
    trimmed
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(trimmed)
        .to_string()
}

fn extract_codex_activity(obj: &Value) -> Option<Value> {
    let t = obj.get("type").and_then(|v| v.as_str()).unwrap_or("");
    let payload = obj.get("payload").unwrap_or(&Value::Null);
    match t {
        "event_msg" => {
            let pt = payload.get("type").and_then(|v| v.as_str()).unwrap_or("");
            if pt == "item_started" || pt == "item_completed" {
                let item = payload.get("item").unwrap_or(&Value::Null);
                let itype = item.get("type").and_then(|v| v.as_str()).unwrap_or("");
                if itype == "CommandExecution" {
                    let cmd_str = item
                        .pointer("/parsed_cmd/0/cmd")
                        .and_then(|v| v.as_str())
                        .or_else(|| {
                            item.get("command")
                                .and_then(|v| v.as_array())
                                .and_then(|a| a.last())
                                .and_then(|v| v.as_str())
                        })
                        .unwrap_or("");
                    let first_line = cmd_str
                        .lines()
                        .map(str::trim)
                        .find(|l| !l.is_empty())
                        .unwrap_or("");
                    return Some(json!({
                        "tool": "exec",
                        "detail": crate::orca_rpc::truncate_clean(first_line, 110),
                    }));
                } else if itype == "FileChange" {
                    let file_name = item
                        .get("changes")
                        .and_then(|c| {
                            if let Some(map) = c.as_object() {
                                map.keys().next().map(|k| short_path_leaf(k))
                            } else if let Some(arr) = c.as_array() {
                                arr.first()
                                    .and_then(|v| v.as_str())
                                    .map(short_path_leaf)
                            } else {
                                None
                            }
                        })
                        .unwrap_or_default();
                    return Some(json!({
                        "tool": "edit",
                        "detail": crate::orca_rpc::truncate_clean(&file_name, 110),
                    }));
                }
            } else if pt == "exec_command_begin" {
                let cmd_str = payload
                    .get("command")
                    .and_then(|v| {
                        v.as_str().map(str::to_string).or_else(|| {
                            v.as_array().map(|a| {
                                a.iter()
                                    .filter_map(|x| x.as_str())
                                    .collect::<Vec<_>>()
                                    .join(" ")
                            })
                        })
                    })
                    .unwrap_or_default();
                return Some(json!({
                    "tool": "exec",
                    "detail": crate::orca_rpc::truncate_clean(cmd_str.trim(), 110),
                }));
            }
            None
        }
        "response_item" => {
            let pt = payload.get("type").and_then(|v| v.as_str()).unwrap_or("");
            if pt == "custom_tool_call" {
                let name = payload.get("name").and_then(|v| v.as_str()).unwrap_or("tool");
                let input = payload.get("input").and_then(|v| v.as_str()).unwrap_or("");
                let detail = input
                    .lines()
                    .map(str::trim)
                    .find(|l| !l.is_empty())
                    .unwrap_or("");
                return Some(json!({
                    "tool": name,
                    "detail": crate::orca_rpc::truncate_clean(detail, 110),
                }));
            } else if pt == "function_call" {
                let name = payload.get("name").and_then(|v| v.as_str()).unwrap_or("tool");
                let raw_args = payload.get("arguments").and_then(|v| v.as_str()).unwrap_or("");
                let parsed = serde_json::from_str::<Value>(raw_args).unwrap_or(Value::Null);
                let detail = ["description", "command", "file_path", "path", "query", "pattern", "url"]
                    .iter()
                    .find_map(|k| parsed.get(*k).and_then(|v| v.as_str()))
                    .map(|s| {
                        if s.contains('\\') || s.contains('/') {
                            short_path_leaf(s)
                        } else {
                            s.to_string()
                        }
                    })
                    .unwrap_or_default();
                return Some(json!({
                    "tool": name,
                    "detail": crate::orca_rpc::truncate_clean(&detail, 110),
                }));
            }
            None
        }
        _ => None,
    }
}

/// Inspects a Codex rollout file (head for session_meta + tail for latest turn_context/events).
pub fn inspect_rollout_path(path: &Path) -> CodexTailInfo {
    let mut thread_id = thread_id_from_filename(path).unwrap_or_default();
    let mut cwd = String::new();
    let mut model: Option<String> = None;
    let mut effort: Option<String> = None;
    let mut last_updated_ms = file_mtime_ms(path);

    // Head: session_meta and initial turn_context
    for line in read_head_lines(path, 256_000) {
        let Ok(obj) = serde_json::from_str::<Value>(line.trim()) else {
            continue;
        };
        let t = obj.get("type").and_then(|v| v.as_str()).unwrap_or("");
        let payload = obj.get("payload").unwrap_or(&Value::Null);
        if t == "session_meta" {
            if let Some(id) = payload
                .get("id")
                .or_else(|| payload.get("session_id"))
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
            {
                thread_id = id.to_string();
            }
            if let Some(c) = payload.get("cwd").and_then(|v| v.as_str()) {
                cwd = c.to_string();
            }
        } else if t == "turn_context" {
            if let Some(c) = payload.get("cwd").and_then(|v| v.as_str()) {
                cwd = c.to_string();
            }
            if let Some(m) = payload.get("model").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
                model = Some(m.to_string());
            }
            if let Some(e) = payload.get("effort").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
                effort = Some(e.to_string());
            }
            if !thread_id.is_empty() && !cwd.is_empty() && model.is_some() {
                break;
            }
        }
    }

    // Tail: latest turn_context, lifecycle, usage-limit error, exact rate_limits reset, and live activity.
    // Long persistent turns can easily span several megabytes, so expand progressively until BOTH
    // the latest lifecycle marker AND the latest turn_context (model/effort) have been found.
    let file_len = path.metadata().map(|m| m.len()).unwrap_or(0);
    let mut last_lifecycle = "idle".to_string();
    let mut found_lifecycle = false;
    let mut is_limit_stop = false;
    let mut last_error: Option<String> = None;
    let mut token_resets_ms: Option<i64> = None;
    let mut last_turn_id = String::new();
    let mut last_complete_ts = String::new();
    let mut saw_tail_context = false;
    let mut current_activity: Option<Value> = None;

    let mut windows: Vec<u64> = vec![600_000];
    if file_len > 600_000 {
        windows.push(4_000_000);
    }
    if file_len > 4_000_000 {
        windows.push(16_000_000);
    }
    if file_len > 16_000_000 {
        windows.push(file_len);
    }

    for &win_bytes in &windows {
        let tail_lines = read_tail_lines(path, win_bytes);
        for line in tail_lines.iter().rev() {
            let trimmed = line.trim();
            if trimmed.len() < 12 || !trimmed.starts_with('{') {
                continue;
            }
            let Ok(obj) = serde_json::from_str::<Value>(trimmed) else {
                continue;
            };
            if let Some(ts) = obj
                .get("timestamp")
                .and_then(|v| v.as_str())
                .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                .map(|d| d.timestamp_millis())
            {
                last_updated_ms = last_updated_ms.max(ts);
            }
            if current_activity.is_none() {
                if let Some(act) = extract_codex_activity(&obj) {
                    current_activity = Some(act);
                }
            }
            let t = obj.get("type").and_then(|v| v.as_str()).unwrap_or("");
            let payload = obj.get("payload").unwrap_or(&Value::Null);

            if t == "turn_context" && !saw_tail_context {
                saw_tail_context = true;
                if let Some(c) = payload.get("cwd").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
                    cwd = c.to_string();
                }
                if let Some(m) = payload.get("model").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
                    model = Some(m.to_string());
                }
                if let Some(e) = payload.get("effort").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
                    effort = Some(e.to_string());
                }
            } else if t == "event_msg" {
                let ptype = payload.get("type").and_then(|v| v.as_str()).unwrap_or("");
                if !found_lifecycle {
                    match ptype {
                        "task_started" => {
                            found_lifecycle = true;
                            last_lifecycle = "active".to_string();
                            if let Some(tid) = payload.get("turn_id").and_then(|v| v.as_str()) {
                                last_turn_id = tid.to_string();
                            }
                        }
                        "task_complete" => {
                            found_lifecycle = true;
                            last_lifecycle = "idle".to_string();
                            if let Some(tid) = payload.get("turn_id").and_then(|v| v.as_str()) {
                                last_turn_id = tid.to_string();
                            }
                            if let Some(ts) = obj.get("timestamp").and_then(|v| v.as_str()) {
                                last_complete_ts = ts.to_string();
                            }
                            if let Some(err) = payload.get("error").filter(|v| !v.is_null()) {
                                let info_code = err
                                    .get("codex_error_info")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("");
                                let msg = err
                                    .get("message")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("")
                                    .to_string();
                                if info_code.eq_ignore_ascii_case("usage_limit_exceeded")
                                    || auto_continue::text_indicates_rate_limit(&msg)
                                {
                                    is_limit_stop = true;
                                }
                                if !msg.is_empty() {
                                    last_error = Some(msg);
                                }
                            }
                        }
                        "turn_aborted" => {
                            found_lifecycle = true;
                            last_lifecycle = "idle".to_string();
                            if let Some(tid) = payload.get("turn_id").and_then(|v| v.as_str()) {
                                last_turn_id = tid.to_string();
                            }
                        }
                        _ => {}
                    }
                }
                if ptype == "token_count" && token_resets_ms.is_none() {
                    if let Some(rl) = payload.get("rate_limits").filter(|v| !v.is_null()) {
                        if let Some(ms) = extract_rate_limit_resets_ms(rl) {
                            token_resets_ms = Some(ms);
                        }
                    }
                }
            }
            if found_lifecycle && saw_tail_context && token_resets_ms.is_some() && current_activity.is_some() {
                break;
            }
        }
        if found_lifecycle && saw_tail_context {
            break;
        }
    }

    let limit_resets_at = if is_limit_stop {
        token_resets_ms.or_else(|| {
            let msg = last_error.as_deref()?;
            let now = now_ms();
            parse_clock_reset_ms(msg, now)
                .or_else(|| auto_continue::parse_retry_delay_ms(msg).map(|d| now + d))
        })
    } else {
        None
    };

    let turn_sig = if !last_turn_id.is_empty() {
        format!("{last_turn_id}:{last_complete_ts}")
    } else {
        format!("{thread_id}:{last_updated_ms}")
    };

    CodexTailInfo {
        thread_id,
        cwd,
        model,
        effort,
        last_lifecycle,
        found_lifecycle,
        is_limit_stop,
        limit_resets_at,
        last_error,
        turn_sig,
        last_updated_ms,
        current_activity,
    }
}

pub fn inspect_chat(raw_id: &str) -> Result<CodexTailInfo, String> {
    let path = resolve_codex_rollout(raw_id)?;
    Ok(inspect_rollout_path(&path))
}

/// Returns `true` when the thread's exclusive writer lock is free (or does not exist).
pub fn is_thread_lock_free(thread_id: &str) -> bool {
    if thread_id.is_empty() {
        return true;
    }
    let lock_path = paths::codex_locks_dir().join(format!("{thread_id}.lock"));
    is_lock_file_free(&lock_path)
}

pub fn is_lock_file_free(lock_path: &Path) -> bool {
    if !lock_path.exists() {
        return true;
    }
    OpenOptions::new()
        .read(true)
        .write(true)
        .share_mode(0)
        .open(lock_path)
        .is_ok()
}

/// Returns `true` if another Codex thread (other than `exclude_thread_id`) modified recently
/// currently has an active turn and a held writer lock, so we never interrupt the user mid-turn.
pub fn any_other_codex_turn_active(exclude_thread_id: &str) -> bool {
    let base = paths::codex_sessions_dir();
    let cutoff = SystemTime::now()
        .checked_sub(Duration::from_secs(25 * 60))
        .unwrap_or(UNIX_EPOCH);
    let mut stack = vec![(base, 0usize)];
    while let Some((dir, depth)) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() && depth < 3 {
                stack.push((p, depth + 1));
            } else if p.is_file() && p.extension().and_then(|e| e.to_str()) == Some("jsonl") {
                let recent = p
                    .metadata()
                    .and_then(|m| m.modified())
                    .map(|mt| mt > cutoff)
                    .unwrap_or(false);
                if !recent {
                    continue;
                }
                let tid = thread_id_from_filename(&p).unwrap_or_default();
                if tid.is_empty() || tid == exclude_thread_id {
                    continue;
                }
                if is_thread_lock_free(&tid) {
                    continue;
                }
                let info = inspect_rollout_path(&p);
                if info.last_lifecycle == "active" {
                    return true;
                }
            }
        }
    }
    false
}

/// Builds the exact `codex.exe exec resume` argument list.
/// Model and effort are omitted unless the caller explicitly selected a value different from
/// the thread's saved settings, preserving the original Codex Desktop configuration.
#[cfg(test)]
pub fn build_resume_args(
    thread_id: &str,
    saved_model: Option<&str>,
    saved_effort: Option<&str>,
    req_model: Option<&str>,
    req_effort: Option<&str>,
) -> Vec<String> {
    build_resume_args_with_images(thread_id, saved_model, saved_effort, req_model, req_effort, &[])
}

pub fn build_resume_args_with_images(
    thread_id: &str,
    saved_model: Option<&str>,
    saved_effort: Option<&str>,
    req_model: Option<&str>,
    req_effort: Option<&str>,
    image_paths: &[String],
) -> Vec<String> {
    let mut args = vec![
        "exec".to_string(),
        "resume".to_string(),
        "--dangerously-bypass-approvals-and-sandbox".to_string(),
        "--skip-git-repo-check".to_string(),
    ];
    if let Some(m) = req_model.map(str::trim).filter(|s| !s.is_empty()) {
        if saved_model != Some(m) {
            args.push("-m".to_string());
            args.push(m.to_string());
        }
    }
    if let Some(e) = req_effort.map(str::trim).filter(|s| !s.is_empty()) {
        if saved_effort != Some(e) {
            args.push("--effort".to_string());
            args.push(e.to_string());
        }
    }
    for img in image_paths {
        let trimmed = img.trim();
        if !trimmed.is_empty() {
            args.push("-i".to_string());
            args.push(trimmed.to_string());
        }
    }
    args.push(thread_id.to_string());
    args.push("-".to_string());
    args
}

fn ensure_thread_lock_released(thread_id: &str) -> Result<bool, String> {
    if is_thread_lock_free(thread_id) {
        return Ok(false);
    }
    if any_other_codex_turn_active(thread_id) {
        return Err("CODEX_DESKTOP_BUSY".to_string());
    }
    let closed = processes::stop_codex_desktop(Duration::from_secs(5)) > 0;
    for _ in 0..16 {
        if is_thread_lock_free(thread_id) {
            return Ok(closed);
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    Err("CODEX_THREAD_LOCKED".to_string())
}

/// Starts a direct `codex exec resume` turn on a Codex Desktop conversation.
pub fn send_direct_message(
    raw_id: &str,
    text: &str,
    model: Option<&str>,
    effort: Option<&str>,
) -> Result<Value, String> {
    send_direct_message_with_attachments(raw_id, text, model, effort, &[])
}

pub fn send_direct_message_with_attachments(
    raw_id: &str,
    text: &str,
    model: Option<&str>,
    effort: Option<&str>,
    attachments: &[String],
) -> Result<Value, String> {
    let mut image_paths = Vec::new();
    let mut file_paths = Vec::new();
    for raw in attachments {
        let p = Path::new(raw.trim());
        if !p.is_file() {
            continue;
        }
        if crate::visuals::image_mime_for_path(p).is_some() {
            image_paths.push(p.to_string_lossy().to_string());
        } else {
            file_paths.push(p.to_string_lossy().to_string());
        }
    }

    let base_prompt = text.trim();
    if base_prompt.is_empty() && image_paths.is_empty() && file_paths.is_empty() {
        return Err("EMPTY_PROMPT".to_string());
    }
    let prompt_owned = sessions::format_prompt_with_attachments(base_prompt, &file_paths, false);
    let prompt = prompt_owned.trim();
    let rollout_path = resolve_codex_rollout(raw_id)?;
    let info = inspect_rollout_path(&rollout_path);
    if info.thread_id.is_empty() {
        return Err("CODEX_SESSION_INVALID".to_string());
    }

    let codex_exe = paths::detect_codex_cli().ok_or_else(|| "CODEX_CLI_MISSING".to_string())?;

    // Guard against concurrent direct runs on the same conversation
    let run_seq = RUN_SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    {
        let mut guard = runs_store().write();
        if let Some(existing) = guard.get(raw_id) {
            if existing.state == "working" {
                return Err("CODEX_CHAT_BUSY".to_string());
            }
        }
        guard.insert(
            raw_id.to_string(),
            RunSnapshot {
                prompt: if prompt.is_empty() {
                    sessions::format_prompt_with_attachments("", &image_paths, false)
                } else {
                    prompt.to_string()
                },
                started_at: now_ms(),
                finished_at: None,
                state: "working".to_string(),
                limit_resets_at: None,
                error_text: None,
                pid: None,
                was_cancelled: false,
                run_seq,
            },
        );
    }

    // Release Codex Desktop writer lock if open (clean rollback of RUNS on failure)
    let closed_desktop = match ensure_thread_lock_released(&info.thread_id) {
        Ok(c) => c,
        Err(e) => {
            runs_store().write().remove(raw_id);
            return Err(e);
        }
    };

    let cwd = if !info.cwd.is_empty() && Path::new(&info.cwd).is_dir() {
        PathBuf::from(&info.cwd)
    } else {
        paths::home_dir()
    };
    let args = build_resume_args_with_images(
        &info.thread_id,
        info.model.as_deref(),
        info.effort.as_deref(),
        model,
        effort,
        &image_paths,
    );

    let mut cmd = Command::new(&codex_exe);
    cmd.args(&args)
        .current_dir(&cwd)
        .env("CODEX_HOME", paths::codex_home_dir())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW);

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            runs_store().write().remove(raw_id);
            return Err(format!("Failed to start Codex: {e}"));
        }
    };

    let child_pid = child.id();
    {
        let mut guard = runs_store().write();
        if let Some(entry) = guard.get_mut(raw_id) {
            if entry.run_seq == run_seq {
                entry.pid = Some(child_pid);
            }
        }
    }

    // Write UTF-8 prompt to stdin and close it immediately so codex.exe starts the turn
    let stdin_prompt = if prompt.is_empty() {
        "Please inspect the attached image(s)."
    } else {
        prompt
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(stdin_prompt.as_bytes());
        let _ = stdin.flush();
    }

    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();

    sessions::invalidate_archives_cache();
    emit_updated(raw_id);

    let chat_id = raw_id.to_string();
    let prompt_preview = crate::orca_rpc::truncate_clean(prompt, 70);
    let rollout_clone = rollout_path.clone();

    std::thread::spawn(move || {
        let out_handle = std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(mut pipe) = stdout_pipe {
                let _ = pipe.read_to_end(&mut buf);
            }
            String::from_utf8_lossy(&buf).into_owned()
        });
        let err_handle = std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(mut pipe) = stderr_pipe {
                let _ = pipe.read_to_end(&mut buf);
            }
            String::from_utf8_lossy(&buf).into_owned()
        });

        let exit_code = child
            .wait()
            .ok()
            .and_then(|s| s.code())
            .unwrap_or(-1);
        let stdout_text = out_handle.join().unwrap_or_default();
        let stderr_text = err_handle.join().unwrap_or_default();
        let combined = format!("{stdout_text}\n{stderr_text}");

        let post_info = inspect_rollout_path(&rollout_clone);
        let cancelled = runs_store()
            .read()
            .get(&chat_id)
            .map(|r| r.run_seq == run_seq && r.was_cancelled)
            .unwrap_or(false);

        let (final_state, limit_resets, err_summary) = if cancelled {
            ("stopped".to_string(), None, None)
        } else if exit_code == 0 && !post_info.is_limit_stop {
            ("done".to_string(), None, None)
        } else if post_info.is_limit_stop || auto_continue::text_indicates_rate_limit(&combined) {
            let now = now_ms();
            let resets = post_info.limit_resets_at.or_else(|| {
                parse_clock_reset_ms(&combined, now)
                    .or_else(|| auto_continue::parse_retry_delay_ms(&combined).map(|d| now + d))
            });
            ("limit".to_string(), resets, post_info.last_error.clone())
        } else {
            let detail = stderr_text
                .lines()
                .rev()
                .find(|l| !l.trim().is_empty())
                .or_else(|| stdout_text.lines().rev().find(|l| !l.trim().is_empty()))
                .map(|s| crate::orca_rpc::truncate_clean(s, 220));
            ("error".to_string(), None, detail)
        };

        {
            let mut guard = runs_store().write();
            if let Some(entry) = guard.get_mut(&chat_id) {
                if entry.run_seq == run_seq {
                    entry.state = final_state.clone();
                    entry.finished_at = Some(now_ms());
                    entry.pid = None;
                    entry.limit_resets_at = limit_resets;
                    entry.error_text = err_summary.clone();
                }
            }
        }

        sessions::invalidate_archives_cache();
        emit_updated(&chat_id);

        // Notify user if they are not currently looking at this conversation
        let watching = app_slot()
            .read()
            .as_ref()
            .map(|app| notifications::is_watching(app, &chat_id))
            .unwrap_or(false);
        if !watching && !cancelled {
            let armed = auto_continue::is_armed(&chat_id);
            match final_state.as_str() {
                "done" => notifications::notify_if_enabled(
                    "Codex خلّص رده",
                    "Codex is done",
                    &prompt_preview,
                    &prompt_preview,
                ),
                "limit" if !armed => notifications::notify_if_enabled(
                    "حد Codex خلص قبل ما يكمّل",
                    "Codex hit its limit before finishing",
                    &prompt_preview,
                    &prompt_preview,
                ),
                "error" => notifications::notify_if_enabled(
                    "Codex وقف قبل ما يخلّص",
                    "Codex stopped before finishing",
                    err_summary.as_deref().unwrap_or(&prompt_preview),
                    err_summary.as_deref().unwrap_or(&prompt_preview),
                ),
                _ => {}
            }
        }
    });

    let mut warnings: Vec<&str> = Vec::new();
    if closed_desktop {
        warnings.push("CODEX_DESKTOP_CLOSED");
    }

    Ok(json!({
        "ok": true,
        "id": raw_id,
        "sessionId": raw_id,
        "agent": "codex",
        "directCodex": true,
        "warnings": warnings,
    }))
}

pub fn cancel_direct_chat(raw_id: &str) -> Result<Value, String> {
    let pid = {
        let mut guard = runs_store().write();
        let Some(entry) = guard.get_mut(raw_id) else {
            return Ok(json!({ "ok": true, "dropped": [] }));
        };
        entry.was_cancelled = true;
        entry.pid
    };
    if let Some(p) = pid {
        processes::kill_trees(&[p]);
        let _ = processes::wait_exit(p, Duration::from_secs(3));
    }
    emit_updated(raw_id);
    Ok(json!({ "ok": true, "dropped": [] }))
}

/// Computes effective sidebar/detail status for a Codex rollout file, combining
/// live in-memory run status, auto-continue rule status, and rollout tail events.
pub fn effective_status(raw_id: &str, info: &CodexTailInfo) -> (String, bool, Option<i64>, Option<i64>) {
    let run = get_run_snapshot(raw_id);
    let rule = auto_continue::get_rule(raw_id);

    if let Some(ref r) = run {
        if r.state == "working" {
            return ("working".to_string(), true, None, None);
        }
    }
    // Check if an external Codex process is actively writing a turn right now.
    // For huge rollouts (>4 MB within one turn), `found_lifecycle` may be false even though
    // the writer lock is held and the file was updated moments ago.
    if !is_thread_lock_free(&info.thread_id) {
        if info.last_lifecycle == "active" {
            return ("working".to_string(), true, None, None);
        }
        if !info.found_lifecycle && now_ms().saturating_sub(info.last_updated_ms) < 120_000 {
            return ("working".to_string(), true, None, None);
        }
    }
    if let Some(ref rule) = rule {
        if rule.enabled && rule.status == "waiting_reset" {
            return ("waiting_reset".to_string(), false, rule.resume_at, info.limit_resets_at);
        }
    }
    if let Some(ref r) = run {
        if r.finished_at.unwrap_or(0) >= info.last_updated_ms.saturating_sub(2_000) {
            if r.state == "limit" {
                return ("limit".to_string(), false, None, r.limit_resets_at.or(info.limit_resets_at));
            }
            if r.state == "error" {
                return ("error".to_string(), false, None, None);
            }
        }
    }
    if info.is_limit_stop {
        return ("limit".to_string(), false, None, info.limit_resets_at);
    }
    ("idle".to_string(), false, None, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_thread_uuid_from_rollout_filename() {
        let p = Path::new(
            r"C:\Users\example\.codex\sessions\2026\12\30\rollout-2026-12-30T23-35-42-01a2c8e1-5c99-7690-8303-12999aa1d146.jsonl",
        );
        assert_eq!(
            thread_id_from_filename(p).as_deref(),
            Some("01a2c8e1-5c99-7690-8303-12999aa1d146")
        );
        assert_eq!(thread_id_from_filename(Path::new("notes.jsonl")), None);
    }

    #[test]
    fn resume_args_preserve_saved_model_and_effort_unless_overridden() {
        let tid = "01a2c8e1-5c99-7690-8303-12999aa1d146";
        // Same as saved -> omit -m and --effort so Codex preserves thread settings
        let args = build_resume_args(tid, Some("gpt-6.3-astra"), Some("persistent"), Some("gpt-6.3-astra"), Some("persistent"));
        assert!(!args.contains(&"-m".to_string()));
        assert!(!args.contains(&"--effort".to_string()));
        assert_eq!(args[args.len() - 2], tid);
        assert_eq!(args[args.len() - 1], "-");

        // Explicit override -> include only overridden flags
        let args2 = build_resume_args(tid, Some("gpt-6.3-astra"), Some("persistent"), Some("gpt-6-luna"), Some("high"));
        assert!(args2.windows(2).any(|w| w == ["-m", "gpt-6-luna"]));
        assert!(args2.windows(2).any(|w| w == ["--effort", "high"]));
    }

    #[test]
    fn inspects_rollout_limit_stop_and_exact_reset_timestamp() {
        let dir = std::env::temp_dir().join(format!("orca-codex-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("rollout-2026-12-30T23-35-42-01a2c8e1-5c99-7690-8303-12999aa1d146.jsonl");
        let body = [
            r#"{"timestamp":"2026-12-30T21:35:42.681Z","type":"session_meta","payload":{"id":"01a2c8e1-5c99-7690-8303-12999aa1d146","cwd":"C:\\Work\\Game"}}"#,
            r#"{"timestamp":"2026-12-30T21:35:47.467Z","type":"turn_context","payload":{"cwd":"C:\\Work\\Game","model":"gpt-6.3-astra","effort":"persistent"}}"#,
            r#"{"timestamp":"2026-12-30T22:06:09.378Z","type":"event_msg","payload":{"type":"token_count","rate_limits":{"primary":{"used_percent":100.0,"resets_at":1798682572},"secondary":{"used_percent":47.0,"resets_at":1799232940}}}}"#,
            r#"{"timestamp":"2026-12-30T22:06:10.391Z","type":"event_msg","payload":{"type":"task_complete","turn_id":"t1","error":{"message":"You've hit your usage limit. try again at 4:02 AM.","codex_error_info":"usage_limit_exceeded"}}}"#,
        ]
        .join("\n");
        std::fs::write(&file, body).unwrap();

        let info = inspect_rollout_path(&file);
        assert_eq!(info.thread_id, "01a2c8e1-5c99-7690-8303-12999aa1d146");
        assert_eq!(info.cwd, r"C:\Work\Game");
        assert_eq!(info.model.as_deref(), Some("gpt-6.3-astra"));
        assert_eq!(info.effort.as_deref(), Some("persistent"));
        assert_eq!(info.last_lifecycle, "idle");
        assert!(info.is_limit_stop);
        assert_eq!(info.limit_resets_at, Some(1_798_682_572_000));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn lock_file_detection_distinguishes_held_and_free_locks() {
        let dir = std::env::temp_dir().join(format!("orca-lock-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let lock = dir.join("test.lock");
        assert!(is_lock_file_free(&lock));

        std::fs::write(&lock, "").unwrap();
        assert!(is_lock_file_free(&lock));

        let held = OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .open(&lock)
            .unwrap();
        assert!(!is_lock_file_free(&lock));
        drop(held);
        assert!(is_lock_file_free(&lock));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_codex_cli_path_from_config_toml() {
        let cfg = r#"
model = "gpt-6.3-astra"
CODEX_CLI_PATH = 'C:\Program Files\WindowsApps\OpenAI.Codex_26.1218.6710.0_x64__2p2nqsd0c76g0\app\resources\codex.exe'
"#;
        let found = paths::codex_cli_from_config(cfg).unwrap();
        assert!(found.to_string_lossy().ends_with(r"app\resources\codex.exe"));
    }

    #[test]
    fn resume_args_include_image_flags_before_thread_id() {
        let tid = "01a2c8e1-5c99-7690-8303-12999aa1d146";
        let imgs = vec![
            r"C:\Temp\shot1.png".to_string(),
            r"C:\Temp\shot2.jpg".to_string(),
        ];
        let args = build_resume_args_with_images(tid, None, None, None, None, &imgs);
        assert!(args.windows(2).any(|w| w == ["-i", r"C:\Temp\shot1.png"]));
        assert!(args.windows(2).any(|w| w == ["-i", r"C:\Temp\shot2.jpg"]));
        assert_eq!(args[args.len() - 2], tid);
        assert_eq!(args[args.len() - 1], "-");
    }

    #[test]
    fn wide_tail_inspection_finds_task_started_past_600kb_and_extracts_activity() {
        let dir = std::env::temp_dir().join(format!("orca-codex-wide-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("rollout-2026-12-30T23-35-42-01a2c8e1-5c99-7690-8303-12999aa1d146.jsonl");
        let mut lines = vec![
            r#"{"timestamp":"2026-12-30T21:00:00.000Z","type":"session_meta","payload":{"id":"01a2c8e1-5c99-7690-8303-12999aa1d146","cwd":"C:\\Work\\Proj"}}"#.to_string(),
            r#"{"timestamp":"2026-12-30T21:00:05.000Z","type":"event_msg","payload":{"type":"task_started","turn_id":"t-big"}}"#.to_string(),
        ];
        // Pad > 700 KB of tool outputs so task_started is outside the initial 600 KB window
        let big_pad = "x".repeat(65_000);
        for i in 0..12 {
            lines.push(format!(
                r#"{{"timestamp":"2026-12-30T21:01:{i:02}.000Z","type":"response_item","payload":{{"type":"custom_tool_call_output","call_id":"c{i}","output":"{big_pad}"}}}}"#
            ));
        }
        lines.push(
            r#"{"timestamp":"2026-12-30T21:02:00.000Z","type":"response_item","payload":{"type":"custom_tool_call","name":"exec","call_id":"c99","input":"cargo test --lib"}}"#.to_string()
        );
        std::fs::write(&file, lines.join("\n")).unwrap();

        let info = inspect_rollout_path(&file);
        assert!(info.found_lifecycle);
        assert_eq!(info.last_lifecycle, "active");
        assert_eq!(
            info.current_activity
                .as_ref()
                .and_then(|v| v.get("tool"))
                .and_then(|v| v.as_str()),
            Some("exec")
        );
        assert_eq!(
            info.current_activity
                .as_ref()
                .and_then(|v| v.get("detail"))
                .and_then(|v| v.as_str()),
            Some("cargo test --lib")
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn wide_tail_inspection_finds_latest_effort_past_600kb_even_when_task_complete_is_near_end() {
        let dir = std::env::temp_dir().join(format!("orca-codex-effort-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("rollout-2027-01-01T00-00-00-01a2ce0d-d326-7223-9fab-3e55c8b7aaed.jsonl");
        let mut lines = vec![
            r#"{"timestamp":"2026-12-31T21:43:19.000Z","type":"session_meta","payload":{"id":"01a2ce0d-d326-7223-9fab-3e55c8b7aaed","cwd":"C:\\Work\\Proj"}}"#.to_string(),
            r#"{"timestamp":"2026-12-31T21:43:20.000Z","type":"turn_context","payload":{"cwd":"C:\\Work\\Proj","model":"gpt-6.3-astra","effort":"xhigh"}}"#.to_string(),
            r#"{"timestamp":"2027-01-01T11:30:56.000Z","type":"turn_context","payload":{"cwd":"C:\\Work\\Proj","model":"gpt-6.3-astra","effort":"persistent"}}"#.to_string(),
        ];
        let big_pad = "y".repeat(65_000);
        for i in 0..14 {
            lines.push(format!(
                r#"{{"timestamp":"2027-01-01T11:35:{i:02}.000Z","type":"response_item","payload":{{"type":"custom_tool_call_output","call_id":"c{i}","output":"{big_pad}"}}}}"#
            ));
        }
        lines.push(
            r#"{"timestamp":"2027-01-01T11:47:06.000Z","type":"event_msg","payload":{"type":"task_complete","turn_id":"t-end"}}"#.to_string()
        );
        std::fs::write(&file, lines.join("\n")).unwrap();

        let info = inspect_rollout_path(&file);
        assert!(info.found_lifecycle);
        assert_eq!(info.last_lifecycle, "idle");
        assert_eq!(info.effort.as_deref(), Some("persistent"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
