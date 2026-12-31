use crate::limits::{agent_display_name, build_dynamic_limits, claude_needs_signin, provider_for_agent};
use crate::orca_control::{get_accounts, get_installed_agents, get_status};
use crate::orca_rpc::{self, now_ms};
use crate::paths;
use crate::prefs;
use crate::sessions;
use crate::turns::{self, TurnPhase};
use parking_lot::RwLock;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Duration;
use tauri::{AppHandle, Emitter};
use windows_sys::Win32::System::Power::{SetThreadExecutionState, ES_CONTINUOUS, ES_SYSTEM_REQUIRED};

const SAFETY_BUFFER_MS: i64 = 120_000; // 2 minutes past provider reset timestamp
const FALLBACK_RETRY_MS: i64 = 15 * 60 * 1000; // 15 minutes when provider reports no reset time
const STILL_EXHAUSTED_RETRY_MS: i64 = 3 * 60 * 1000; // 3 minutes if reset timestamp lagged slightly

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoContinueRule {
    pub session_id: String,
    pub enabled: bool,
    /// "smart" | "wait" | "handoff"
    pub mode: String,
    #[serde(default)]
    pub primary_agent: String,
    #[serde(default)]
    pub primary_model: Option<String>,
    #[serde(default)]
    pub primary_effort: Option<String>,
    #[serde(default)]
    pub backup_agent: Option<String>,
    #[serde(default)]
    pub backup_model: Option<String>,
    #[serde(default)]
    pub backup_effort: Option<String>,
    #[serde(default)]
    pub prompt: String,
    #[serde(default = "default_true")]
    pub keep_awake: bool,
    #[serde(default = "default_max_rounds")]
    pub max_rounds: u32,
    #[serde(default)]
    pub rounds_used: u32,
    /// "armed" | "waiting_reset" | "completed" | "stopped"
    #[serde(default = "default_armed")]
    pub status: String,
    #[serde(default)]
    pub resume_at: Option<i64>,
    #[serde(default)]
    pub resume_agent: Option<String>,
    #[serde(default)]
    pub resume_model: Option<String>,
    #[serde(default)]
    pub resume_effort: Option<String>,
    #[serde(default)]
    pub last_handled_sig: Option<String>,
    #[serde(default)]
    pub last_event: Option<String>,
    #[serde(default)]
    pub updated_at: i64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoContinueInput {
    pub id: String,
    pub enabled: bool,
    pub mode: String,
    pub backup_agent: Option<String>,
    pub backup_model: Option<String>,
    pub backup_effort: Option<String>,
    pub prompt: Option<String>,
    pub keep_awake: Option<bool>,
    pub max_rounds: Option<u32>,
}

fn default_true() -> bool {
    true
}
fn default_max_rounds() -> u32 {
    3
}
fn default_armed() -> String {
    "armed".to_string()
}

static RULES_STORE: OnceLock<RwLock<HashMap<String, AutoContinueRule>>> = OnceLock::new();

fn rules_file() -> PathBuf {
    paths::app_data_dir().join("auto_continue.json")
}

fn store() -> &'static RwLock<HashMap<String, AutoContinueRule>> {
    RULES_STORE.get_or_init(|| {
        let mut map: HashMap<String, AutoContinueRule> =
            crate::storage::load_json(&rules_file()).unwrap_or_default();
        // Prune inactive rules older than 14 days
        let cutoff = now_ms() - 14 * 86_400_000;
        map.retain(|_, r| r.enabled || r.updated_at >= cutoff);
        RwLock::new(map)
    })
}

fn persist_map(map: &HashMap<String, AutoContinueRule>) {
    if let Ok(body) = serde_json::to_string_pretty(map) {
        let _ = crate::storage::atomic_write(&rules_file(), &body);
    }
}

pub fn get_rule(session_id: &str) -> Option<AutoContinueRule> {
    store().read().get(session_id).cloned()
}

/// Chats that carry on by themselves once their limit is back.
pub fn waiting_count() -> usize {
    store().read().values().filter(|r| r.enabled && r.status == "waiting_reset").count()
}

pub fn all_rules_value() -> Value {
    let guard = store().read();
    let mut obj = serde_json::Map::new();
    for (sid, rule) in guard.iter() {
        if let Ok(v) = serde_json::to_value(rule) {
            obj.insert(sid.clone(), v);
        }
    }
    Value::Object(obj)
}

