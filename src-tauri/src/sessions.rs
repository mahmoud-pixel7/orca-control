use crate::limits::{agent_display_name, agent_monogram, claude_needs_signin};
use crate::orca_control::{get_accounts, get_installed_agents, get_status};
use crate::orca_rpc::{self, cache_get_or_load, now_ms, truncate_clean};
use crate::paths;
use crate::sqlite_win::{SqlParam, SqliteConn};
use regex::Regex;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, UNIX_EPOCH};

// ---------------------------------------------------------------------------
// Agent Model Catalogs (Models + Efforts per Agent, incl. OpenCode enrichment)
// ---------------------------------------------------------------------------

struct OpenCodeConfigMeta {
    default_model: Option<String>,
    custom_providers: Vec<String>,
    reasoning_models: HashSet<String>,
}

fn read_opencode_config_meta() -> OpenCodeConfigMeta {
    let mut meta = OpenCodeConfigMeta {
        default_model: None,
        custom_providers: Vec::new(),
        reasoning_models: HashSet::new(),
    };
    let path = paths::home_dir()
        .join(".config")
        .join("opencode")
        .join("opencode.jsonc");
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return meta;
    };
    // Strip simple full-line // comments so JSONC parses cleanly
    let cleaned: String = raw
        .lines()
        .filter(|l| !l.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n");
    let Ok(val) = serde_json::from_str::<Value>(&cleaned) else {
        return meta;
    };
    if let Some(m) = val.get("model").and_then(|v| v.as_str()) {
        meta.default_model = Some(m.to_string());
    }
    if let Some(provs) = val.get("provider").and_then(|v| v.as_object()) {
        for (prov_id, prov_val) in provs {
            meta.custom_providers.push(prov_id.clone());
            if let Some(models) = prov_val.get("models").and_then(|v| v.as_object()) {
                for (mid, mval) in models {
                    if mval.get("reasoning").and_then(|v| v.as_bool()) == Some(true) {
                        meta.reasoning_models.insert(format!("{prov_id}/{mid}"));
                    }
                }
            }
        }
    }
    meta
}

fn opencode_cli_models_fallback() -> Vec<Value> {
    let Some(bin) = paths::detect_opencode_cli() else {
        return Vec::new();
    };
    let out = std::process::Command::new(bin)
        .arg("models")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .creation_flags(orca_rpc::CREATE_NO_WINDOW)
        .output();
    let Ok(o) = out else {
        return Vec::new();
    };
    let mut list = Vec::new();
    for line in String::from_utf8_lossy(&o.stdout).lines() {
        let id = line.trim();
        if id.is_empty() || !id.contains('/') || id.contains(' ') {
            continue;
        }
        list.push(json!({ "id": id, "label": id, "isDefault": false, "efforts": [], "effortsKnown": false }));
    }
    list
}

fn looks_like_reasoning_model(id: &str) -> bool {
    let low = id.to_ascii_lowercase();
    [
        "opus", "sonnet", "fable", "astra", "sol", "neon", "carbon", "gemini-pro",
        "deepseek", "glm-5", "glm-4.7", "qwen3", "minimax", "kimi", "grok",
        "o3", "o4", "r1", "reason", "think",
    ]
    .iter()
    .any(|kw| low.contains(kw))
}

fn standard_opencode_efforts() -> Vec<Value> {
    vec![
        json!({ "value": "low", "label": "Low" }),
        json!({ "value": "medium", "label": "Medium" }),
        json!({ "value": "high", "label": "High" }),
        json!({ "value": "max", "label": "Max" }),
    ]
}

pub fn get_agent_models(agent_id: &str, force: bool) -> Value {
    let key = format!("models:{agent_id}");
    if !force {
        let cached = cache_get_or_load(&key, Duration::from_secs(180), false, || Value::Null);
        if cached
            .get("models")
            .and_then(|v| v.as_array())
            .map(|a| !a.is_empty())
            .unwrap_or(false)
        {
            return cached;
        }
    }

    let mut raw_models: Vec<Value> = Vec::new();
    // Primary: Orca runtime RPC `agentSession.modelCatalog` (18s timeout for cold ACP session discovery)
    if let Ok(res) =
        orca_rpc::runtime_rpc("agentSession.modelCatalog", json!({ "agent": agent_id }), 18_000)
    {
        if let Some(models) = res.get("models").and_then(|v| v.as_array()) {
            raw_models = models.clone();
        }
    }
    // Fallback 1: `orca agent models --agent <id> --json`
    if raw_models.is_empty() {
        if let Ok(res) = orca_rpc::run_orca_json(
            &[
                "agent".into(),
                "models".into(),
                "--agent".into(),
                agent_id.to_string(),
                "--json".into(),
            ],
            14,
        )
        .and_then(orca_rpc::unwrap_cli_result)
        {
            if let Some(models) = res.get("models").and_then(|v| v.as_array()) {
                raw_models = models.clone();
            }
        }
    }
    // Fallback 2 (for OpenCode): direct `opencode-cli.exe models`
    if raw_models.is_empty() && (agent_id == "opencode2" || agent_id == "opencode") {
        raw_models = opencode_cli_models_fallback();
    }

    let normalized = normalize_model_list(agent_id, &raw_models);
    if !raw_models.is_empty() {
        let _ = cache_get_or_load(&key, Duration::from_secs(180), true, || normalized.clone());
    }
    normalized
}

fn normalize_model_list(agent_id: &str, models: &[Value]) -> Value {
    let is_opencode = agent_id == "opencode2" || agent_id == "opencode";
    let oc_meta = if is_opencode {
        Some(read_opencode_config_meta())
    } else {
        None
    };

    let mut out = Vec::new();
    for m in models {
        let Some(id) = m.get("id").and_then(|v| v.as_str()) else {
            continue;
        };
        if id.is_empty() {
            continue;
        }
        let raw_label = m
            .get("label")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(id);
        let mut is_default = m
            .get("isDefault")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        if let Some(ref meta) = oc_meta {
            if meta.default_model.as_deref() == Some(id) {
                is_default = true;
            }
        }
        let default_effort = m
            .get("defaultEffort")
            .or_else(|| m.get("declaredDefaultEffort"))
            .and_then(|v| v.as_str());
        let mut efforts = Vec::new();
        if let Some(arr) = m.get("efforts").and_then(|v| v.as_array()) {
            for e in arr {
                if let Some(val) = e.get("value").and_then(|v| v.as_str()) {
                    if val == "default" {
                        continue;
                    }
                    efforts.push(json!({
                        "value": val,
                        "label": e.get("label").and_then(|v| v.as_str()).unwrap_or(val),
                    }));
                }
            }
        }
        let efforts_known = m
            .get("effortsKnown")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        if is_opencode && efforts.is_empty() && !efforts_known {
            let in_cfg = oc_meta
                .as_ref()
                .map(|cm| cm.reasoning_models.contains(id))
                .unwrap_or(false);
            if in_cfg || looks_like_reasoning_model(id) {
                efforts = standard_opencode_efforts();
            }
        }

        let (group, short_label) = if is_opencode {
            if let Some((prov, rest)) = id.split_once('/') {
                let g = match prov {
                    "opencode" => "OpenCode",
                    "openrouter" => "OpenRouter",
                    "nvidia-work" => "Nvidia",
                    "cloudflare" => "Cloudflare",
                    "dahl" => "Dahl",
                    "arena" => "Arena",
                    other => other,
                };
                (Some(g.to_string()), rest.trim_start_matches('~').to_string())
            } else {
                (None, raw_label.to_string())
            }
        } else {
            (None, raw_label.to_string())
        };

        out.push(json!({
            "id": id,
            "label": short_label,
            "group": group,
            "isDefault": is_default,
            "defaultEffort": default_effort,
            "efforts": efforts,
        }));
    }

    // For OpenCode, float default + user's configured/free providers to the top before large catalog lists
    if is_opencode {
        let custom_set: HashSet<String> = oc_meta
            .as_ref()
            .map(|m| m.custom_providers.iter().cloned().collect())
            .unwrap_or_default();
        out.sort_by(|a, b| {
            let rank = |v: &Value| -> (u8, String) {
                let id = v.get("id").and_then(|s| s.as_str()).unwrap_or("");
                let def = v.get("isDefault").and_then(|x| x.as_bool()).unwrap_or(false);
                let prov = id.split('/').next().unwrap_or("");
                let tier = if def {
                    0
                } else if prov == "opencode" {
                    1
                } else if custom_set.contains(prov) {
                    2
                } else if id.starts_with("openrouter/~") {
                    3
                } else {
                    4
                };
                (tier, id.to_ascii_lowercase())
            };
            rank(a).cmp(&rank(b))
        });
    }

    json!({
        "agent": agent_id,
        "models": out,
        "supported": !out.is_empty(),
    })
}

