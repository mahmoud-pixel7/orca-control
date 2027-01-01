use crate::orca_rpc::{self, now_ms};
use crate::paths;
use crate::prefs::UserPrefs;
use parking_lot::Mutex;
use serde_json::{json, Map, Value};
use std::collections::HashSet;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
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

/// Claude Desktop usually writes a usage sample every 15 minutes; allow one interval plus a buffer
/// before marking a reading stale.
const CLAUDE_READING_FRESH_MS: i64 = 20 * 60 * 1000;
const CLAUDE_USAGE_MAX_BYTES: u64 = 16 * 1024 * 1024;
const CLAUDE_SESSION_RESET_HORIZON_MS: i64 = 6 * 60 * 60 * 1000;

#[derive(Debug, Clone, PartialEq)]
struct ClaudeDesktopSample {
    timestamp_ms: i64,
    session_used: Option<f64>,
    weekly_used: Option<f64>,
    session_resets_at: Option<i64>,
}

fn format_claude_plan(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let stripped = trimmed
        .strip_prefix("claude_")
        .or_else(|| trimmed.strip_prefix("claude-"))
        .or_else(|| trimmed.strip_prefix("CLAUDE_"))
        .or_else(|| trimmed.strip_prefix("CLAUDE-"))
        .unwrap_or(trimmed)
        .trim();
    if stripped.is_empty() {
        None
    } else {
        Some(agent_display_name(stripped))
    }
}

fn read_json_bounded(path: &Path, max_bytes: u64) -> Option<Value> {
    let meta = std::fs::metadata(path).ok()?;
    if meta.len() == 0 || meta.len() > max_bytes {
        return None;
    }
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

/// Reads the signed-in Claude org ID and subscription plan from `~/.claude/.credentials.json`,
/// falling back to `~/.claude.json` (`oauthAccount`) and Orca's reported org UUID, without
/// retaining any secret token.
fn read_claude_account_identity(
    creds_path: &Path,
    config_path: &Path,
    orca_org_hint: Option<&str>,
) -> Option<(String, Option<String>)> {
    let mut org: Option<String> = None;
    let mut plan: Option<String> = None;

    if let Some(val) = read_json_bounded(creds_path, CLAUDE_USAGE_MAX_BYTES) {
        if let Some(oauth) = val.get("claudeAiOauth").and_then(|v| v.as_object()) {
            org = oauth
                .get("organizationUuid")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            plan = oauth
                .get("subscriptionType")
                .and_then(|v| v.as_str())
                .and_then(format_claude_plan);
        }
    }

    if org.is_none() || plan.is_none() {
        if let Some(val) = read_json_bounded(config_path, CLAUDE_USAGE_MAX_BYTES) {
            if let Some(account) = val.get("oauthAccount").and_then(|v| v.as_object()) {
                if org.is_none() {
                    org = account
                        .get("organizationUuid")
                        .and_then(|v| v.as_str())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string);
                }
                if plan.is_none() {
                    plan = account
                        .get("subscriptionType")
                        .or_else(|| account.get("organizationType"))
                        .and_then(|v| v.as_str())
                        .and_then(format_claude_plan);
                }
            }
        }
    }

    if org.is_none() {
        org = orca_org_hint
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
    }

    Some((org?, plan))
}