pub fn save_rule(input: AutoContinueInput) -> Result<AutoContinueRule, String> {
    if crate::codex_direct::is_codex_chat_id(&input.id) {
        let info = crate::codex_direct::inspect_chat(&input.id)?;
        let sid = input.id.trim().to_string();
        let max_rounds = input.max_rounds.unwrap_or(3).clamp(1, 10);
        let keep_awake = input.keep_awake.unwrap_or(true);
        let prompt = input.prompt.unwrap_or_default().trim().to_string();
        let rule = AutoContinueRule {
            session_id: sid.clone(),
            enabled: input.enabled,
            mode: "wait".to_string(),
            primary_agent: "codex".to_string(),
            primary_model: info.model,
            primary_effort: info.effort,
            backup_agent: None,
            backup_model: None,
            backup_effort: None,
            prompt,
            keep_awake,
            max_rounds,
            rounds_used: 0,
            status: if input.enabled {
                "armed".to_string()
            } else {
                "stopped".to_string()
            },
            resume_at: None,
            resume_agent: None,
            resume_model: None,
            resume_effort: None,
            last_handled_sig: None,
            last_event: None,
            updated_at: now_ms(),
        };
        {
            let mut guard = store().write();
            guard.insert(sid, rule.clone());
            persist_map(&guard);
        }
        return Ok(rule);
    }

    let sid = sessions::parse_orca_session_id(&input.id)?;
    let mode = match input.mode.trim().to_ascii_lowercase().as_str() {
        "wait" => "wait".to_string(),
        "handoff" => "handoff".to_string(),
        _ => "smart".to_string(),
    };
    let backup_agent = input
        .backup_agent
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let backup_model = input
        .backup_model
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let backup_effort = input
        .backup_effort
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    if mode == "handoff" && backup_agent.is_none() {
        return Err("BACKUP_AGENT_REQUIRED".to_string());
    }

    // Read the session's current primary agent/model/effort so Smart mode can return to it after reset
    let (primary_agent, primary_model, primary_effort) = match sessions::build_orca_detail(&sid) {
        Ok(d) => (
            d.get("agent")
                .and_then(|v| v.as_str())
                .unwrap_or("codex")
                .to_string(),
            d.get("model")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string()),
            d.get("effort")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string()),
        ),
        Err(_) => ("codex".to_string(), None, None),
    };

    let max_rounds = input.max_rounds.unwrap_or(3).clamp(1, 10);
    let keep_awake = input.keep_awake.unwrap_or(true);
    let prompt = input.prompt.unwrap_or_default().trim().to_string();

    let rule = AutoContinueRule {
        session_id: sid.clone(),
        enabled: input.enabled,
        mode,
        primary_agent,
        primary_model,
        primary_effort,
        backup_agent,
        backup_model,
        backup_effort,
        prompt,
        keep_awake,
        max_rounds,
        rounds_used: 0,
        status: if input.enabled {
            "armed".to_string()
        } else {
            "stopped".to_string()
        },
        resume_at: None,
        resume_agent: None,
        resume_model: None,
        resume_effort: None,
        last_handled_sig: None,
        last_event: None,
        updated_at: now_ms(),
    };

    {
        let mut guard = store().write();
        guard.insert(sid, rule.clone());
        persist_map(&guard);
    }
    Ok(rule)
}

pub fn clear_rule(raw_id: &str) -> Result<Value, String> {
    let sid = if raw_id.starts_with("orca:") {
        sessions::parse_orca_session_id(raw_id)?
    } else {
        raw_id.trim().to_string()
    };
    {
        let mut guard = store().write();
        guard.remove(&sid);
        persist_map(&guard);
    }
    Ok(json!({ "ok": true }))
}

/// A limit in this chat is taken care of, and announced, by its own rule.
pub fn is_armed(session_id: &str) -> bool {
    store().read().get(session_id).map_or(false, |rule| rule.enabled)
}

/// Called when the user sends a message or presses Stop, so a running `waiting_reset` timer never
/// acts behind their back. The handled stop stays remembered and is not picked up again.
pub fn notify_user_took_over(session_id: &str) {
    let mut guard = store().write();
    if let Some(rule) = guard.get_mut(session_id) {
        if rule.enabled && rule.status == "waiting_reset" {
            rule.status = "armed".to_string();
            rule.resume_at = None;
            rule.resume_agent = None;
            rule.resume_model = None;
            rule.resume_effort = None;
            rule.updated_at = now_ms();
            persist_map(&guard);
        }
    }
}

// ---------------------------------------------------------------------------
// Limit-Exhaustion Detection & Provider Reset Resolution
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct ProviderTelemetry {
    pub available: bool,
    pub exhausted: bool,
    pub resets_at: Option<i64>,
}

fn model_matches_bucket(model: &str, bucket_name: &str) -> bool {
    let m = model.to_ascii_lowercase();
    let b = bucket_name.to_ascii_lowercase();
    if b.contains("gemini") || b.contains("google") {
        return m.contains("gemini")
            || m.contains("neon")
            || m.contains("carbon")
            || m.contains("helium")
            || m.contains("hydrogen");
    }
    if b.contains("3p") || b.contains("claude") || b.contains("third") || b.contains("gpt") {
        return m.contains("claude")
            || m.contains("opus")
            || m.contains("sonnet")
            || m.contains("haiku")
            || m.contains("gpt");
    }
    false
}

/// Percent used and reset time of one limit. A limit whose reset time has passed is fresh again,
/// even when the saved reading still says it was full.
fn window_use(w: &Value, now: i64) -> (f64, Option<i64>) {
    match w.get("resetsAt").and_then(|v| v.as_i64()) {
        Some(t) if t <= now => (0.0, None),
        resets => (w.get("usedPercent").and_then(|v| v.as_f64()).unwrap_or(0.0), resets),
    }
}