// ---------------------------------------------------------------------------
// Live Orca Sessions & Pending Approvals / Questions
// ---------------------------------------------------------------------------

pub fn load_live_agents() -> (Vec<Value>, Option<String>) {
    match orca_rpc::runtime_rpc("agent.list", json!({}), 5000) {
        Ok(res) => {
            let mut rows = Vec::new();
            if let Some(arr) = res.get("agents").and_then(|v| v.as_array()) {
                for r in arr {
                    if r.get("orcaSessionId").and_then(|v| v.as_str()).is_some() {
                        rows.push(r.clone());
                    }
                }
            }
            (rows, None)
        }
        Err(err) => (Vec::new(), Some(err)),
    }
}

pub fn load_orca_session_records() -> (HashMap<String, Value>, Vec<String>) {
    let mut records = HashMap::new();
    let mut tabs = Vec::new();
    let db = paths::orca_session_db();
    let Ok(con) = SqliteConn::open_readonly(&db) else {
        return (records, tabs);
    };
    if let Ok(rows) = con.query("select session_id, record_json from agent_session_records", &[]) {
        for r in rows {
            if let (Some(sid), Some(js)) = (
                r.first().and_then(|v| v.as_str()),
                r.get(1).and_then(|v| v.as_str()),
            ) {
                if let Ok(val) = serde_json::from_str::<Value>(js) {
                    if val.is_object() {
                        records.insert(sid.to_string(), val);
                    }
                }
            }
        }
    }
    if let Ok(rows) = con.query("select session_id from agent_session_tabs order by position", &[]) {
        for r in rows {
            if let Some(sid) = r.first().and_then(|v| v.as_str()) {
                tabs.push(sid.to_string());
            }
        }
    }
    (records, tabs)
}

