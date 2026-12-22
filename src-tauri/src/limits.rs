use crate::orca_rpc::{self, now_ms};
use crate::paths;
use crate::prefs::UserPrefs;
use parking_lot::Mutex;
use serde_json::{json, Map, Value};
use std::collections::HashSet;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::OnceLock;

pub fn agent_display_name(id: &str) -> String {
    match id {
        "codex" => "Codex".into(),
        "antigravity" => "Antigravity".into(),
        "claude" => "Claude".into(),
        "opencode2" => "OpenCode 2".into(),
        "opencode" => "OpenCode".into(),
        "opencodeGo" | "opencode-go" => "OpenCode Go".into(),
        "hermes" => "Hermes".into(),
        "gemini" => "Gemini".into(),
        "copilot" => "Copilot".into(),
        "cursor" => "Cursor".into(),
        "kimi" => "Kimi".into(),
        "minimax" => "MiniMax".into(),
        "grok" => "Grok".into(),
        "deepseek" => "DeepSeek".into(),
        "zcode" => "ZCode".into(),
        other => {
            let mut chars = other.chars();
            match chars.next() {
                None => "Agent".into(),
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
            }
        }
    }
}

pub fn agent_monogram(id: &str) -> String {
    match id {
        "codex" => "CX".into(),
        "antigravity" => "AG".into(),
        "claude" => "CL".into(),
        "opencode2" => "O2".into(),
        "opencode" | "opencodeGo" | "opencode-go" => "OC".into(),
        "hermes" => "HM".into(),
        "gemini" => "GM".into(),
        "copilot" => "CP".into(),
        "cursor" => "CR".into(),
        "kimi" => "KM".into(),
        "deepseek" => "DS".into(),
        "grok" => "GK".into(),
        other => other
            .chars()
            .filter(|c| c.is_alphanumeric())
            .take(2)
            .collect::<String>()
            .to_uppercase(),
    }
}

fn parse_limit_window(val: Option<&Value>) -> Value {
    let obj = match val.and_then(|v| v.as_object()) {
        Some(o) => o,
        None => return Value::Null,
    };
    let used = obj
        .get("usedPercent")
        .or_else(|| obj.get("used_percent"))
        .and_then(|v| v.as_f64());
    let minutes = obj
        .get("windowMinutes")
        .or_else(|| obj.get("window_minutes"))
        .and_then(|v| v.as_i64());
    let mut resets = obj
        .get("resetsAt")
        .or_else(|| obj.get("resets_at"))
        .and_then(|v| v.as_i64());
    if let Some(r) = resets {
        if r > 0 && r < 100_000_000_000 {
            resets = Some(r * 1000);
        }
    }
    let desc = obj
        .get("resetDescription")
        .or_else(|| obj.get("reset_description"))
        .and_then(|v| v.as_str());
    if used.is_none() && resets.is_none() {
        return Value::Null;
    }
    json!({
        "usedPercent": used,
        "windowMinutes": minutes,
        "resetsAt": resets,
        "resetDescription": desc,
    })
}

fn read_tail_text(path: &PathBuf, max_bytes: u64) -> Option<String> {
    let mut file = File::open(path).ok()?;
    let size = file.metadata().ok()?.len();
    if size > max_bytes {
        file.seek(SeekFrom::Start(size - max_bytes)).ok()?;
    }
    let mut buf = Vec::new();
    file.read_to_end(&mut buf).ok()?;
    let text = String::from_utf8_lossy(&buf).to_string();
    if size > max_bytes {
        if let Some(pos) = text.find('\n') {
            return Some(text[pos + 1..].to_string());
        }
    }
    Some(text)
}