pub fn inspect_provider_telemetry(
    agent_id: &str,
    model: Option<&str>,
    limits: &Value,
) -> ProviderTelemetry {
    let prov_key = provider_for_agent(agent_id);
    let Some(providers) = limits.get("providers").and_then(|v| v.as_array()) else {
        return ProviderTelemetry {
            available: false,
            exhausted: false,
            resets_at: None,
        };
    };
    let Some(p) = providers
        .iter()
        .find(|x| x.get("id").and_then(|v| v.as_str()) == Some(prov_key))
    else {
        return ProviderTelemetry {
            available: false,
            exhausted: false,
            resets_at: None,
        };
    };
    let available = p.get("available").and_then(|v| v.as_bool()).unwrap_or(false);
    if !available {
        return ProviderTelemetry {
            available: false,
            exhausted: false,
            resets_at: None,
        };
    }

    let now = now_ms();
    let mut windows: Vec<(f64, Option<i64>)> = Vec::new();

    // Check model-specific bucket first when available (e.g., Antigravity Gemini vs 3P buckets)
    let mut matched_bucket = false;
    if let (Some(m), Some(buckets)) = (model, p.get("buckets").and_then(|v| v.as_array())) {
        for b in buckets {
            let bname = b.get("name").and_then(|v| v.as_str()).unwrap_or("");
            if model_matches_bucket(m, bname) {
                if let Some(w) = b.get("window") {
                    windows.push(window_use(w, now));
                    matched_bucket = true;
                }
            }
        }
    }

    if !matched_bucket {
        for key in ["session", "weekly"] {
            if let Some(w) = p.get(key) {
                if !w.is_null() {
                    windows.push(window_use(w, now));
                }
            }
        }
        if windows.is_empty() {
            if let Some(buckets) = p.get("buckets").and_then(|v| v.as_array()) {
                for b in buckets {
                    if let Some(w) = b.get("window") {
                        windows.push(window_use(w, now));
                    }
                }
            }
        }
    }

    let exhausted_windows: Vec<(f64, Option<i64>)> = windows
        .iter()
        .copied()
        .filter(|(used, _)| *used >= 98.5)
        .collect();

    if !exhausted_windows.is_empty() {
        // Wait for the latest reset among all currently-exhausted windows (e.g., if weekly is 100%, wait for weekly; if only 5h is 100%, wait for 5h)
        let resets_at = exhausted_windows
            .iter()
            .filter_map(|(_, r)| *r)
            .max();
        return ProviderTelemetry {
            available: true,
            exhausted: true,
            resets_at,
        };
    }

    // Not exhausted; still report earliest session reset if needed
    let resets_at = windows.iter().filter_map(|(_, r)| *r).min();
    ProviderTelemetry {
        available: true,
        exhausted: false,
        resets_at,
    }
}

pub fn text_indicates_rate_limit(text: &str) -> bool {
    let low = text.to_ascii_lowercase();
    let direct_phrases = [
        "rate limit",
        "rate_limit",
        "ratelimit",
        "usage limit",
        "quota exceeded",
        "quota exhausted",
        "out of quota",
        "quota limit",
        "insufficient_quota",
        "resource_exhausted",
        "too many requests",
        "limit reached",
        "limit exceeded",
        "hit your limit",
        "reached your limit",
        "reached the limit",
        "capacity exhausted",
        "model capacity",
        "http 429",
        "status 429",
        "error 429",
        "429 too many",
        "5-hour limit",
        "5 hour limit",
        "weekly limit",
    ];
    if direct_phrases.iter().any(|p| low.contains(p)) {
        return true;
    }
    let has_limit_word = low.contains("limit")
        || low.contains("quota")
        || low.contains("usage")
        || low.contains("capacity");
    let has_reset_word = low.contains("resets at")
        || low.contains("resets in")
        || low.contains("try again in")
        || low.contains("try again after")
        || low.contains("retry after")
        || low.contains("cooldown")
        || low.contains("exhausted");
    has_limit_word && has_reset_word
}

/// Best-effort extraction of an explicit wait duration from rate-limit error text
/// (used only if live telemetry does not report `resetsAt`).
pub fn parse_retry_delay_ms(text: &str) -> Option<i64> {
    static RE_HMS: OnceLock<Regex> = OnceLock::new();
    let re = RE_HMS.get_or_init(|| {
        Regex::new(r"(?i)(?:in|after)\s+(?:(\d+)\s*(?:hours|hour|hrs|hr|h)\b(?:[\s,]+(?:and\s+)?)?)?(?:(\d+)\s*(?:minutes|minute|mins|min|m)\b(?:[\s,]+(?:and\s+)?)?)?(?:(\d+)\s*(?:seconds|second|secs|sec|s)\b)?").unwrap()
    });
    for caps in re.captures_iter(text) {
        let h: i64 = caps.get(1).and_then(|m| m.as_str().parse().ok()).unwrap_or(0);
        let m: i64 = caps.get(2).and_then(|m| m.as_str().parse().ok()).unwrap_or(0);
        let s: i64 = caps.get(3).and_then(|m| m.as_str().parse().ok()).unwrap_or(0);
        let total = (h * 3600 + m * 60 + s) * 1000;
        if total >= 30_000 && total <= 7 * 86_400_000 {
            return Some(total);
        }
    }
    None
}

struct LimitStopSignal {
    /// Identifies the turn that stopped, so one stop is acted on once
    sig: String,
    resets_at: Option<i64>,
}

fn turn_signature(page: &Value) -> String {
    let report = turns::latest_report(page);
    report.turn_item_id.unwrap_or_else(|| {
        page.pointer("/liveCursor/sequence").map(|v| v.to_string()).unwrap_or_default()
    })
}

/// A turn that really ended on a usage limit. A turn the user stopped is never one, and neither is
/// a finished reply that merely talks about limits.
fn detect_limit_stop(page: &Value, has_prompts: bool, telemetry: &ProviderTelemetry) -> Option<LimitStopSignal> {
    let report = turns::latest_report(page);
    if has_prompts || report.phase != TurnPhase::Failed {
        return None;
    }
    if report.limit.is_none() && !(telemetry.available && telemetry.exhausted) {
        return None;
    }
    Some(LimitStopSignal {
        sig: turn_signature(page),
        resets_at: report.limit.and_then(|l| l.resets_at),
    })
}

pub fn is_agent_ready_for_handoff(
    agent_id: &str,
    model: Option<&str>,
    accounts: &Value,
    installed_rows: &[Value],
    limits: &Value,
) -> bool {
    let installed = installed_rows
        .iter()
        .any(|r| r.get("id").and_then(|v| v.as_str()) == Some(agent_id));
    if !installed {
        return false;
    }
    if agent_id == "claude" && claude_needs_signin(accounts) {
        return false;
    }
    let tel = inspect_provider_telemetry(agent_id, model, limits);
    // If telemetry is available for this agent, require it not to be exhausted.
    // Agents without subscription telemetry (e.g., OpenCode free models) remain eligible.
    !(tel.available && tel.exhausted)
}