/// Reads an upcoming 5-hour session reset timestamp from Claude Desktop's `ccd-limit-auto-resume.json`
/// for the matching organization, if one is armed for the current window.
fn latest_claude_desktop_session_reset(
    files: &[PathBuf],
    expected_org: &str,
    sample_t: i64,
    now: i64,
) -> Option<i64> {
    let suffix = format!("/{expected_org}");
    let mut best: Option<i64> = None;
    for path in files {
        let Some(root) = read_json_bounded(path, 1024 * 1024) else {
            continue;
        };
        let Some(windows) = root.get("windows").and_then(|v| v.as_object()) else {
            continue;
        };
        for (acct_org_key, sessions) in windows {
            if acct_org_key != expected_org && !acct_org_key.ends_with(&suffix) {
                continue;
            }
            let Some(session_map) = sessions.as_object() else {
                continue;
            };
            for entry in session_map.values() {
                let Some(mut resets_at) = entry.get("resetsAt").and_then(|v| v.as_i64()) else {
                    continue;
                };
                if resets_at > 0 && resets_at < 100_000_000_000 {
                    resets_at = resets_at.saturating_mul(1000);
                }
                if resets_at <= sample_t
                    || resets_at <= now
                    || resets_at.saturating_sub(sample_t) > CLAUDE_SESSION_RESET_HORIZON_MS
                {
                    continue;
                }
                if best.map_or(true, |b| resets_at > b) {
                    best = Some(resets_at);
                }
            }
        }
    }
    best
}

/// Picks the newest Claude Desktop usage sample for the exact `expected_org`.
fn latest_claude_desktop_sample(
    files: &[PathBuf],
    expected_org: &str,
    now: i64,
    max_age_ms: Option<i64>,
) -> Option<ClaudeDesktopSample> {
    let mut best: Option<ClaudeDesktopSample> = None;
    for path in files {
        let Some(root) = read_json_bounded(path, CLAUDE_USAGE_MAX_BYTES) else {
            continue;
        };
        let Some(samples) = root.get("samples").and_then(|v| v.as_array()) else {
            continue;
        };
        for sample in samples {
            if sample.get("org").and_then(|v| v.as_str()) != Some(expected_org) {
                continue;
            }
            let Some(t) = sample.get("t").and_then(|v| v.as_i64()) else {
                continue;
            };
            if t <= 0 || t > now + 5 * 60 * 1000 {
                continue;
            }
            let Some(u) = sample.get("u").and_then(|v| v.as_object()) else {
                continue;
            };
            let session_used = u
                .get("fh")
                .and_then(|v| v.as_f64())
                .map(|v| v.clamp(0.0, 100.0));
            let weekly_used = u
                .get("sd")
                .and_then(|v| v.as_f64())
                .map(|v| v.clamp(0.0, 100.0));
            if session_used.is_none() && weekly_used.is_none() {
                continue;
            }
            if best.as_ref().map_or(true, |b| t > b.timestamp_ms) {
                best = Some(ClaudeDesktopSample {
                    timestamp_ms: t,
                    session_used,
                    weekly_used,
                    session_resets_at: None,
                });
            }
        }
    }
    let sample = best?;
    if let Some(limit) = max_age_ms {
        if now.saturating_sub(sample.timestamp_ms) >= limit {
            return None;
        }
    }
    Some(sample)
}