fn collect_recent_jsonl(root: &PathBuf, limit: usize) -> Vec<PathBuf> {
    if !root.is_dir() {
        return Vec::new();
    }
    let mut files = Vec::new();
    let mut stack = vec![root.clone()];
    while let Some(dir) = stack.pop() {
        if let Ok(entries) = std::fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                } else if path.extension().and_then(|e| e.to_str()) == Some("jsonl") {
                    let mtime = entry
                        .metadata()
                        .ok()
                        .and_then(|m| m.modified().ok())
                        .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
                    files.push((mtime, path));
                }
            }
        }
    }
    files.sort_by(|a, b| b.0.cmp(&a.0));
    files.into_iter().take(limit).map(|(_, p)| p).collect()
}

fn codex_local_fallback() -> Option<Value> {
    for path in collect_recent_jsonl(&paths::codex_sessions_dir(), 5) {
        let Some(tail) = read_tail_text(&path, 2_500_000) else {
            continue;
        };
        for line in tail.lines().rev() {
            let trimmed = line.trim();
            if trimmed.is_empty() || !trimmed.contains("rate_limits") {
                continue;
            }
            let Ok(obj) = serde_json::from_str::<Value>(trimmed) else {
                continue;
            };
            if obj.get("type").and_then(|v| v.as_str()) != Some("event_msg") {
                continue;
            }
            let payload = match obj.get("payload").and_then(|v| v.as_object()) {
                Some(p) => p,
                None => continue,
            };
            if payload.get("type").and_then(|v| v.as_str()) != Some("token_count") {
                continue;
            }
            let limits = match payload.get("rate_limits").and_then(|v| v.as_object()) {
                Some(l) => l,
                None => continue,
            };
            let session_win = parse_limit_window(limits.get("primary"));
            let weekly_win = parse_limit_window(limits.get("secondary"));
            if session_win.is_null() && weekly_win.is_null() {
                continue;
            }
            let plan = limits
                .get("plan_type")
                .or_else(|| limits.get("planType"))
                .and_then(|v| v.as_str())
                .map(|s| agent_display_name(s));
            let updated_at = obj
                .get("timestamp")
                .and_then(|v| v.as_str())
                .and_then(|ts| chrono::DateTime::parse_from_rfc3339(ts).ok())
                .map(|dt| dt.timestamp_millis());
            return Some(json!({
                "id": "codex",
                "name": "Codex",
                "monogram": "CX",
                "available": true,
                "live": false,
                "stale": true,
                "status": "stale",
                "source": "local-file",
                "plan": plan,
                "session": session_win,
                "weekly": weekly_win,
                "updatedAt": updated_at,
                "errorCode": Value::Null,
                "errorText": Value::Null,
            }));
        }
    }
    None
}

/// Maps Orca installed agent IDs to rate-limit provider keys.
pub fn provider_for_agent(agent_id: &str) -> &str {
    match agent_id {
        "opencode2" | "opencode" => "opencodeGo",
        other => other,
    }
}