/// `switch`: the agent that was working and the one taking over, when they differ.
fn continuation_text(rule: &AutoContinueRule, switch: Option<(&str, &str)>) -> String {
    let custom = rule.prompt.trim();
    if !custom.is_empty() {
        return custom.to_string();
    }
    if let Some((from, to)) = switch {
        let (from, to) = (agent_display_name(from), agent_display_name(to));
        format!("You are {to}. The assistant's replies above were written by {from}, which reached its usage limit. Review the conversation above and continue from where {from} stopped to complete the remaining work.")
    } else {
        "Continue from where you stopped and complete the remaining work without repeating finished steps.".to_string()
    }
}

fn emit_and_notify(app: &AppHandle, rule: &AutoContinueRule, ar_title: &str, en_title: &str, ar_body: &str, en_body: &str) {
    let _ = app.emit("auto-continue-updated", rule);
    crate::notifications::notify_if_enabled(ar_title, en_title, ar_body, en_body);
}

// ---------------------------------------------------------------------------
// Background Watcher Thread (5-second lightweight tick + Windows Keep-Awake)
// ---------------------------------------------------------------------------

fn update_windows_keep_awake(active: bool, prev: &mut bool) {
    if active == *prev {
        return;
    }
    unsafe {
        if active {
            SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED);
        } else {
            SetThreadExecutionState(ES_CONTINUOUS);
        }
    }
    *prev = active;
}