fn workspace_from_record(rec: &Value) -> (String, String) {
    let wid = rec
        .get("location")
        .and_then(|l| l.get("workspaceId"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let full = wid.split_once("::").map(|(_, p)| p).unwrap_or(wid);
    (paths::path_label(full), full.to_string())
}

fn live_title(row: &Value, rec: &Value) -> String {
    let candidates = [
        row.get("title").and_then(|v| v.as_str()),
        rec.get("conversationName").and_then(|v| v.as_str()),
        rec.get("providerConversationTitle")
            .and_then(|p| p.get("title"))
            .and_then(|v| v.as_str()),
        rec.get("lastTurn")
            .and_then(|t| t.get("prompt"))
            .and_then(|v| v.as_str()),
    ];
    for c in candidates.into_iter().flatten() {
        let cleaned = truncate_clean(c, 100);
        if !cleaned.is_empty() {
            return cleaned;
        }
    }
    String::new()
}

fn session_agents_used(rec: &Value, extra: &[String], current: &str) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(div) = rec.get("providerSwitchDivider").and_then(|v| v.as_object()) {
        for key in ["fromAgent", "toAgent"] {
            if let Some(a) = div.get(key).and_then(|v| v.as_str()) {
                if !a.is_empty() && !out.iter().any(|x| x == a) {
                    out.push(a.to_string());
                }
            }
        }
    }
    for a in extra {
        if !a.is_empty() && !out.iter().any(|x| x == a) {
            out.push(a.clone());
        }
    }
    if !current.is_empty() && !out.iter().any(|x| x == current) {
        out.push(current.to_string());
    }
    out
}

pub fn load_orca_sessions() -> (Vec<Value>, Option<String>) {
    let (live_rows, live_error) = load_live_agents();
    let mut live_map: HashMap<String, Value> = HashMap::new();
    for r in &live_rows {
        if let Some(sid) = r.get("orcaSessionId").and_then(|v| v.as_str()) {
            live_map.insert(sid.to_string(), r.clone());
        }
    }
    let (records, tabs) = load_orca_session_records();

    let mut ordered_ids = Vec::new();
    let mut seen = HashSet::new();
    for r in &live_rows {
        if let Some(sid) = r.get("orcaSessionId").and_then(|v| v.as_str()) {
            if seen.insert(sid.to_string()) {
                ordered_ids.push(sid.to_string());
            }
        }
    }
    for sid in &tabs {
        if records.contains_key(sid) && seen.insert(sid.clone()) {
            ordered_ids.push(sid.clone());
        }
    }
    for (sid, rec) in &records {
        if seen.contains(sid) {
            continue;
        }
        let has_content = rec.get("conversationName").and_then(|v| v.as_str()).is_some()
            || rec
                .get("providerConversationTitle")
                .and_then(|p| p.get("title"))
                .and_then(|v| v.as_str())
                .is_some()
            || rec
                .get("lastTurn")
                .and_then(|t| t.get("prompt").or_else(|| t.get("reply")))
                .and_then(|v| v.as_str())
                .is_some();
        if has_content && seen.insert(sid.clone()) {
            ordered_ids.push(sid.clone());
        }
    }

    let mut items = Vec::new();
    for sid in ordered_ids {
        let row = live_map.get(&sid).cloned().unwrap_or_else(|| json!({}));
        let rec = records.get(&sid).cloned().unwrap_or_else(|| json!({}));
        let agent = row
            .get("agent")
            .or_else(|| rec.get("provider"))
            .and_then(|v| v.as_str())
            .unwrap_or("codex")
            .to_string();
        let mut updated = row
            .get("updatedAt")
            .or_else(|| rec.get("updatedAt"))
            .or_else(|| rec.get("createdAt"))
            .and_then(|v| v.as_i64())
            .unwrap_or(0);
        if let Some(at) = rec
            .get("lastTurn")
            .and_then(|t| t.get("at"))
            .and_then(|v| v.as_i64())
        {
            updated = updated.max(at);
        }
        let mut state = row
            .get("state")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if state.is_empty() {
            state = if rec.get("lastTurn").is_some() {
                "done".into()
            } else {
                "idle".into()
            };
        }
        let (ws_label, ws_full) = workspace_from_record(&rec);
        let workspace = row
            .get("workspace")
            .or_else(|| row.get("repo"))
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .unwrap_or_else(|| if ws_label.is_empty() { "~".into() } else { ws_label });
        let last_msg = row
            .get("lastAssistantMessage")
            .or_else(|| rec.get("lastTurn").and_then(|t| t.get("reply")))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        items.push(json!({
            "id": format!("orca:{sid}"),
            "sessionId": sid,
            "source": "orca",
            "agent": agent,
            "agentName": agent_display_name(&agent),
            "monogram": agent_monogram(&agent),
            "agentsUsed": session_agents_used(&rec, &[], &agent),
            "live": true,
            "readOnly": false,
            "title": live_title(&row, &rec),
            "updatedAt": updated,
            "workspace": workspace,
            "workspacePath": ws_full,
            "state": state,
            "lastMessage": truncate_clean(last_msg, 160),
        }));
    }

    items.sort_by(|a, b| {
        let a_work = a.get("state").and_then(|v| v.as_str()) == Some("working");
        let b_work = b.get("state").and_then(|v| v.as_str()) == Some("working");
        b_work.cmp(&a_work).then_with(|| {
            let ua = a.get("updatedAt").and_then(|v| v.as_i64()).unwrap_or(0);
            let ub = b.get("updatedAt").and_then(|v| v.as_i64()).unwrap_or(0);
            ub.cmp(&ua)
        })
    });

    (items, live_error)
}

/// Parses Orca history items, including messages, agent switches, errors, AND actionable approvals/questions!
pub fn parse_orca_history(page: &Value) -> (Vec<Value>, Vec<Value>) {
    let mut items = Vec::new();
    let mut pending_prompts = Vec::new();

    let actionable_ids: HashSet<String> = page
        .get("actionablePromptIds")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();

    let Some(entries) = page.get("items").and_then(|v| v.as_array()) else {
        return (items, pending_prompts);
    };

    for entry in entries {
        let Some(body) = entry.get("body").and_then(|v| v.as_object()) else {
            continue;
        };
        let kind = body.get("kind").and_then(|v| v.as_str()).unwrap_or("");
        let observed = entry.get("observedAt").and_then(|v| v.as_i64());
        let item_id = entry
            .get("itemId")
            .or_else(|| entry.get("id"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let revision = entry.get("revision").and_then(|v| v.as_i64()).unwrap_or(0);

        match kind {
            "message" => {
                let role = body.get("role").and_then(|v| v.as_str()).unwrap_or("");
                if role != "user" && role != "assistant" {
                    continue;
                }
                let mut texts = Vec::new();
                if let Some(blocks) = body.get("blocks").and_then(|v| v.as_array()) {
                    for b in blocks {
                        if b.get("type").and_then(|v| v.as_str()) == Some("text") {
                            if let Some(t) = b.get("text").and_then(|v| v.as_str()) {
                                if !t.trim().is_empty() {
                                    texts.push(t.to_string());
                                }
                            }
                        }
                    }
                }
                let joined = texts.join("\n\n").trim().to_string();
                if joined.is_empty() {
                    continue;
                }
                items.push(json!({
                    "type": "message",
                    "role": role,
                    "text": joined,
                    "at": observed,
                }));
            }
            "status" => {
                let text = body.get("text").and_then(|v| v.as_str()).unwrap_or("");
                if let Some(sw) = body.get("harnessSwitch").and_then(|v| v.as_object()) {
                    items.push(json!({
                        "type": "switch",
                        "text": text,
                        "from": sw.get("fromAgent").and_then(|v| v.as_str()),
                        "to": sw.get("toAgent").and_then(|v| v.as_str()),
                        "at": observed,
                    }));
                } else if !text.trim().is_empty() {
                    items.push(json!({
                        "type": "note",
                        "tone": "",
                        "text": text.trim(),
                        "at": observed,
                    }));
                }
            }
            "error" | "notice" => {
                let text = body
                    .get("text")
                    .or_else(|| body.get("message"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim();
                if !text.is_empty() {
                    items.push(json!({
                        "type": "note",
                        "tone": if kind == "error" { "error" } else { "" },
                        "text": text,
                        "at": observed,
                    }));
                }
            }
            "approval" | "question" => {
                let res_state = body
                    .get("resolution")
                    .and_then(|r| r.get("state"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let is_pending = res_state == "pending"
                    || (!item_id.is_empty() && actionable_ids.contains(item_id));
                if is_pending {
                    let mut opts = Vec::new();
                    if let Some(arr) = body.get("options").and_then(|v| v.as_array()) {
                        for o in arr {
                            if let Some(oid) = o.get("id").and_then(|v| v.as_str()) {
                                opts.push(json!({
                                    "id": oid,
                                    "label": o.get("label").and_then(|v| v.as_str()).unwrap_or(oid),
                                    "intent": o.get("intent").and_then(|v| v.as_str()),
                                }));
                            }
                        }
                    }
                    pending_prompts.push(json!({
                        "itemId": item_id,
                        "revision": revision,
                        "kind": kind,
                        "title": body.get("title").and_then(|v| v.as_str()).unwrap_or("Permission requested"),
                        "description": body.get("description").and_then(|v| v.as_str()),
                        "toolName": body.get("toolName").and_then(|v| v.as_str()),
                        "detail": body.get("detail"),
                        "options": opts,
                        "at": observed,
                    }));
                }
            }
            _ => {}
        }
    }

    (items, pending_prompts)
}

/// Scans all active/open Orca sessions for pending approvals or questions!
pub fn scan_all_pending_prompts() -> Vec<Value> {
    let (live_rows, err) = load_live_agents();
    if err.is_some() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for row in live_rows.iter().take(16) {
        let Some(sid) = row.get("orcaSessionId").and_then(|v| v.as_str()) else {
            continue;
        };
        let state = row.get("state").and_then(|v| v.as_str()).unwrap_or("");
        // Check sessions that are working, waiting, or updated recently
        let updated = row.get("updatedAt").and_then(|v| v.as_i64()).unwrap_or(0);
        let recent = now_ms() - updated < 30 * 60 * 1000;
        if state != "working" && state != "waiting" && !recent {
            continue;
        }
        let Ok(hist) = orca_rpc::runtime_rpc(
            "agentSession.history",
            json!({ "sessionId": sid, "direction": "tail", "limit": 20 }),
            3500,
        ) else {
            continue;
        };
        let page = hist.get("page").unwrap_or(&Value::Null);
        let has_actionable = page
            .get("actionablePromptIds")
            .and_then(|v| v.as_array())
            .map(|a| !a.is_empty())
            .unwrap_or(false);
        if !has_actionable {
            continue;
        }
        let (_, prompts) = parse_orca_history(page);
        let agent = row.get("agent").and_then(|v| v.as_str()).unwrap_or("codex");
        let title = row.get("title").and_then(|v| v.as_str()).unwrap_or("");
        for mut p in prompts {
            if let Some(obj) = p.as_object_mut() {
                obj.insert("sessionId".into(), json!(sid));
                obj.insert("id".into(), json!(format!("orca:{sid}")));
                obj.insert("agent".into(), json!(agent));
                obj.insert("agentName".into(), json!(agent_display_name(agent)));
                obj.insert("sessionTitle".into(), json!(truncate_clean(title, 70)));
            }
            out.push(p);
        }
    }
    out
}

pub fn parse_orca_session_id(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    let sid = trimmed
        .strip_prefix("orca:")
        .ok_or_else(|| "Not a live Orca session".to_string())?
        .trim();
    if sid.len() != 36
        || !sid
            .chars()
            .all(|c| c.is_ascii_hexdigit() || c == '-')
    {
        return Err("Invalid session ID".to_string());
    }
    Ok(sid.to_string())
}

pub fn build_orca_detail(session_id: &str) -> Result<Value, String> {
    let (live_rows, live_error) = load_live_agents();
    let row = live_rows
        .iter()
        .find(|r| r.get("orcaSessionId").and_then(|v| v.as_str()) == Some(session_id))
        .cloned()
        .unwrap_or_else(|| json!({}));
    let (records, tabs) = load_orca_session_records();
    let rec = records
        .get(session_id)
        .cloned()
        .unwrap_or_else(|| json!({}));

    if live_error.is_some() && rec.as_object().map_or(true, |o| o.is_empty()) && !tabs.iter().any(|t| t == session_id) {
        return Err(live_error.unwrap_or_else(|| "ORCA_NOT_RUNNING".to_string()));
    }

    let hist = orca_rpc::runtime_rpc(
        "agentSession.history",
        json!({ "sessionId": session_id, "direction": "tail", "limit": 160 }),
        8000,
    )?;
    let page = hist.get("page").cloned().unwrap_or_else(|| json!({}));
    let (items, pending_prompts) = parse_orca_history(&page);

    let options = orca_rpc::runtime_rpc(
        "agentSession.options",
        json!({ "sessionId": session_id }),
        6000,
    )
    .unwrap_or_else(|_| json!({}));

    let working = page
        .get("working")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let latest_turn = page.get("latestTurn").unwrap_or(&Value::Null);
    let turn_state = latest_turn
        .get("state")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let state = if !pending_prompts.is_empty() {
        "waiting".to_string()
    } else if working {
        "working".to_string()
    } else if turn_state == "failed" || turn_state == "error" {
        "error".to_string()
    } else {
        let s = row.get("state").and_then(|v| v.as_str()).unwrap_or("");
        if s.is_empty() || (s == "done" && items.is_empty() && rec.get("lastTurn").is_none()) {
            if items.is_empty() && rec.get("lastTurn").is_none() {
                "idle".into()
            } else {
                "done".into()
            }
        } else {
            s.to_string()
        }
    };

    let agent = row
        .get("agent")
        .or_else(|| rec.get("provider"))
        .and_then(|v| v.as_str())
        .unwrap_or("codex")
        .to_string();

    let mut switch_agents = Vec::new();
    for it in &items {
        if it.get("type").and_then(|v| v.as_str()) == Some("switch") {
            if let Some(f) = it.get("from").and_then(|v| v.as_str()) {
                switch_agents.push(f.to_string());
            }
            if let Some(t) = it.get("to").and_then(|v| v.as_str()) {
                switch_agents.push(t.to_string());
            }
        }
    }
    let agents_used = session_agents_used(&rec, &switch_agents, &agent);

    let mut title = live_title(&row, &rec);
    if title.is_empty() {
        if let Some(first_u) = items
            .iter()
            .find(|it| it.get("role").and_then(|v| v.as_str()) == Some("user"))
            .and_then(|it| it.get("text").and_then(|v| v.as_str()))
        {
            title = truncate_clean(first_u, 90);
        }
    }

    let mut updated = row
        .get("updatedAt")
        .or_else(|| rec.get("updatedAt"))
        .or_else(|| rec.get("createdAt"))
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    if let Some(at) = rec
        .get("lastTurn")
        .and_then(|t| t.get("at"))
        .and_then(|v| v.as_i64())
    {
        updated = updated.max(at);
    }
    if let Some(at) = items
        .last()
        .and_then(|it| it.get("at"))
        .and_then(|v| v.as_i64())
    {
        updated = updated.max(at);
    }

    let (ws_label, ws_full) = workspace_from_record(&rec);
    let workspace = row
        .get("workspace")
        .or_else(|| row.get("repo"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .unwrap_or_else(|| if ws_label.is_empty() { "~".into() } else { ws_label });

    let current_opts = options.get("current").unwrap_or(&Value::Null);
    let current_model = current_opts
        .get("model")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let current_effort = current_opts
        .get("effort")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let permission_mode = current_opts
        .get("permissionMode")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());

    let context_usage = options
        .get("contextUsage")
        .and_then(|c| c.get("current"))
        .and_then(|c| c.get("used"))
        .and_then(|u| {
            let used = u.get("usedTokens").and_then(|v| v.as_i64())?;
            let win = u.get("windowTokens").and_then(|v| v.as_i64())?;
            if win <= 0 {
                return None;
            }
            let pct = u
                .get("percentage")
                .and_then(|v| v.as_f64())
                .unwrap_or_else(|| (100.0 * used as f64 / win as f64).round());
            Some(json!({
                "usedTokens": used,
                "windowTokens": win,
                "percentage": pct,
            }))
        });

    Ok(json!({
        "id": format!("orca:{session_id}"),
        "sessionId": session_id,
        "source": "orca",
        "agent": agent,
        "agentName": agent_display_name(&agent),
        "monogram": agent_monogram(&agent),
        "agentsUsed": agents_used,
        "live": true,
        "readOnly": false,
        "title": title,
        "updatedAt": updated,
        "workspace": workspace,
        "workspacePath": ws_full,
        "state": state,
        "working": working,
        "model": current_model,
        "effort": current_effort,
        "permissionMode": permission_mode,
        "contextUsage": context_usage,
        "items": items,
        "pendingPrompts": pending_prompts,
    }))
}

pub fn launch_orca_session(
    agent: &str,
    workspace: Option<&str>,
    prompt: &str,
    model: Option<&str>,
    effort: Option<&str>,
) -> Result<Value, String> {
    let prompt_clean = prompt.trim();
    if prompt_clean.is_empty() {
        return Err("EMPTY_PROMPT".to_string());
    }
    let status = get_status(false);
    if status.get("running").and_then(|v| v.as_bool()) != Some(true) {
        return Err("ORCA_NOT_RUNNING".to_string());
    }
    let accounts = get_accounts(false);
    if agent == "claude" && claude_needs_signin(&accounts) {
        return Err("CLAUDE_SIGNIN_REQUIRED".to_string());
    }

    let ws_path = match workspace.filter(|s| !s.trim().is_empty()) {
        Some(w) => paths::expand_workspace_path(w),
        None => paths::home_dir(),
    };
    let ws_arg = format!("path:{}", ws_path.to_string_lossy());

    let model_clean = model.map(|s| s.trim()).filter(|s| !s.is_empty());
    let effort_clean = effort.map(|s| s.trim()).filter(|s| !s.is_empty());
    let needs_post_launch_options = (agent == "opencode2" || agent == "opencode")
        && (model_clean.is_some() || effort_clean.is_some());

    let sid: String = if needs_post_launch_options {
        // OpenCode sets model & effort via session options after launch, then receives the first prompt
        let create_args = vec![
            "agent".into(),
            "launch".into(),
            "--agent".into(),
            agent.to_string(),
            "--worktree".into(),
            ws_arg.clone(),
            "--surface".into(),
            "chat".into(),
            "--json".into(),
        ];
        let res = orca_rpc::run_orca_json(&create_args, 35).and_then(orca_rpc::unwrap_cli_result)?;
        let created_sid = res
            .get("outcome")
            .and_then(|o| o.get("sessionId"))
            .and_then(|v| v.as_str())
            .ok_or_else(|| "Orca did not return a session ID".to_string())?
            .to_string();
        if let Some(m) = model_clean {
            let _ = orca_rpc::set_session_option(&created_sid, "model", json!(m));
        }
        if let Some(e) = effort_clean {
            let _ = orca_rpc::set_session_option(&created_sid, "effort", json!(e));
        }
        let _ = orca_rpc::run_orca_json(
            &[
                "agent".into(),
                "send".into(),
                "--id".into(),
                format!("orca_session_id:{created_sid}"),
                "--text".into(),
                prompt_clean.to_string(),
                "--json".into(),
            ],
            30,
        )
        .and_then(orca_rpc::unwrap_cli_result)?;
        created_sid
    } else {
        let mut args = vec![
            "agent".into(),
            "launch".into(),
            "--agent".into(),
            agent.to_string(),
            "--worktree".into(),
            ws_arg.clone(),
            "--surface".into(),
            "chat".into(),
            "--prompt".into(),
            prompt_clean.to_string(),
        ];
        if let Some(m) = model_clean {
            args.push("--model".into());
            args.push(m.to_string());
            if let Some(e) = effort_clean {
                args.push("--effort".into());
                args.push(e.to_string());
            }
        }
        args.push("--json".into());

        let res = orca_rpc::run_orca_json(&args, 35).and_then(orca_rpc::unwrap_cli_result)?;
        res.get("outcome")
            .and_then(|o| o.get("sessionId"))
            .and_then(|v| v.as_str())
            .ok_or_else(|| {
                let detail = res
                    .get("receipt")
                    .and_then(|r| r.get("detail"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("Orca did not return a session ID");
                detail.to_string()
            })?
            .to_string()
    };

    crate::prefs::remember_workspace(&ws_path.to_string_lossy());
    Ok(json!({
        "ok": true,
        "id": format!("orca:{sid}"),
        "sessionId": sid,
        "agent": agent,
        "workspace": paths::path_label(&ws_path.to_string_lossy()),
        "workspacePath": ws_path.to_string_lossy().to_string(),
    }))
}

pub fn send_orca_message(
    raw_id: &str,
    text: &str,
    target_agent: Option<&str>,
    model: Option<&str>,
    effort: Option<&str>,
) -> Result<Value, String> {
    let sid = parse_orca_session_id(raw_id)?;
    let text_clean = text.trim();
    if text_clean.is_empty() {
        return Err("EMPTY_PROMPT".to_string());
    }
    let status = get_status(false);
    if status.get("running").and_then(|v| v.as_bool()) != Some(true) {
        return Err("ORCA_NOT_RUNNING".to_string());
    }
    let accounts = get_accounts(false);

    let (live_rows, _) = load_live_agents();
    let row = live_rows
        .iter()
        .find(|r| r.get("orcaSessionId").and_then(|v| v.as_str()) == Some(sid.as_str()));
    let (records, _) = load_orca_session_records();
    let rec = records.get(&sid);
    let current_agent = row
        .and_then(|r| r.get("agent"))
        .or_else(|| rec.and_then(|r| r.get("provider")))
        .and_then(|v| v.as_str())
        .unwrap_or("codex")
        .to_string();

    let desired_agent = target_agent
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&current_agent);

    if desired_agent == "claude" && claude_needs_signin(&accounts) {
        return Err("CLAUDE_SIGNIN_REQUIRED".to_string());
    }

    let switching = desired_agent != current_agent;
    if switching {
        let _ = orca_rpc::set_target_selection(&sid, desired_agent, model, effort)?;
    } else {
        // Apply model/effort changes to the active session when selected
        if let Some(m) = model.filter(|s| !s.trim().is_empty()) {
            let _ = orca_rpc::set_session_option(&sid, "model", json!(m.trim()));
        }
        if let Some(e) = effort.filter(|s| !s.trim().is_empty()) {
            let _ = orca_rpc::set_session_option(&sid, "effort", json!(e.trim()));
        }
    }

    let res = orca_rpc::run_orca_json(
        &[
            "agent".into(),
            "send".into(),
            "--id".into(),
            format!("orca_session_id:{sid}"),
            "--text".into(),
            text_clean.to_string(),
            "--json".into(),
        ],
        30,
    )
    .and_then(orca_rpc::unwrap_cli_result)?;

    Ok(json!({
        "ok": true,
        "id": format!("orca:{sid}"),
        "sessionId": sid,
        "agent": desired_agent,
        "switchedFrom": if switching { json!(current_agent) } else { Value::Null },
        "status": res.get("status"),
    }))
}

// ---------------------------------------------------------------------------
// Read-only Local Archives (Codex / Claude / OpenCode / Antigravity)
// ---------------------------------------------------------------------------

fn file_mtime_ms(path: &Path) -> i64 {
    path.metadata()
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or_else(now_ms)
}

fn read_head_lines(path: &Path, max_bytes: usize) -> Vec<String> {
    let Ok(mut f) = File::open(path) else {
        return Vec::new();
    };
    let mut buf = vec![0u8; max_bytes];
    let Ok(n) = f.read(&mut buf) else {
        return Vec::new();
    };
    buf.truncate(n);
    let text = String::from_utf8_lossy(&buf);
    let mut lines: Vec<String> = text.lines().map(|l| l.to_string()).collect();
    if n >= max_bytes && !text.ends_with('\n') && !lines.is_empty() {
        lines.pop();
    }
    lines
}

fn read_tail_lines(path: &Path, max_bytes: u64) -> Vec<String> {
    let Ok(mut f) = File::open(path) else {
        return Vec::new();
    };
    let size = f.metadata().map(|m| m.len()).unwrap_or(0);
    if size > max_bytes {
        let _ = f.seek(SeekFrom::Start(size - max_bytes));
    }
    let mut buf = Vec::new();
    if f.read_to_end(&mut buf).is_err() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&buf);
    let mut lines: Vec<String> = text.lines().map(|l| l.to_string()).collect();
    if size > max_bytes && !lines.is_empty() {
        lines.remove(0);
    }
    lines
}

fn content_text(val: Option<&Value>) -> String {
    match val {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(arr)) => {
            let mut parts = Vec::new();
            for item in arr {
                let kind = item.get("type").and_then(|v| v.as_str()).unwrap_or("");
                if matches!(kind, "input_text" | "output_text" | "text") {
                    if let Some(t) = item.get("text").and_then(|v| v.as_str()) {
                        if !t.trim().is_empty() {
                            parts.push(t.to_string());
                        }
                    }
                }
            }
            parts.join("\n")
        }
        _ => String::new(),
    }
}

fn is_real_prompt(text: &str) -> bool {
    let v = text.trim();
    if v.len() < 2 {
        return false;
    }
    let low = v.to_ascii_lowercase();
    let skip_prefixes = [
        "# agents.md",
        "<environment_context>",
        "<user_instructions>",
        "# instructions",
        "<permissions instructions>",
        "<collaboration_mode>",
    ];
    if skip_prefixes.iter().any(|p| low.starts_with(p)) {
        return false;
    }
    if low.chars().take(200).collect::<String>().contains("<environment_context>") {
        return false;
    }
    true
}

fn clean_prompt_title(text: &str) -> String {
    let s = text
        .trim()
        .trim_start_matches('>')
        .trim_start_matches('-')
        .trim_start_matches('*')
        .trim();
    truncate_clean(s, 100)
}

fn collect_recent_jsonl_in(dir: &Path, limit: usize) -> Vec<PathBuf> {
    if !dir.is_dir() {
        return Vec::new();
    }
    let mut files = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(cur) = stack.pop() {
        if let Ok(entries) = std::fs::read_dir(&cur) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_dir() {
                    stack.push(p);
                } else if p.extension().and_then(|e| e.to_str()) == Some("jsonl") {
                    files.push((file_mtime_ms(&p), p));
                }
            }
        }
    }
    files.sort_by(|a, b| b.0.cmp(&a.0));
    files.into_iter().take(limit).map(|(_, p)| p).collect()
}

fn load_codex_archives() -> Vec<Value> {
    let base = paths::codex_sessions_dir();
    let mut items = Vec::new();
    for path in collect_recent_jsonl_in(&base, 18) {
        let mut title = String::new();
        let mut cwd = String::new();
        let mut last_seen = file_mtime_ms(&path);

        for line in read_head_lines(&path, 900_000) {
            let Ok(obj) = serde_json::from_str::<Value>(line.trim()) else {
                continue;
            };
            let t = obj.get("type").and_then(|v| v.as_str()).unwrap_or("");
            let payload = obj.get("payload").unwrap_or(&Value::Null);
            if t == "session_meta" {
                if let Some(c) = payload.get("cwd").and_then(|v| v.as_str()) {
                    cwd = c.to_string();
                }
            } else if t == "response_item"
                && payload.get("type").and_then(|v| v.as_str()) == Some("message")
                && payload.get("role").and_then(|v| v.as_str()) == Some("user")
            {
                let txt = content_text(payload.get("content"));
                if is_real_prompt(&txt) {
                    title = clean_prompt_title(&txt);
                    break;
                }
            }
        }
        for line in read_tail_lines(&path, 500_000) {
            if let Ok(obj) = serde_json::from_str::<Value>(line.trim()) {
                if let Some(ts) = obj
                    .get("timestamp")
                    .and_then(|v| v.as_str())
                    .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                    .map(|d| d.timestamp_millis())
                {
                    last_seen = last_seen.max(ts);
                }
            }
        }
        if title.is_empty() {
            title = path
                .file_stem()
                .map(|s| s.to_string_lossy().replace("rollout-", ""))
                .unwrap_or_else(|| "Codex".into());
        }
        let rel = path
            .strip_prefix(&base)
            .map(|r| r.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|_| path.file_name().unwrap_or_default().to_string_lossy().to_string());
        items.push(json!({
            "id": format!("codex:{rel}"),
            "source": "codex",
            "agent": "codex",
            "agentName": "Codex",
            "monogram": "CX",
            "live": false,
            "readOnly": true,
            "title": title,
            "updatedAt": last_seen,
            "workspace": paths::path_label(&cwd),
            "workspacePath": cwd,
            "state": "archive",
        }));
    }
    items
}

fn claude_project_label(path: &Path) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"-Downloads-(.+)$").unwrap());
    let name = path
        .parent()
        .and_then(|p| p.file_name())
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let cleaned = re
        .captures(&name)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_string())
        .unwrap_or(name);
    cleaned.replace('-', " ").trim().to_string()
}

fn load_claude_archives() -> Vec<Value> {
    let base = paths::claude_projects_dir();
    let mut items = Vec::new();
    for path in collect_recent_jsonl_in(&base, 18) {
        let mut title = String::new();
        let mut first_prompt = String::new();
        let mut last_prompt = String::new();
        let last_seen = file_mtime_ms(&path);

        for line in read_head_lines(&path, 800_000) {
            let Ok(obj) = serde_json::from_str::<Value>(line.trim()) else {
                continue;
            };
            match obj.get("type").and_then(|v| v.as_str()).unwrap_or("") {
                "custom-title" => {
                    if let Some(t) = obj.get("customTitle").and_then(|v| v.as_str()) {
                        if !t.trim().is_empty() {
                            title = truncate_clean(t, 100);
                        }
                    }
                }
                "last-prompt" => {
                    if let Some(t) = obj.get("lastPrompt").and_then(|v| v.as_str()) {
                        if !t.trim().is_empty() {
                            last_prompt = t.to_string();
                        }
                    }
                }
                "user"
                    if first_prompt.is_empty()
                        && obj.get("isMeta").and_then(|v| v.as_bool()) != Some(true)
                        && obj.get("isSidechain").and_then(|v| v.as_bool()) != Some(true) =>
                {
                    let txt = content_text(obj.get("message").and_then(|m| m.get("content")));
                    if is_real_prompt(&txt) {
                        first_prompt = txt;
                    }
                }
                _ => {}
            }
        }
        if title.is_empty() {
            title = if !last_prompt.is_empty() {
                clean_prompt_title(&last_prompt)
            } else {
                clean_prompt_title(&first_prompt)
            };
        }
        if title.is_empty() {
            let proj = claude_project_label(&path);
            title = if proj.is_empty() { "Claude".into() } else { proj };
        }
        let mut rel = path
            .strip_prefix(&base)
            .map(|r| r.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        if let Some(s) = rel.strip_suffix(".jsonl") {
            rel = s.to_string();
        }
        items.push(json!({
            "id": format!("claude:{rel}"),
            "source": "claude",
            "agent": "claude",
            "agentName": "Claude",
            "monogram": "CL",
            "live": false,
            "readOnly": true,
            "title": title,
            "updatedAt": last_seen,
            "workspace": claude_project_label(&path),
            "workspacePath": "",
            "state": "archive",
        }));
    }
    items
}

fn load_opencode_archives() -> Vec<Value> {
    let db = paths::opencode_db();
    let Ok(con) = SqliteConn::open_readonly(&db) else {
        return Vec::new();
    };
    let Ok(rows) = con.query(
        "select id, title, time_updated, directory from session_v2 where parent_id is null and time_archived is null order by time_updated desc limit 18",
        &[],
    ) else {
        return Vec::new();
    };
    let mut items = Vec::new();
    for r in rows {
        let id = r.first().and_then(|v| v.as_str()).unwrap_or("");
        if id.is_empty() {
            continue;
        }
        let raw_title = r.get(1).and_then(|v| v.as_str()).unwrap_or("");
        let title = if raw_title.trim().is_empty()
            || raw_title.to_ascii_lowercase().starts_with("new session -")
        {
            "OpenCode".to_string()
        } else {
            truncate_clean(raw_title, 100)
        };
        let updated = r.get(2).and_then(|v| v.as_i64()).unwrap_or(0);
        let dir = r.get(3).and_then(|v| v.as_str()).unwrap_or("");
        items.push(json!({
            "id": format!("opencode:{id}"),
            "source": "opencode",
            "agent": "opencode2",
            "agentName": "OpenCode",
            "monogram": "OC",
            "live": false,
            "readOnly": true,
            "title": title,
            "updatedAt": updated,
            "workspace": paths::path_label(dir),
            "workspacePath": dir,
            "state": "archive",
        }));
    }
    items
}

fn load_antigravity_archives() -> Vec<Value> {
    let db = paths::antigravity_db();
    let Ok(con) = SqliteConn::open_readonly(&db) else {
        return Vec::new();
    };
    let Ok(rows) = con.query(
        "select conversation_id, title, preview, step_count, last_modified_time, workspace_uris, status from conversation_summaries where title != '' and (parent_conversation_id is null or parent_conversation_id = '') order by last_modified_time desc limit 14",
        &[],
    ) else {
        return Vec::new();
    };
    let mut items = Vec::new();
    for r in rows {
        let cid = r.first().and_then(|v| v.as_str()).unwrap_or("");
        if cid.is_empty() {
            continue;
        }
        let title = truncate_clean(r.get(1).and_then(|v| v.as_str()).unwrap_or(""), 100);
        let preview = truncate_clean(r.get(2).and_then(|v| v.as_str()).unwrap_or(""), 160);
        let steps = r.get(3).and_then(|v| v.as_i64()).unwrap_or(0);
        let ts_raw = r.get(4).and_then(|v| v.as_str()).unwrap_or("");
        let updated = chrono::DateTime::parse_from_rfc3339(ts_raw)
            .ok()
            .map(|d| d.timestamp_millis())
            .unwrap_or(0);
        let ws_uris = r.get(5).and_then(|v| v.as_str()).unwrap_or("");
        let ws_raw = serde_json::from_str::<Value>(ws_uris)
            .ok()
            .and_then(|v| v.as_array()?.first()?.as_str().map(|s| s.to_string()))
            .unwrap_or_default();
        let running = r.get(6).and_then(|v| v.as_str()) == Some("CASCADE_RUN_STATUS_RUNNING");
        items.push(json!({
            "id": format!("antigravity:{cid}"),
            "source": "antigravity",
            "agent": "antigravity",
            "agentName": "Antigravity",
            "monogram": "AG",
            "live": false,
            "readOnly": true,
            "title": title,
            "updatedAt": updated,
            "workspace": paths::path_label(&ws_raw),
            "workspacePath": ws_raw,
            "lastMessage": preview,
            "stepCount": steps,
            "running": running,
            "state": if running { "working" } else { "archive" },
        }));
    }
    items
}

pub fn get_archives(force: bool) -> Value {
    cache_get_or_load("archives:all", Duration::from_secs(30), force, || {
        let mut items = Vec::new();
        items.extend(load_codex_archives());
        items.extend(load_claude_archives());
        items.extend(load_opencode_archives());
        items.extend(load_antigravity_archives());
        items.sort_by(|a, b| {
            let ua = a.get("updatedAt").and_then(|v| v.as_i64()).unwrap_or(0);
            let ub = b.get("updatedAt").and_then(|v| v.as_i64()).unwrap_or(0);
            ub.cmp(&ua)
        });
        json!({ "items": items })
    })
}

/// Returns combined deduplicated list: Rooms + Live Orca Sessions + Archives (skipping archive duplicates of live Orca sessions!).
pub fn get_all_sessions(force: bool) -> Value {
    let (orca_items, orca_error) = load_orca_sessions();
    let rooms = crate::rooms::list_rooms_summary();
    let arch_val = get_archives(force);
    let arch_raw = arch_val
        .get("items")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    // Deduplicate archive items that mirror an already-listed live Orca session
    let live_sigs: Vec<(String, i64)> = orca_items
        .iter()
        .map(|it| {
            let t = it
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_lowercase();
            let u = it.get("updatedAt").and_then(|v| v.as_i64()).unwrap_or(0);
            (t, u)
        })
        .collect();

    let mut deduped_arch = Vec::new();
    for item in arch_raw {
        let title = item
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_lowercase();
        let upd = item.get("updatedAt").and_then(|v| v.as_i64()).unwrap_or(0);
        let is_dup = !title.is_empty()
            && live_sigs
                .iter()
                .any(|(lt, lu)| lt == &title && (lu - upd).abs() < 120_000);
        if !is_dup {
            deduped_arch.push(item);
        }
    }

    let mut combined = Vec::new();
    combined.extend(rooms);
    combined.extend(orca_items);
    combined.extend(deduped_arch);

    json!({
        "generatedAt": now_ms(),
        "items": combined,
        "orcaError": orca_error,
    })
}

fn resolve_under(base: &Path, rel: &str, suffix: &str) -> Result<PathBuf, String> {
    let norm = rel.replace('\\', "/").trim().to_string();
    if norm.is_empty() || norm.starts_with('/') || norm.split('/').any(|p| p == "..") {
        return Err("Invalid archive path".to_string());
    }
    let mut cand = base.join(&norm);
    if !suffix.is_empty() && !cand.to_string_lossy().ends_with(suffix) {
        cand = PathBuf::from(format!("{}{}", cand.to_string_lossy(), suffix));
    }
    let base_res = base.canonicalize().map_err(|_| "Archive folder not found".to_string())?;
    let cand_res = cand.canonicalize().map_err(|_| "Archive file not found".to_string())?;
    if !cand_res.starts_with(&base_res) || !cand_res.is_file() {
        return Err("Archive file not found".to_string());
    }
    Ok(cand_res)
}

fn cap_messages(mut items: Vec<Value>) -> (Vec<Value>, bool) {
    const MAX: usize = 300;
    const HEAD: usize = 24;
    if items.len() <= MAX {
        return (items, false);
    }
    let hidden = items.len() - MAX;
    let tail_start = items.len() - (MAX - HEAD);
    let mut out = Vec::with_capacity(MAX + 1);
    out.extend(items.drain(0..HEAD));
    out.push(json!({ "type": "divider", "hiddenCount": hidden }));
    out.extend(items.into_iter().skip(tail_start - HEAD));
    (out, true)
}

fn build_codex_transcript(path: &Path) -> (Vec<Value>, bool) {
    let size = path.metadata().map(|m| m.len()).unwrap_or(0);
    let truncated = size > 8_000_000;
    let lines = if !truncated {
        read_head_lines(path, 10_000_000)
    } else {
        let mut v = read_head_lines(path, 1_000_000);
        v.extend(read_tail_lines(path, 3_000_000));
        v
    };
    let mut items = Vec::new();
    for line in lines {
        let Ok(obj) = serde_json::from_str::<Value>(line.trim()) else {
            continue;
        };
        if obj.get("type").and_then(|v| v.as_str()) != Some("response_item") {
            continue;
        }
        let payload = obj.get("payload").unwrap_or(&Value::Null);
        if payload.get("type").and_then(|v| v.as_str()) != Some("message") {
            continue;
        }
        let role = payload.get("role").and_then(|v| v.as_str()).unwrap_or("");
        if role != "user" && role != "assistant" {
            continue;
        }
        let text = content_text(payload.get("content")).trim().to_string();
        if text.is_empty()
            || (role == "user" && !is_real_prompt(&text))
            || (role == "assistant" && text == "No response requested.")
        {
            continue;
        }
        items.push(json!({ "type": "message", "role": role, "text": text }));
    }
    let (capped, was_capped) = cap_messages(items);
    (capped, truncated || was_capped)
}

fn build_claude_transcript(path: &Path) -> (Vec<Value>, bool) {
    let size = path.metadata().map(|m| m.len()).unwrap_or(0);
    let truncated = size > 8_000_000;
    let lines = if !truncated {
        read_head_lines(path, 10_000_000)
    } else {
        let mut v = read_head_lines(path, 1_000_000);
        v.extend(read_tail_lines(path, 2_500_000));
        v
    };
    let mut items = Vec::new();
    for line in lines {
        let Ok(obj) = serde_json::from_str::<Value>(line.trim()) else {
            continue;
        };
        let role = obj.get("type").and_then(|v| v.as_str()).unwrap_or("");
        if role != "user" && role != "assistant" {
            continue;
        }
        if obj.get("isMeta").and_then(|v| v.as_bool()) == Some(true)
            || obj.get("isSidechain").and_then(|v| v.as_bool()) == Some(true)
            || (role == "user" && obj.get("toolUseResult").is_some())
        {
            continue;
        }
        let text = content_text(obj.get("message").and_then(|m| m.get("content")))
            .trim()
            .to_string();
        if text.is_empty()
            || (role == "user" && !is_real_prompt(&text))
            || (role == "assistant" && text == "No response requested.")
        {
            continue;
        }
        items.push(json!({ "type": "message", "role": role, "text": text }));
    }
    let (capped, was_capped) = cap_messages(items);
    (capped, truncated || was_capped)
}

fn build_opencode_transcript(session_id: &str) -> Result<(Vec<Value>, bool), String> {
    let db = paths::opencode_db();
    let con = SqliteConn::open_readonly(&db)?;
    let rows = con.query(
        "select id, type, data from (select id, type, seq, data from session_message where session_id = ? and type in ('user','assistant') order by seq desc limit 160) order by seq asc",
        &[SqlParam::Text(session_id)],
    )?;
    let mut items = Vec::new();
    for r in rows {
        let msg_id = r.first().and_then(|v| v.as_str()).unwrap_or("");
        let kind = r.get(1).and_then(|v| v.as_str()).unwrap_or("");
        let data_str = r.get(2).and_then(|v| v.as_str()).unwrap_or("{}");
        let data: Value = serde_json::from_str(data_str).unwrap_or_else(|_| json!({}));
        if kind == "user" {
            let text = data
                .get("metadata")
                .and_then(|m| m.get("displayText"))
                .or_else(|| data.get("text"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if !text.is_empty() {
                items.push(json!({ "type": "message", "role": "user", "text": text }));
            }
        } else if kind == "assistant" && !msg_id.is_empty() {
            let parts = con
                .query(
                    "select data from session_part where message_id = ? and type = 'text' order by ordinal asc",
                    &[SqlParam::Text(msg_id)],
                )
                .unwrap_or_default();
            let mut texts = Vec::new();
            for p in parts {
                if let Some(ps) = p.first().and_then(|v| v.as_str()) {
                    if let Ok(pv) = serde_json::from_str::<Value>(ps) {
                        if let Some(t) = pv.get("text").and_then(|v| v.as_str()) {
                            if !t.trim().is_empty() {
                                texts.push(t.to_string());
                            }
                        }
                    }
                }
            }
            let joined = texts.join("\n\n").trim().to_string();
            if !joined.is_empty() && joined != "No response requested." {
                items.push(json!({ "type": "message", "role": "assistant", "text": joined }));
            }
        }
    }
    let (capped, was_capped) = cap_messages(items);
    Ok((capped, was_capped))
}

pub fn build_archive_detail(raw_id: &str) -> Result<Value, String> {
    let (source, rest) = raw_id
        .split_once(':')
        .ok_or_else(|| "Invalid archive ID".to_string())?;
    let all = get_archives(false);
    let meta = all
        .get("items")
        .and_then(|v| v.as_array())
        .and_then(|arr| {
            arr.iter()
                .find(|it| it.get("id").and_then(|v| v.as_str()) == Some(raw_id))
        })
        .cloned()
        .unwrap_or_else(|| {
            json!({
                "id": raw_id,
                "source": source,
                "agent": if source == "opencode" { "opencode2" } else { source },
                "agentName": agent_display_name(source),
                "monogram": agent_monogram(source),
                "title": rest,
                "updatedAt": now_ms(),
                "workspace": "",
                "workspacePath": "",
            })
        });

    let (items, truncated) = match source {
        "codex" => {
            let p = resolve_under(&paths::codex_sessions_dir(), rest, ".jsonl")?;
            build_codex_transcript(&p)
        }
        "claude" => {
            let p = resolve_under(&paths::claude_projects_dir(), rest, ".jsonl")?;
            build_claude_transcript(&p)
        }
        "opencode" => build_opencode_transcript(rest)?,
        "antigravity" => (Vec::new(), false),
        _ => return Err("Unknown archive source".to_string()),
    };

    // Build a real handoff summary so "Continue in New Session" carries real context!
    let mut handoff_lines = Vec::new();
    let title = meta.get("title").and_then(|v| v.as_str()).unwrap_or("");
    if !title.is_empty() {
        handoff_lines.push(format!("Previous session: {title}"));
    }
    if items.is_empty() {
        if let Some(preview) = meta.get("lastMessage").and_then(|v| v.as_str()) {
            if !preview.is_empty() {
                handoff_lines.push(format!("Summary: {preview}"));
            }
        }
    } else {
        let recent: Vec<&Value> = items
            .iter()
            .filter(|it| it.get("type").and_then(|v| v.as_str()) == Some("message"))
            .rev()
            .take(6)
            .collect();
        for m in recent.into_iter().rev() {
            let role = m.get("role").and_then(|v| v.as_str()).unwrap_or("user");
            let txt = truncate_clean(m.get("text").and_then(|v| v.as_str()).unwrap_or(""), 420);
            handoff_lines.push(format!("[{role}]: {txt}"));
        }
    }
    let handoff_prompt = if handoff_lines.is_empty() {
        String::new()
    } else {
        format!(
            "Continue from this previous conversation:\n\n{}\n\nNext step: ",
            handoff_lines.join("\n")
        )
    };

    let mut out = meta;
    if let Some(obj) = out.as_object_mut() {
        obj.insert("live".into(), json!(false));
        obj.insert("readOnly".into(), json!(true));
        obj.insert("truncated".into(), json!(truncated));
        obj.insert("items".into(), json!(items));
        obj.insert("handoffPrompt".into(), json!(handoff_prompt));
    }
    Ok(out)
}

/// Builds consolidated app state (Orca status + installed agents + dynamic limits + pending prompts + health/RAM diagnostics).
pub fn build_app_state(force: bool) -> Value {
    let prefs = crate::prefs::get_prefs();
    let status = get_status(force);
    let orca_running = status
        .get("running")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let accounts = get_accounts(force);
    let installed = get_installed_agents(force);
    let installed_rows = installed
        .get("agents")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    let mut agents_out = Vec::new();
    for row in &installed_rows {
        let Some(aid) = row.get("id").and_then(|v| v.as_str()) else {
            continue;
        };
        let available = !(aid == "claude" && claude_needs_signin(&accounts));
        let status_code = if !available { "signin" } else { "ready" };
        agents_out.push(json!({
            "id": aid,
            "name": row.get("name").and_then(|v| v.as_str()).unwrap_or(&agent_display_name(aid)),
            "monogram": agent_monogram(aid),
            "default": row.get("default").and_then(|v| v.as_bool()).unwrap_or(false),
            "available": available,
            "statusCode": status_code,
        }));
    }

    let limits = crate::limits::build_dynamic_limits(&accounts, &installed_rows, orca_running, &prefs);
    let diagnostics = crate::orca_control::check_agent_paths();
    let pending_prompts = if orca_running {
        scan_all_pending_prompts()
    } else {
        Vec::new()
    };

    json!({
        "generatedAt": now_ms(),
        "version": env!("CARGO_PKG_VERSION"),
        "orca": status,
        "agents": agents_out,
        "limits": limits,
        "diagnostics": diagnostics,
        "pendingPrompts": pending_prompts,
        "prefs": prefs,
    })
}