pub fn extract_claude_org_hint(accounts: &Value) -> Option<&str> {
    if accounts.get("ok").and_then(|v| v.as_bool()) != Some(true) {
        return None;
    }
    accounts
        .pointer("/data/claude/systemDefaultOrganizationUuid")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn claude_desktop_reading(
    now: i64,
    max_age_ms: Option<i64>,
    orca_org_hint: Option<&str>,
) -> Option<(ClaudeDesktopSample, Option<String>)> {
    let files = paths::claude_usage_history_files();
    if files.is_empty() {
        return None;
    }
    let (org, plan) = read_claude_account_identity(
        &paths::claude_credentials_file(),
        &paths::claude_config_file(),
        orca_org_hint,
    )?;
    let mut sample = latest_claude_desktop_sample(&files, &org, now, max_age_ms)?;
    sample.session_resets_at = latest_claude_desktop_session_reset(
        &paths::claude_auto_resume_files(),
        &org,
        sample.timestamp_ms,
        now,
    );
    Some((sample, plan))
}

fn claude_desktop_window(used: Option<f64>, minutes: i64, resets_at: Option<i64>) -> Value {
    match used {
        Some(u) => json!({
            "usedPercent": u,
            "windowMinutes": minutes,
            "resetsAt": resets_at,
            "resetDescription": Value::Null,
        }),
        None => Value::Null,
    }
}

/// Preserves a previously known reset time on a Claude Desktop reading when the sample still
/// belongs to that same window (taken before the reset time and usage has not dropped back down).
fn carry_resets_if_valid(window: &mut Value, prev: &Value, sample_t: i64, now: i64) {
    let Some(w_obj) = window.as_object_mut() else {
        return;
    };
    if w_obj.get("resetsAt").and_then(|v| v.as_i64()).is_some() {
        return;
    }
    let Some(prev_obj) = prev.as_object() else {
        return;
    };
    let Some(prev_resets) = prev_obj.get("resetsAt").and_then(|v| v.as_i64()).filter(|&r| r > 0) else {
        return;
    };
    if sample_t >= prev_resets {
        return;
    }
    if now < prev_resets {
        if let (Some(cur_u), Some(prev_u)) = (
            w_obj.get("usedPercent").and_then(|v| v.as_f64()),
            prev_obj.get("usedPercent").and_then(|v| v.as_f64()),
        ) {
            if cur_u + 1.0 < prev_u {
                return;
            }
        }
    }
    w_obj.insert("resetsAt".into(), json!(prev_resets));
    if let Some(desc) = prev_obj.get("resetDescription").filter(|v| v.is_string()) {
        w_obj.insert("resetDescription".into(), desc.clone());
    }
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

    let now = now_ms();
    let claude_org_hint = extract_claude_org_hint(accounts);
    let claude_uses_managed = data
        .pointer("/claude/activeAccountId")
        .and_then(|v| v.as_str())
        .map(|s| !s.is_empty())
        .unwrap_or(false);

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
            let mut session = parse_limit_window(raw_obj.and_then(|o| o.get("session")));
            let mut weekly = parse_limit_window(raw_obj.and_then(|o| o.get("weekly")));
            let mut updated_at = raw_obj.and_then(|o| o.get("updatedAt")).and_then(|v| v.as_i64());
            let mut source = "orca";
            if key == "claude" && !claude_uses_managed {
                if let Some((sample, _)) = claude_desktop_reading(now, Some(CLAUDE_READING_FRESH_MS), claude_org_hint) {
                    if sample.timestamp_ms > updated_at.unwrap_or(0) {
                        let mut next_s = claude_desktop_window(sample.session_used, 300, sample.session_resets_at);
                        let mut next_w = claude_desktop_window(sample.weekly_used, 10080, None);
                        carry_resets_if_valid(&mut next_s, &session, sample.timestamp_ms, now);
                        carry_resets_if_valid(&mut next_w, &weekly, sample.timestamp_ms, now);
                        if !next_s.is_null() {
                            session = next_s;
                        }
                        if !next_w.is_null() {
                            weekly = next_w;
                        }
                        updated_at = Some(sample.timestamp_ms);
                        source = "claude-desktop";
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
                "source": source,
                "plan": plan,
                "session": session,
                "weekly": weekly,
                "buckets": buckets_out,
                "updatedAt": updated_at,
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
            let desktop_live = if key == "claude"
                && !claude_uses_managed
                && matches!(status_code, "unavailable" | "fetching" | "after_run" | "network" | "orca_down")
            {
                claude_desktop_reading(now, Some(CLAUDE_READING_FRESH_MS), claude_org_hint)
            } else {
                None
            };
            if let Some((sample, creds_plan)) = desktop_live {
                let mut next_s = claude_desktop_window(sample.session_used, 300, sample.session_resets_at);
                let mut next_w = claude_desktop_window(sample.weekly_used, 10080, None);
                carry_resets_if_valid(&mut next_s, &session, sample.timestamp_ms, now);
                carry_resets_if_valid(&mut next_w, &weekly, sample.timestamp_ms, now);
                let plan = raw_obj
                    .and_then(|o| o.get("planType"))
                    .and_then(|v| v.as_str())
                    .map(agent_display_name)
                    .or(creds_plan);
                json!({
                    "id": key,
                    "name": agent_display_name(&key),
                    "monogram": agent_monogram(&key),
                    "available": true,
                    "live": true,
                    "stale": false,
                    "status": "ok",
                    "source": "claude-desktop",
                    "plan": plan,
                    "session": next_s,
                    "weekly": next_w,
                    "buckets": [],
                    "updatedAt": sample.timestamp_ms,
                    "errorCode": Value::Null,
                    "errorText": Value::Null,
                })
            } else {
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
                    // A failed Claude request is timestamped at the attempt, not at the last sample.
                    "updatedAt": if key == "claude" { None } else { raw_obj.and_then(|o| o.get("updatedAt")).and_then(|v| v.as_i64()).filter(|&t| t > 0) },
                    "errorCode": status_code,
                    "errorText": if raw_error.is_empty() { Value::Null } else { json!(orca_rpc::truncate_clean(raw_error, 160)) },
                })
            }
        };

        if let Some(obj) = entry.as_object_mut() {
            obj.insert("installed".into(), json!(is_installed));
            obj.insert("visible".into(), json!(visible));
            obj.insert("pinned".into(), json!(is_pinned));
            obj.insert("hidden".into(), json!(is_hidden));
            if key == "claude" && claude_uses_managed {
                obj.insert("managedAccount".into(), json!(true));
            }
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
pub fn with_saved_readings(limits: Value, orca_org_hint: Option<&str>) -> Value {
    let mut saved = SAVED
        .get_or_init(|| Mutex::new(crate::storage::load_json(&saved_file()).unwrap_or_default()))
        .lock();
    let now = now_ms();
    let claude_stale_desktop = claude_desktop_reading(now, None, orca_org_hint);
    let (limits, changed) = merge_saved_at(limits, &mut saved, now, claude_stale_desktop);
    if changed {
        if let Ok(body) = serde_json::to_string(&*saved) {
            let _ = crate::storage::atomic_write(&saved_file(), &body);
        }
    }
    limits
}

const READING: [&str; 5] = ["session", "weekly", "buckets", "plan", "updatedAt"];

#[cfg(test)]
fn merge_saved(limits: Value, saved: &mut Map<String, Value>) -> (Value, bool) {
    merge_saved_at(limits, saved, now_ms(), None)
}

fn merge_saved_at(
    mut limits: Value,
    saved: &mut Map<String, Value>,
    now: i64,
    claude_desktop_any: Option<(ClaudeDesktopSample, Option<String>)>,
) -> (Value, bool) {
    let mut changed = false;
    for p in limits["providers"].as_array_mut().into_iter().flatten() {
        let Some(id) = p["id"].as_str().map(str::to_string) else { continue };
        // Orca can keep reporting "ok" for a cached result. Compare its actual age
        // before choosing the newest reading for display.
        if id == "claude" && p["live"] == true
            && p["updatedAt"].as_i64().is_some_and(|t| now.saturating_sub(t) >= CLAUDE_READING_FRESH_MS)
        {
            p["live"] = json!(false);
            p["stale"] = json!(true);
            p["status"] = json!("stale");
        }
        let status = p["status"].as_str().unwrap_or("").to_string();
        if p["live"] == json!(true) {
            if p["source"] == json!("claude-desktop") {
                if let Some(last) = saved.get(&id).cloned() {
                    let sample_t = p["updatedAt"].as_i64().unwrap_or(now);
                    carry_resets_if_valid(&mut p["session"], &last["session"], sample_t, now);
                    carry_resets_if_valid(&mut p["weekly"], &last["weekly"], sample_t, now);
                    if p["plan"].is_null() && !last["plan"].is_null() {
                        p["plan"] = last["plan"].clone();
                    }
                }
            }
            let reading: Map<String, Value> = READING.iter().map(|k| (k.to_string(), p[*k].clone())).collect();
            let reading = Value::Object(reading);
            if saved.get(&id) != Some(&reading) {
                saved.insert(id, reading);
                changed = true;
            }
        } else if matches!(status.as_str(), "signin" | "no_subscription") {
            // Another account may sign in next: its limits are not these
            changed |= saved.remove(&id).is_some();
        } else if matches!(status.as_str(), "unavailable" | "fetching" | "after_run" | "network" | "orca_down" | "stale") {
            let saved_entry = saved.get(&id).cloned();
            let saved_at = saved_entry.as_ref().and_then(|v| v["updatedAt"].as_i64()).unwrap_or(0);
            let cur_at = if status == "stale" { p["updatedAt"].as_i64().unwrap_or(0) } else { 0 };
            if id == "claude" && p.get("managedAccount") != Some(&json!(true)) {
                if let Some((ref sample, ref creds_plan)) = claude_desktop_any {
                    if sample.timestamp_ms > saved_at && sample.timestamp_ms > cur_at {
                        let mut next_s = claude_desktop_window(sample.session_used, 300, sample.session_resets_at);
                        let mut next_w = claude_desktop_window(sample.weekly_used, 10080, None);
                        if let Some(ref last) = saved_entry {
                            carry_resets_if_valid(&mut next_s, &last["session"], sample.timestamp_ms, now);
                            carry_resets_if_valid(&mut next_w, &last["weekly"], sample.timestamp_ms, now);
                        }
                        carry_resets_if_valid(&mut next_s, &p["session"], sample.timestamp_ms, now);
                        carry_resets_if_valid(&mut next_w, &p["weekly"], sample.timestamp_ms, now);
                        p["session"] = next_s;
                        p["weekly"] = next_w;
                        p["buckets"] = json!([]);
                        p["updatedAt"] = json!(sample.timestamp_ms);
                        if p["plan"].is_null() {
                            p["plan"] = creds_plan
                                .as_ref()
                                .map(|s| json!(s))
                                .or_else(|| saved_entry.as_ref().map(|l| l["plan"].clone()))
                                .unwrap_or(Value::Null);
                        }
                        p["available"] = json!(true);
                        p["stale"] = json!(true);
                        p["status"] = json!("stale");
                        continue;
                    }
                }
            }
            if status == "stale" && saved_at <= cur_at {
                continue;
            }
            let Some(last) = saved_entry else { continue };
            for k in READING {
                p[k] = last[k].clone();
            }
            p["available"] = json!(true);
            p["stale"] = json!(true);
            p["status"] = json!("stale");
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

    #[test]
    fn claude_desktop_sample_matches_org_and_freshness() {
        let dir = std::env::temp_dir().join(format!("orca-claude-usage-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("plan-usage-history.json");
        let now: i64 = 1_800_000_000_000;
        let body = json!({
            "version": 2,
            "samples": [
                { "t": now - 10 * 60_000, "org": "org-a", "u": { "fh": 42, "sd": 51 } },
                { "t": now - 2 * 60_000, "org": "org-b", "u": { "fh": 99, "sd": 99 } },
                { "t": now - 3 * 60_000, "org": "org-a", "u": { "fh": 88, "sd": 64 } }
            ]
        });
        std::fs::write(&path, body.to_string()).unwrap();

        let fresh = latest_claude_desktop_sample(&[path.clone()], "org-a", now, Some(CLAUDE_READING_FRESH_MS)).unwrap();
        assert_eq!(fresh.session_used, Some(88.0));
        assert_eq!(fresh.weekly_used, Some(64.0));
        assert_eq!(fresh.timestamp_ms, now - 3 * 60_000);

        // Stale past max_age_ms is rejected for live mode, accepted when max_age_ms is None
        let later = fresh.timestamp_ms + CLAUDE_READING_FRESH_MS;
        let fresh_at = |at| latest_claude_desktop_sample(std::slice::from_ref(&path), "org-a", at, Some(CLAUDE_READING_FRESH_MS));
        assert!(fresh_at(later - 1).is_some());
        assert!(fresh_at(later).is_none());
        let older = latest_claude_desktop_sample(&[path.clone()], "org-a", later, None).unwrap();
        assert_eq!(older.session_used, Some(88.0));

        // Wrong org returns None
        assert!(latest_claude_desktop_sample(&[path], "org-unknown", now, None).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn claude_identity_falls_back_to_config_and_orca_org_and_reads_session_reset() {
        let dir = std::env::temp_dir().join(format!("orca-claude-id-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let creds = dir.join(".credentials.json");
        let cfg = dir.join(".claude.json");
        let auto_resume = dir.join("ccd-limit-auto-resume.json");

        // Credentials without organizationUuid or subscriptionType (real-world shape after token write)
        std::fs::write(&creds, json!({
            "claudeAiOauth": { "accessToken": "x", "refreshToken": "y", "expiresAt": 123 }
        }).to_string()).unwrap();
        std::fs::write(&cfg, json!({
            "oauthAccount": { "organizationUuid": "org-from-config", "organizationType": "claude_pro" }
        }).to_string()).unwrap();

        let (org, plan) = read_claude_account_identity(&creds, &cfg, Some("org-from-orca")).unwrap();
        assert_eq!(org, "org-from-config");
        assert_eq!(plan.as_deref(), Some("Pro"));

        // Falls back to Orca org when both local files lack it
        let missing = dir.join("missing.json");
        let (org2, plan2) = read_claude_account_identity(&creds, &missing, Some("org-from-orca")).unwrap();
        assert_eq!(org2, "org-from-orca");
        assert_eq!(plan2, None);

        // Reads 5-hour session reset from ccd-limit-auto-resume.json only for matching org & valid horizon
        let now: i64 = 1_800_000_000_000;
        let sample_t = now - 5 * 60_000;
        let reset_sec = (now + 30 * 60_000) / 1000;
        let weekly_sec = (now + 2 * 86_400_000) / 1000;
        std::fs::write(&auto_resume, json!({
            "windows": {
                "acct-1/org-from-config": {
                    "local_a": { "resetsAt": reset_sec, "armed": true },
                    "local_far": { "resetsAt": weekly_sec, "armed": true }
                },
                "acct-2/other-org": {
                    "local_b": { "resetsAt": reset_sec + 60, "armed": true }
                }
            }
        }).to_string()).unwrap();
        assert_eq!(
            latest_claude_desktop_session_reset(&[auto_resume], "org-from-config", sample_t, now),
            Some(reset_sec * 1000)
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn claude_keeps_sample_time_when_refresh_fails_and_recovers_on_new_reading() {
        let now = 1_800_000_000_000_i64;
        let at = now - CLAUDE_READING_FRESH_MS;
        let mut saved = Map::new();
        let failed = claude(json!({
            "status": "error", "usageMetadata": { "failureKind": "stale-token" },
            "updatedAt": now, "weekly": { "usedPercent": 57 }
        }));
        assert!(failed["updatedAt"].is_null());
        let desktop = ClaudeDesktopSample {
            timestamp_ms: at, session_used: Some(2.0), weekly_used: Some(64.0), session_resets_at: None,
        };
        let (shown, _) = merge_saved_at(
            json!({ "providers": [failed] }), &mut saved, now, Some((desktop, None)),
        );
        let p = &shown["providers"][0];
        assert_eq!(p["status"], "stale");
        assert_eq!(p["updatedAt"], at);
        assert_eq!(p["weekly"]["usedPercent"], 64.0);

        let ok = |timestamp: i64| json!({ "providers": [{
            "id": "claude", "status": "ok", "live": true, "stale": false,
            "available": true, "updatedAt": timestamp, "weekly": { "usedPercent": 65 }
        }] });
        let (old, _) = merge_saved_at(ok(at), &mut saved, now, None);
        assert_eq!(old["providers"][0]["status"], "stale");
        let (new, _) = merge_saved_at(ok(now), &mut saved, now, None);
        assert_eq!(new["providers"][0]["status"], "ok");
        assert_eq!(new["providers"][0]["updatedAt"], now);
        let retry = claude(json!({ "status": "error", "updatedAt": now + 5000 }));
        let (last, _) = merge_saved_at(json!({ "providers": [retry] }), &mut saved, now + 5000, None);
        assert_eq!(last["providers"][0]["updatedAt"], now);
        assert_eq!(last["providers"][0]["status"], "stale");
    }

    #[test]
    fn claude_desktop_carries_still_valid_resets_only() {
        let now: i64 = 1_800_000_000_000;
        let resets_5h = now + 30 * 60_000;
        let resets_wk = now + 2 * 86_400_000;
        let mut saved = Map::new();
        let orca_live = json!({
            "providers": [{
                "id": "claude",
                "live": true,
                "available": true,
                "stale": false,
                "status": "ok",
                "source": "orca",
                "plan": "Pro",
                "updatedAt": now - 60 * 60_000,
                "session": { "usedPercent": 40.0, "windowMinutes": 300, "resetsAt": resets_5h, "resetDescription": "7:40 PM" },
                "weekly": { "usedPercent": 57.0, "windowMinutes": 10080, "resetsAt": resets_wk, "resetDescription": "Wed 5:00 AM" },
                "buckets": []
            }]
        });
        assert!(merge_saved_at(orca_live, &mut saved, now - 60 * 60_000, None).1);

        // Fresh Claude Desktop reading before reset keeps Orca's reset times
        let desktop_live = json!({
            "providers": [{
                "id": "claude",
                "live": true,
                "available": true,
                "stale": false,
                "status": "ok",
                "source": "claude-desktop",
                "plan": null,
                "updatedAt": now - 60_000,
                "session": { "usedPercent": 88.0, "windowMinutes": 300, "resetsAt": null, "resetDescription": null },
                "weekly": { "usedPercent": 64.0, "windowMinutes": 10080, "resetsAt": null, "resetDescription": null },
                "buckets": []
            }]
        });
        let (merged, _) = merge_saved_at(desktop_live, &mut saved, now, None);
        let c = &merged["providers"][0];
        assert_eq!(c["session"]["usedPercent"], json!(88.0));
        assert_eq!(c["session"]["resetsAt"], json!(resets_5h));
        assert_eq!(c["weekly"]["usedPercent"], json!(64.0));
        assert_eq!(c["weekly"]["resetsAt"], json!(resets_wk));
        assert_eq!(c["plan"], json!("Pro"));

        // After the 5-hour window resets, a post-reset sample drops the old 5h resetsAt while keeping weekly resetsAt
        let after_reset = resets_5h + 5 * 60_000;
        let desktop_after = json!({
            "providers": [{
                "id": "claude",
                "live": true,
                "available": true,
                "stale": false,
                "status": "ok",
                "source": "claude-desktop",
                "plan": "Pro",
                "updatedAt": after_reset,
                "session": { "usedPercent": 4.0, "windowMinutes": 300, "resetsAt": null, "resetDescription": null },
                "weekly": { "usedPercent": 65.0, "windowMinutes": 10080, "resetsAt": null, "resetDescription": null },
                "buckets": []
            }]
        });
        let (merged2, _) = merge_saved_at(desktop_after, &mut saved, after_reset + 60_000, None);
        let c2 = &merged2["providers"][0];
        assert!(c2["session"]["resetsAt"].is_null());
        assert_eq!(c2["weekly"]["resetsAt"], json!(resets_wk));
    }
}