pub fn spawn_watcher(app: AppHandle) {
    std::thread::spawn(move || {
        let mut keeping_awake = false;
        loop {
            std::thread::sleep(Duration::from_secs(5));

            let active_rules: Vec<AutoContinueRule> = {
                let guard = store().read();
                guard
                    .values()
                    .filter(|r| r.enabled && (r.status == "armed" || r.status == "waiting_reset"))
                    .cloned()
                    .collect()
            };

            let needs_awake =
                active_rules.iter().any(|r| r.keep_awake) || crate::rooms::any_room_needs_keep_awake();
            update_windows_keep_awake(needs_awake, &mut keeping_awake);

            if active_rules.is_empty() {
                continue;
            }

            let (codex_rules, orca_rules): (Vec<AutoContinueRule>, Vec<AutoContinueRule>) =
                active_rules
                    .into_iter()
                    .partition(|r| crate::codex_direct::is_codex_chat_id(&r.session_id));

            let user_prefs = prefs::get_prefs();

            if !codex_rules.is_empty() {
                let accounts = get_accounts(false);
                let installed = get_installed_agents(false);
                let installed_rows = installed
                    .get("agents")
                    .and_then(|v| v.as_array())
                    .cloned()
                    .unwrap_or_default();
                let limits = build_dynamic_limits(&accounts, &installed_rows, true, &user_prefs);
                for rule in codex_rules {
                    process_codex_direct_rule(&app, rule, &installed_rows, &user_prefs, &limits);
                }
            }

            if orca_rules.is_empty() {
                continue;
            }
            if !paths::orca_runtime_json().is_file() {
                continue;
            }
            let status = get_status(false);
            if status.get("running").and_then(|v| v.as_bool()) != Some(true) {
                continue;
            }

            let accounts = get_accounts(false);
            let installed = get_installed_agents(false);
            let installed_rows = installed
                .get("agents")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            let limits = build_dynamic_limits(&accounts, &installed_rows, true, &user_prefs);
            let (live_rows, _) = sessions::load_live_agents();
            let (records, _) = sessions::load_orca_session_records();

            for mut rule in orca_rules {
                let sid = rule.session_id.clone();
                let seen = rule.updated_at;

                // --- Phase 1: Waiting for a scheduled limit reset ---
                if rule.status == "waiting_reset" {
                    let Some(target_at) = rule.resume_at else {
                        rule.status = "armed".to_string();
                        save_if_current(&rule, seen);
                        continue;
                    };
                    if now_ms() < target_at {
                        continue;
                    }

                    // Reset time reached! Force-refresh live accounts/limits to verify quota actually cleared.
                    let fresh_accounts = get_accounts(true);
                    let fresh_limits =
                        build_dynamic_limits(&fresh_accounts, &installed_rows, true, &user_prefs);

                    let target_agent = rule
                        .resume_agent
                        .clone()
                        .unwrap_or_else(|| rule.primary_agent.clone());
                    let target_model = rule.resume_model.as_deref();
                    let target_effort = rule.resume_effort.as_deref();

                    let tel = inspect_provider_telemetry(&target_agent, target_model, &fresh_limits);
                    if tel.available && tel.exhausted {
                        // Provider reset slightly lagged — push resume_at cleanly without burning a round
                        let next_at = tel
                            .resets_at
                            .map(|t| t + SAFETY_BUFFER_MS)
                            .unwrap_or_else(|| now_ms() + STILL_EXHAUSTED_RETRY_MS);
                        rule.resume_at = Some(next_at);
                        rule.updated_at = now_ms();
                        save_if_current(&rule, seen);
                        let _ = app.emit("auto-continue-updated", &rule);
                        continue;
                    }

                    // Ensure session is still idle and has no pending approvals before sending
                    let Ok(page) = orca_rpc::history_page(&sid, 60, 6_000) else {
                        continue;
                    };
                    let (_, pending) = sessions::parse_orca_history(&page);
                    if page.get("working").and_then(|v| v.as_bool()).unwrap_or(false)
                        || !pending.is_empty()
                    {
                        continue;
                    }

                    // If Orca's own native auto-continue or the user already resumed this chat while waiting,
                    // avoid sending a duplicate continuation message!
                    let current_sig = turn_signature(&page);
                    if let Some(ref prev_sig) = rule.last_handled_sig {
                        if prev_sig != &current_sig {
                            rule.status = "armed".to_string();
                            rule.resume_at = None;
                            rule.resume_agent = None;
                            rule.resume_model = None;
                            rule.resume_effort = None;
                            rule.last_handled_sig = Some(current_sig.clone());
                            rule.updated_at = now_ms();
                            save_if_current(&rule, seen);
                            let _ = app.emit("auto-continue-updated", &rule);
                            continue;
                        }
                    }

                    let current_agent = current_session_agent(&sid, &live_rows, &records, &rule);
                    let switching = target_agent != current_agent;
                    let msg = continuation_text(&rule, switching.then_some((current_agent.as_str(), target_agent.as_str())));
                    if !is_current(&rule, seen) {
                        continue;
                    }

                    match sessions::send_orca_message(
                        &format!("orca:{sid}"),
                        &msg,
                        Some(&target_agent),
                        target_model,
                        target_effort,
                        &orca_rpc::new_operation_id(),
                    ) {
                        Ok(_) => {
                            rule.rounds_used += 1;
                            rule.resume_at = None;
                            rule.resume_agent = None;
                            rule.resume_model = None;
                            rule.resume_effort = None;
                            rule.last_handled_sig = Some(current_sig);
                            rule.last_event = Some(format!("resumed:{target_agent}"));
                            rule.updated_at = now_ms();
                            if rule.rounds_used >= rule.max_rounds {
                                rule.status = "completed".to_string();
                                rule.enabled = false;
                            } else {
                                rule.status = "armed".to_string();
                            }
                            save_if_current(&rule, seen);
                            let aname = agent_display_name(&target_agent);
                            emit_and_notify(
                                &app,
                                &rule,
                                &format!("تم استئناف المحادثة مع {aname}"),
                                &format!("Resumed conversation with {aname}"),
                                "رجع الحد المتاح والمحادثة كملت تلقائيًا.",
                                "Limit reset confirmed and the conversation resumed automatically.",
                            );
                        }
                        Err(_) => {
                            // Transient send failure — retry in 3 minutes
                            rule.resume_at = Some(now_ms() + STILL_EXHAUSTED_RETRY_MS);
                            rule.updated_at = now_ms();
                            save_if_current(&rule, seen);
                        }
                    }
                    continue;
                }

                // --- Phase 2: Armed — watch for a limit-exhaustion stop ---
                let Ok(page) = orca_rpc::history_page(&sid, 60, 6_000) else {
                    continue;
                };
                if turns::latest_report(&page).phase != TurnPhase::Failed {
                    continue;
                }
                let (_, pending) = sessions::parse_orca_history(&page);
                let current_agent = current_session_agent(&sid, &live_rows, &records, &rule);
                let current_model = current_session_model(&sid);
                let telemetry =
                    inspect_provider_telemetry(&current_agent, current_model.as_deref(), &limits);
                let Some(signal) = detect_limit_stop(&page, !pending.is_empty(), &telemetry) else {
                    continue;
                };

                if rule.last_handled_sig.as_deref() == Some(signal.sig.as_str()) {
                    continue;
                }

                if rule.rounds_used >= rule.max_rounds {
                    rule.status = "stopped".to_string();
                    rule.enabled = false;
                    rule.last_handled_sig = Some(signal.sig);
                    rule.last_event = Some("max_rounds".to_string());
                    rule.updated_at = now_ms();
                    save_if_current(&rule, seen);
                    emit_and_notify(
                        &app,
                        &rule,
                        "توقف الإكمال التلقائي",
                        "Auto-continue paused",
                        "تم الوصول للحد الأقصى لعدد المحاولات التلقائية.",
                        "Maximum automatic continuation rounds reached.",
                    );
                    continue;
                }

                // This rule takes over from Orca's own "continue after reset", or both would send
                orca_rpc::cancel_limit_continue(&sid, &page);

                // Force-refresh limits once right when a limit stop is detected so we get the exact fresh reset time
                let fresh_accounts = get_accounts(true);
                let fresh_limits =
                    build_dynamic_limits(&fresh_accounts, &installed_rows, true, &user_prefs);

                // Determine the alternate agent (for "handoff" and "smart" modes)
                let alternate: Option<(String, Option<String>, Option<String>)> =
                    if rule.mode == "handoff" || rule.mode == "smart" {
                        if let Some(ref backup) = rule.backup_agent {
                            if backup != &current_agent {
                                Some((
                                    backup.clone(),
                                    rule.backup_model.clone(),
                                    rule.backup_effort.clone(),
                                ))
                            } else if rule.mode == "smart" && rule.primary_agent != current_agent {
                                Some((
                                    rule.primary_agent.clone(),
                                    rule.primary_model.clone(),
                                    rule.primary_effort.clone(),
                                ))
                            } else {
                                None
                            }
                        } else {
                            None
                        }
                    } else {
                        None
                    };

                // Try immediate handoff when in "handoff" or "smart" mode and alternate is ready
                if let Some((ref alt_agent, ref alt_model, ref alt_effort)) = alternate {
                    if is_agent_ready_for_handoff(
                        alt_agent,
                        alt_model.as_deref(),
                        &fresh_accounts,
                        &installed_rows,
                        &fresh_limits,
                    ) {
                        let msg = continuation_text(&rule, Some((&current_agent, alt_agent)));
                        if !is_current(&rule, seen) {
                            continue;
                        }
                        if sessions::send_orca_message(
                            &format!("orca:{sid}"),
                            &msg,
                            Some(alt_agent),
                            alt_model.as_deref(),
                            alt_effort.as_deref(),
                            &orca_rpc::new_operation_id(),
                        )
                        .is_ok()
                        {
                            rule.rounds_used += 1;
                            rule.last_handled_sig = Some(signal.sig);
                            rule.last_event = Some(format!("handed_off:{alt_agent}"));
                            rule.updated_at = now_ms();
                            if rule.mode == "handoff" || rule.rounds_used >= rule.max_rounds {
                                rule.status = "completed".to_string();
                                rule.enabled = false;
                            } else {
                                rule.status = "armed".to_string();
                            }
                            save_if_current(&rule, seen);
                            let from_name = agent_display_name(&current_agent);
                            let to_name = agent_display_name(alt_agent);
                            emit_and_notify(
                                &app,
                                &rule,
                                &format!("تم نقل المحادثة إلى {to_name}"),
                                &format!("Handed off to {to_name}"),
                                &format!("انتهى حد {from_name} وتم إكمال المحادثة تلقائيًا مع {to_name}."),
                                &format!("{from_name} hit its limit; continuing automatically with {to_name}."),
                            );
                            continue;
                        }
                    }
                }

                // Pure handoff mode couldn't hand off
                if rule.mode == "handoff" {
                    rule.status = "stopped".to_string();
                    rule.enabled = false;
                    rule.last_handled_sig = Some(signal.sig);
                    rule.last_event = Some("backup_unavailable".to_string());
                    rule.updated_at = now_ms();
                    save_if_current(&rule, seen);
                    emit_and_notify(
                        &app,
                        &rule,
                        "تعذر النقل للوكيل البديل",
                        "Auto-handoff paused",
                        "الوكيل البديل غير متاح أو حده منتهي حاليًا.",
                        "Backup agent is unavailable or also at its limit.",
                    );
                    continue;
                }

                // "wait" or "smart" fallback: pick whichever candidate resets soonest!
                let mut candidates: Vec<(String, Option<String>, Option<String>, Option<i64>)> =
                    Vec::new();
                let cur_tel = inspect_provider_telemetry(
                    &current_agent,
                    current_model.as_deref(),
                    &fresh_limits,
                );
                let cur_reset = signal.resets_at.or(cur_tel.resets_at);
                candidates.push((
                    current_agent.clone(),
                    current_model.clone(),
                    None,
                    cur_reset,
                ));

                if rule.mode == "smart" {
                    if let Some((alt_agent, alt_model, alt_effort)) = alternate {
                        let alt_installed = installed_rows
                            .iter()
                            .any(|r| r.get("id").and_then(|v| v.as_str()) == Some(alt_agent.as_str()));
                        let alt_signin_bad =
                            alt_agent == "claude" && claude_needs_signin(&fresh_accounts);
                        if alt_installed && !alt_signin_bad {
                            let alt_tel = inspect_provider_telemetry(
                                &alt_agent,
                                alt_model.as_deref(),
                                &fresh_limits,
                            );
                            candidates.push((alt_agent, alt_model, alt_effort, alt_tel.resets_at));
                        }
                    }
                }

                let best = candidates
                    .into_iter()
                    .min_by_key(|(_, _, _, r)| r.unwrap_or(i64::MAX));

                let (pick_agent, pick_model, pick_effort, pick_reset) = best.unwrap_or((
                    current_agent.clone(),
                    current_model.clone(),
                    None,
                    None,
                ));
                let resume_at = pick_reset
                    .map(|t| t + SAFETY_BUFFER_MS)
                    .unwrap_or_else(|| now_ms() + FALLBACK_RETRY_MS);

                rule.status = "waiting_reset".to_string();
                rule.resume_at = Some(resume_at);
                rule.resume_agent = Some(pick_agent.clone());
                rule.resume_model = pick_model;
                rule.resume_effort = pick_effort;
                rule.last_handled_sig = Some(signal.sig);
                rule.last_event = Some(format!("waiting_reset:{pick_agent}"));
                rule.updated_at = now_ms();
                save_if_current(&rule, seen);

                let aname = agent_display_name(&pick_agent);
                emit_and_notify(
                    &app,
                    &rule,
                    &format!("في انتظار تجديد حد {aname}"),
                    &format!("Waiting for {aname} limit reset"),
                    "هتستأنف المحادثة تلقائيًا فور تجديد الحد.",
                    "Conversation will resume automatically once the limit resets.",
                );
            }
        }
    });
}