pub fn claude_needs_signin(accounts: &Value) -> bool {
    if accounts.get("ok").and_then(|v| v.as_bool()) != Some(true) {
        return false;
    }
    let data = accounts.get("data").unwrap_or(&Value::Null);
    let claude = data.get("claude").unwrap_or(&Value::Null);
    let rl_claude = data
        .get("rateLimits")
        .and_then(|r| r.get("claude"))
        .unwrap_or(&Value::Null);
    let failure = rl_claude
        .get("usageMetadata")
        .and_then(|m| m.get("failureKind"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    claude
        .get("systemDefaultNeedsSignIn")
        .and_then(|v| v.as_str())
        == Some("missing")
        || failure == "missing-credentials"
}

/// Builds a 100% dynamic list of rate-limit cards across ALL providers reported by Orca.
/// Supports adding/removing any provider without hardcoding a fixed 4-agent layout.
pub fn build_dynamic_limits(
    accounts: &Value,
    installed_agents: &[Value],
    orca_running: bool,
    prefs: &UserPrefs,
) -> Value {
    let acc_ok = accounts.get("ok").and_then(|v| v.as_bool()) == Some(true);
    let data = if acc_ok {
        accounts.get("data").cloned().unwrap_or_else(|| json!({}))
    } else {
        json!({})
    };
    let rate_limits = data
        .get("rateLimits")
        .and_then(|v| v.as_object())
        .cloned()
        .unwrap_or_default();

    let installed_providers: HashSet<String> = installed_agents
        .iter()
        .filter_map(|a| a.get("id").and_then(|v| v.as_str()))
        .map(|id| provider_for_agent(id).to_string())
        .collect();

    let pinned_set: HashSet<String> = prefs.pinned_providers.iter().cloned().collect();
    let hidden_set: HashSet<String> = prefs.hidden_providers.iter().cloned().collect();

    // Discover all provider keys dynamically (ordered sensibly: installed/active first, then others)
    let preferred_order = [
        "codex",
        "antigravity",
        "claude",
        "opencodeGo",
        "gemini",
        "copilot",
        "cursor",
        "kimi",
        "deepseek",
        "minimax",
        "grok",
        "zcode",
    ];
    let mut keys: Vec<String> = Vec::new();
    for k in preferred_order {
        if rate_limits.contains_key(k)
            || installed_providers.contains(k)
            || pinned_set.contains(k)
            || k == "codex"
        {
            keys.push(k.to_string());
        }
    }
    for (k, v) in &rate_limits {
        if v.is_object() && !keys.contains(k) && v.get("provider").is_some() {
            keys.push(k.clone());
        }
    }

    let mut providers = Vec::new();
    for key in keys {
        let raw = rate_limits.get(&key);
        let raw_obj = raw.and_then(|v| v.as_object());
        let raw_status = raw_obj
            .and_then(|o| o.get("status"))
            .and_then(|v| v.as_str())
            .unwrap_or("unavailable");
        let raw_error = raw_obj
            .and_then(|o| o.get("error"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let failure_kind = raw_obj
            .and_then(|o| o.get("usageMetadata"))
            .and_then(|m| m.get("failureKind"))
            .and_then(|v| v.as_str())
            .unwrap_or("");

        let is_installed = installed_providers.contains(&key);
        let is_live_ok = raw_status == "ok";
        let is_pinned = pinned_set.contains(&key);
        let is_hidden = hidden_set.contains(&key);

        // Default visibility rule: visible if pinned OR (not hidden AND (installed OR live_ok OR codex))
        let visible = if is_hidden {
            false
        } else if !pinned_set.is_empty() {
            is_pinned || is_live_ok
        } else {
            is_installed || is_live_ok || key == "codex"
        };

        let mut entry = if is_live_ok {
            let plan = raw_obj
                .and_then(|o| o.get("planType"))
                .and_then(|v| v.as_str())
                .map(agent_display_name)
                .or_else(|| if key == "opencodeGo" { Some("Go".into()) } else { None });
            let mut buckets_out = Vec::new();
            if let Some(arr) = raw_obj.and_then(|o| o.get("buckets")).and_then(|v| v.as_array()) {
                for b in arr {
                    if let Some(name) = b.get("name").and_then(|v| v.as_str()) {
                        let win = parse_limit_window(Some(b));
                        if !win.is_null() {
                            buckets_out.push(json!({
                                "name": name,
                                "window": win,
                            }));
                        }
                    }
                }
            }
            json!({
                "id": key,
                "name": agent_display_name(&key),
                "monogram": agent_monogram(&key),
                "available": true,
                "live": true,
                "stale": false,
                "status": "ok",
                "source": "orca",
                "plan": plan,
                "session": parse_limit_window(raw_obj.and_then(|o| o.get("session"))),
                "weekly": parse_limit_window(raw_obj.and_then(|o| o.get("weekly"))),
                "buckets": buckets_out,
                "updatedAt": raw_obj.and_then(|o| o.get("updatedAt")).and_then(|v| v.as_i64()),
                "errorCode": Value::Null,
                "errorText": Value::Null,
            })
        } else if key == "codex" {
            if let Some(fb) = codex_local_fallback() {
                fb
            } else {
                json!({
                    "id": "codex",
                    "name": "Codex",
                    "monogram": "CX",
                    "available": false,
                    "live": false,
                    "stale": false,
                    "status": if !orca_running { "orca_down" } else { "unavailable" },
                    "source": Value::Null,
                    "plan": Value::Null,
                    "session": Value::Null,
                    "weekly": Value::Null,
                    "updatedAt": Value::Null,
                    "errorCode": if !orca_running { "orca_down" } else { "unavailable" },
                    "errorText": orca_rpc::truncate_clean(raw_error, 160),
                })
            }
        } else {
            let status_code = if !orca_running || !acc_ok {
                "orca_down"
            } else if raw_status == "fetching" {
                "fetching"
            } else if failure_kind == "no-subscription"
                || raw_error.contains("no OpenCode Go subscription")
            {
                "no_subscription"
            } else if failure_kind == "cli-unavailable" {
                "cli_missing"
            } else if failure_kind == "missing-credentials"
                || (key == "claude" && claude_needs_signin(accounts))
                || raw_error.to_ascii_lowercase().contains("not signed in")
            {
                "signin"
            } else {
                "unavailable"
            };
            // Orca keeps the last numbers when it cannot refresh them, e.g. after a sign-in token expired
            let window = |name: &str| parse_limit_window(raw_obj.and_then(|o| o.get(name)));
            let (session, weekly) = (window("session"), window("weekly"));
            let status_code = match (status_code, failure_kind) {
                ("unavailable", "stale-token") => "after_run",
                ("unavailable", "network") => "network",
                (code, _) => code,
            };
            let kept = matches!(status_code, "unavailable" | "fetching" | "after_run" | "network") && !(session.is_null() && weekly.is_null());
            let status_code = if kept { "stale" } else { status_code };
            json!({
                "id": key,
                "name": agent_display_name(&key),
                "monogram": agent_monogram(&key),
                "available": kept,
                "live": false,
                "stale": kept,
                "status": status_code,
                "source": Value::Null,
                "plan": if kept { raw_obj.and_then(|o| o.get("planType")).and_then(|v| v.as_str()).map(agent_display_name) } else { None },
                "session": if kept { session } else { Value::Null },
                "weekly": if kept { weekly } else { Value::Null },
                "updatedAt": raw_obj.and_then(|o| o.get("updatedAt")).and_then(|v| v.as_i64()).filter(|&t| t > 0),
                "errorCode": status_code,
                "errorText": if raw_error.is_empty() { Value::Null } else { json!(orca_rpc::truncate_clean(raw_error, 160)) },
            })
        };

        if let Some(obj) = entry.as_object_mut() {
            obj.insert("installed".into(), json!(is_installed));
            obj.insert("visible".into(), json!(visible));
            obj.insert("pinned".into(), json!(is_pinned));
            obj.insert("hidden".into(), json!(is_hidden));
        }
        providers.push(entry);
    }

    json!({
        "generatedAt": now_ms(),
        "providers": providers,
    })
}

static SAVED: OnceLock<Mutex<Map<String, Value>>> = OnceLock::new();

fn saved_file() -> PathBuf {
    paths::app_data_dir().join("limits.json")
}

/// Shows the last reading of a provider whose limits cannot be read right now, for the screen only:
/// decisions about waiting or switching agents never rest on it.
pub fn with_saved_readings(limits: Value) -> Value {
    let mut saved = SAVED
        .get_or_init(|| Mutex::new(crate::storage::load_json(&saved_file()).unwrap_or_default()))
        .lock();
    let (limits, changed) = merge_saved(limits, &mut saved);
    if changed {
        if let Ok(body) = serde_json::to_string(&*saved) {
            let _ = crate::storage::atomic_write(&saved_file(), &body);
        }
    }
    limits
}

const READING: [&str; 4] = ["session", "weekly", "buckets", "plan"];

fn merge_saved(mut limits: Value, saved: &mut Map<String, Value>) -> (Value, bool) {
    let mut changed = false;
    for p in limits["providers"].as_array_mut().into_iter().flatten() {
        let Some(id) = p["id"].as_str().map(str::to_string) else { continue };
        let status = p["status"].as_str().unwrap_or("").to_string();
        if p["live"] == json!(true) {
            let reading: Map<String, Value> = READING.iter().map(|k| (k.to_string(), p[*k].clone())).collect();
            let reading = Value::Object(reading);
            if saved.get(&id) != Some(&reading) {
                saved.insert(id, reading);
                changed = true;
            }
        } else if matches!(status.as_str(), "unavailable" | "fetching" | "after_run" | "network" | "orca_down") {
            let Some(last) = saved.get(&id) else { continue };
            for k in READING {
                p[k] = last[k].clone();
            }
            p["available"] = json!(true);
            p["stale"] = json!(true);
            p["status"] = json!("stale");
        } else if matches!(status.as_str(), "signin" | "no_subscription") {
            // Another account may sign in next: its limits are not these
            changed |= saved.remove(&id).is_some();
        }
    }
    (limits, changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn claude(limits: Value) -> Value {
        let accounts = json!({ "ok": true, "data": { "rateLimits": { "claude": limits } } });
        let all = build_dynamic_limits(&accounts, &[json!({ "id": "claude" })], true, &UserPrefs::default());
        all["providers"].as_array().unwrap().iter().find(|p| p["id"] == "claude").unwrap().clone()
    }

    #[test]
    fn last_numbers_stay_when_they_cannot_be_refreshed() {
        let weekly = json!({ "usedPercent": 47, "windowMinutes": 10080, "resetsAt": now_ms() + 1000 });
        let error = |kind: &str, weekly: Value| {
            json!({ "status": "error", "session": null, "weekly": weekly, "usageMetadata": { "failureKind": kind } })
        };
        let kept = claude(error("stale-token", weekly.clone()));
        assert_eq!((&kept["status"], &kept["available"]), (&json!("stale"), &json!(true)));
        assert_eq!(kept["weekly"]["usedPercent"], json!(47.0));
        assert!(kept["session"].is_null());
        // Nothing kept, or signed out: no numbers
        assert_eq!(claude(error("stale-token", Value::Null))["status"], json!("after_run"));
        assert_eq!(claude(error("stale-token", Value::Null))["available"], json!(false));
        assert_eq!(claude(error("missing-credentials", weekly))["status"], json!("signin"));
    }

    #[test]
    fn a_saved_reading_fills_in_until_the_next_one() {
        let one = |status: &str, live: bool, used: Value| {
            let week = if used.is_null() { Value::Null } else { json!({ "usedPercent": used }) };
            json!({ "providers": [{ "id": "claude", "live": live, "available": live, "stale": false, "status": status,
                "session": null, "weekly": week, "buckets": [], "plan": "Pro" }] })
        };
        let mut saved = Map::new();
        assert!(merge_saved(one("ok", true, json!(47)), &mut saved).1);
        assert!(!merge_saved(one("ok", true, json!(47)), &mut saved).1);
        let (shown, changed) = merge_saved(one("after_run", false, Value::Null), &mut saved);
        assert_eq!((&shown["providers"][0]["weekly"]["usedPercent"], changed), (&json!(47), false));
        assert_eq!(shown["providers"][0]["status"], json!("stale"));
        assert!(merge_saved(one("signin", false, Value::Null), &mut saved).1);
        let (shown, _) = merge_saved(one("after_run", false, Value::Null), &mut saved);
        assert_eq!(shown["providers"][0]["available"], json!(false));
    }
}