/// Handles auto-continue for a native Codex Desktop conversation (`codex:...`) directly via
/// `codex_direct`, without requiring the Orca background engine to be running.
fn process_codex_direct_rule(
    app: &AppHandle,
    mut rule: AutoContinueRule,
    installed_rows: &[Value],
    user_prefs: &prefs::UserPrefs,
    limits: &Value,
) {
    let sid = rule.session_id.clone();
    let seen = rule.updated_at;

    let Ok(info) = crate::codex_direct::inspect_chat(&sid) else {
        return;
    };
    let run = crate::codex_direct::get_run_snapshot(&sid);
    let (_, working, _, _) = crate::codex_direct::effective_status(&sid, &info);
    if working {
        return;
    }

    let run_is_limit = run.as_ref().map_or(false, |r| {
        r.state == "limit" && r.finished_at.unwrap_or(0) >= info.last_updated_ms.saturating_sub(2_000)
    });
    let current_sig = if run_is_limit {
        format!("{}:run{}", info.turn_sig, run.as_ref().map(|r| r.run_seq).unwrap_or(0))
    } else {
        info.turn_sig.clone()
    };

    // --- Phase 1: Waiting for Codex limit reset ---
    if rule.status == "waiting_reset" {
        let Some(target_at) = rule.resume_at else {
            rule.status = "armed".to_string();
            save_if_current(&rule, seen);
            return;
        };
        if now_ms() < target_at {
            return;
        }

        // If the user already continued the conversation manually (rollout moved past the limit stop), disarm cleanly.
        if let Some(ref prev_sig) = rule.last_handled_sig {
            if prev_sig != &current_sig && !info.is_limit_stop && !run_is_limit {
                rule.status = "armed".to_string();
                rule.resume_at = None;
                rule.resume_agent = None;
                rule.resume_model = None;
                rule.resume_effort = None;
                rule.last_handled_sig = Some(current_sig);
                rule.updated_at = now_ms();
                save_if_current(&rule, seen);
                let _ = app.emit("auto-continue-updated", &rule);
                return;
            }
        }

        let fresh_accounts = get_accounts(true);
        let fresh_limits = build_dynamic_limits(&fresh_accounts, installed_rows, true, user_prefs);
        let tel = inspect_provider_telemetry("codex", rule.primary_model.as_deref(), &fresh_limits);
        if tel.available && tel.exhausted {
            let next_at = tel
                .resets_at
                .map(|t| t + SAFETY_BUFFER_MS)
                .unwrap_or_else(|| now_ms() + STILL_EXHAUSTED_RETRY_MS);
            rule.resume_at = Some(next_at);
            rule.updated_at = now_ms();
            save_if_current(&rule, seen);
            let _ = app.emit("auto-continue-updated", &rule);
            return;
        }

        let msg = continuation_text(&rule, None);
        if !is_current(&rule, seen) {
            return;
        }

        match crate::codex_direct::send_direct_message(&sid, &msg, None, None) {
            Ok(_) => {
                rule.rounds_used += 1;
                rule.resume_at = None;
                rule.resume_agent = None;
                rule.resume_model = None;
                rule.resume_effort = None;
                rule.last_handled_sig = Some(current_sig);
                rule.last_event = Some("resumed:codex".to_string());
                rule.updated_at = now_ms();
                if rule.rounds_used >= rule.max_rounds {
                    rule.status = "completed".to_string();
                    rule.enabled = false;
                } else {
                    rule.status = "armed".to_string();
                }
                save_if_current(&rule, seen);
                emit_and_notify(
                    app,
                    &rule,
                    "تم استئناف المحادثة مع Codex",
                    "Resumed conversation with Codex",
                    "رجع الحد المتاح ومحادثة Codex الأصلية كملت تلقائيًا.",
                    "Limit reset confirmed and the Codex conversation resumed automatically.",
                );
            }
            Err(_) => {
                // Codex Desktop busy on another turn, lock still releasing, or transient issue -> retry in 3 min
                rule.resume_at = Some(now_ms() + STILL_EXHAUSTED_RETRY_MS);
                rule.updated_at = now_ms();
                save_if_current(&rule, seen);
            }
        }
        return;
    }

    // --- Phase 2: Armed — watch for a usage-limit stop on this Codex rollout ---
    if !info.is_limit_stop && !run_is_limit {
        return;
    }
    if rule.last_handled_sig.as_deref() == Some(current_sig.as_str()) {
        return;
    }
    if rule.rounds_used >= rule.max_rounds {
        rule.status = "stopped".to_string();
        rule.enabled = false;
        rule.last_handled_sig = Some(current_sig);
        rule.last_event = Some("max_rounds".to_string());
        rule.updated_at = now_ms();
        save_if_current(&rule, seen);
        emit_and_notify(
            app,
            &rule,
            "توقف الإكمال التلقائي",
            "Auto-continue paused",
            "تم الوصول للحد الأقصى لعدد المحاولات التلقائية.",
            "Maximum automatic continuation rounds reached.",
        );
        return;
    }

    let tel = inspect_provider_telemetry("codex", info.model.as_deref(), limits);
    let run_resets = run.as_ref().and_then(|r| r.limit_resets_at);
    let pick_reset = run_resets.or(info.limit_resets_at).or(tel.resets_at);
    let now = now_ms();
    let resume_at = match pick_reset {
        Some(t) if t > now => t + SAFETY_BUFFER_MS,
        Some(_) => {
            if tel.available && tel.exhausted {
                tel.resets_at
                    .map(|t| t + SAFETY_BUFFER_MS)
                    .unwrap_or(now + STILL_EXHAUSTED_RETRY_MS)
            } else {
                now
            }
        }
        None => now + FALLBACK_RETRY_MS,
    };

    rule.status = "waiting_reset".to_string();
    rule.resume_at = Some(resume_at);
    rule.resume_agent = Some("codex".to_string());
    rule.resume_model = None;
    rule.resume_effort = None;
    rule.last_handled_sig = Some(current_sig);
    rule.last_event = Some("waiting_reset:codex".to_string());
    rule.updated_at = now_ms();
    save_if_current(&rule, seen);

    emit_and_notify(
        app,
        &rule,
        "في انتظار تجديد حد Codex",
        "Waiting for Codex limit reset",
        "هتستأنف محادثة Codex الأصلية تلقائيًا فور تجديد الحد.",
        "The Codex conversation will resume automatically once the limit resets.",
    );
}

/// Saves what the watcher decided, unless the user changed or removed the rule in the meantime.
fn save_if_current(rule: &AutoContinueRule, seen: i64) {
    let mut guard = store().write();
    if guard.get(&rule.session_id).map(|r| r.updated_at) == Some(seen) {
        guard.insert(rule.session_id.clone(), rule.clone());
        persist_map(&guard);
    }
}

fn is_current(rule: &AutoContinueRule, seen: i64) -> bool {
    get_rule(&rule.session_id).map_or(false, |r| r.enabled && r.updated_at == seen)
}

fn current_session_agent(
    sid: &str,
    live_rows: &[Value],
    records: &HashMap<String, Value>,
    rule: &AutoContinueRule,
) -> String {
    live_rows
        .iter()
        .find(|r| r.get("orcaSessionId").and_then(|v| v.as_str()) == Some(sid))
        .and_then(|r| r.get("agent").and_then(|v| v.as_str()))
        .or_else(|| {
            records
                .get(sid)
                .and_then(|rec| rec.get("provider").and_then(|v| v.as_str()))
        })
        .unwrap_or(&rule.primary_agent)
        .to_string()
}

fn current_session_model(sid: &str) -> Option<String> {
    orca_rpc::runtime_rpc("agentSession.options", json!({ "sessionId": sid }), 4000)
        .ok()
        .and_then(|o| {
            o.get("current")
                .and_then(|c| c.get("model"))
                .or_else(|| o.get("selectedModel"))
                .or_else(|| o.get("model"))
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string())
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rate_limit_phrase_detection_has_no_false_positives() {
        assert!(text_indicates_rate_limit("You have reached your 5-hour limit. Try again at 3:40 AM."));
        assert!(text_indicates_rate_limit("Error: HTTP 429 Too Many Requests"));
        assert!(text_indicates_rate_limit("RESOURCE_EXHAUSTED: model capacity exhausted"));
        assert!(text_indicates_rate_limit("Usage limit exceeded, resets in 2 hours 15 minutes"));
        assert!(!text_indicates_rate_limit("Task completed successfully. All unit tests passed."));
        assert!(!text_indicates_rate_limit("Error: file not found in workspace"));
        assert!(!text_indicates_rate_limit("Compilation failed due to syntax error"));
    }

    #[test]
    fn only_a_turn_that_failed_on_a_limit_triggers_auto_continue() {
        let calm = ProviderTelemetry { available: true, exhausted: false, resets_at: None };
        let out = ProviderTelemetry { available: true, exhausted: true, resets_at: None };
        let page = turns::tests::page;
        let failure = json!({
            "itemId": "f1",
            "body": {
                "kind": "status", "tone": "warning", "text": "Usage limit reached",
                "failure": { "kind": "usageLimitReached", "usageLimit": { "resetsAt": 99 } }
            }
        });
        let hit = detect_limit_stop(&page("completed", Some("failure"), vec![failure.clone()]), false, &calm);
        assert_eq!(hit.unwrap().resets_at, Some(99));
        // Stopped by the user while the quota happens to be empty
        assert!(detect_limit_stop(&page("interrupted", Some("cancellation"), vec![]), false, &out).is_none());
        // A normal answer about rate limits
        let talk = turns::tests::assistant("a1", "The rate limit is 100 requests, resets in 1 hour");
        assert!(detect_limit_stop(&page("completed", Some("success"), vec![talk]), false, &out).is_none());
        // Failed for another reason
        assert!(detect_limit_stop(&page("completed", Some("failure"), vec![]), false, &calm).is_none());
        assert!(detect_limit_stop(&page("completed", Some("failure"), vec![failure]), true, &calm).is_none());
    }

    #[test]
    fn retry_delay_parser_extracts_hours_and_minutes() {
        assert_eq!(
            parse_retry_delay_ms("Rate limit hit, try again in 2 hours 30 minutes"),
            Some((2 * 3600 + 30 * 60) * 1000)
        );
        assert_eq!(
            parse_retry_delay_ms("Please retry after 15 mins"),
            Some(15 * 60 * 1000)
        );
        assert_eq!(parse_retry_delay_ms("No duration here"), None);
    }

    #[test]
    fn a_full_limit_whose_reset_has_passed_is_not_exhausted() {
        let limits = |resets: i64| {
            json!({ "providers": [{ "id": "claude", "available": true, "stale": true, "session": null,
                "weekly": { "usedPercent": 100.0, "resetsAt": resets } }] })
        };
        assert!(inspect_provider_telemetry("claude", None, &limits(now_ms() + 60_000)).exhausted);
        assert!(!inspect_provider_telemetry("claude", None, &limits(now_ms() - 60_000)).exhausted);
    }

    #[test]
    fn exhausted_window_picks_exhausted_reset_time() {
        let now = now_ms();
        let five_h = now + 3_600_000;
        let weekly = now + 5 * 86_400_000;
        let limits = json!({
            "providers": [{
                "id": "codex",
                "available": true,
                "session": { "usedPercent": 100.0, "resetsAt": five_h },
                "weekly": { "usedPercent": 35.0, "resetsAt": weekly }
            }]
        });
        let tel = inspect_provider_telemetry("codex", None, &limits);
        assert!(tel.available);
        assert!(tel.exhausted);
        assert_eq!(tel.resets_at, Some(five_h));
    }

    #[test]
    fn direct_codex_rule_rejects_traversal_and_invalid_paths() {
        let bad = AutoContinueInput {
            id: "codex:../../secret.jsonl".to_string(),
            enabled: true,
            mode: "smart".to_string(),
            backup_agent: Some("claude".to_string()),
            backup_model: None,
            backup_effort: None,
            prompt: Some("كمّل".to_string()),
            keep_awake: Some(true),
            max_rounds: Some(2),
        };
        assert!(save_rule(bad).is_err());
    }
}
