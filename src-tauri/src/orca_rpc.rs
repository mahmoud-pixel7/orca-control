use crate::paths;
use parking_lot::{Condvar, Mutex};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use uuid::Uuid;

pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

// ---------------------------------------------------------------------------
// Thread-safe TTL Cache
// ---------------------------------------------------------------------------

const FAILURE_TTL: Duration = Duration::from_secs(3);

struct TtlCache {
    items: Mutex<HashMap<String, (Instant, bool, Value)>>,
    flights: Mutex<HashMap<String, Arc<Mutex<()>>>>,
}

impl TtlCache {
    fn new() -> Self {
        Self {
            items: Mutex::new(HashMap::new()),
            flights: Mutex::new(HashMap::new()),
        }
    }

    pub fn get_or_load<F>(&self, key: &str, ttl: Duration, force: bool, loader: F) -> Value
    where
        F: FnOnce() -> Value,
    {
        let asked_at = Instant::now();
        if !force {
            if let Some((at, failed, val)) = self.items.lock().get(key) {
                let keep = if *failed { ttl.min(FAILURE_TTL) } else { ttl };
                if at.elapsed() < keep {
                    return val.clone();
                }
            }
        }
        // One loader per key: callers that arrive meanwhile wait and share the fresh value
        let flight = self.flights.lock().entry(key.to_string()).or_default().clone();
        let _flight = flight.lock();
        if let Some((at, _, val)) = self.items.lock().get(key) {
            if *at >= asked_at {
                return val.clone();
            }
        }
        let fresh = loader();
        // A failed lookup is only remembered briefly so one hiccup never hides agents or limits
        let failed = fresh.is_null()
            || fresh.get("ok").and_then(|v| v.as_bool()) == Some(false)
            || fresh.get("error").map_or(false, |v| v.is_string());
        self.items
            .lock()
            .insert(key.to_string(), (Instant::now(), failed, fresh.clone()));
        fresh
    }

    pub fn invalidate(&self, key: &str) {
        self.items.lock().remove(key);
    }

    pub fn invalidate_prefix(&self, prefix: &str) {
        self.items.lock().retain(|k, _| !k.starts_with(prefix));
    }
}

static CACHE: OnceLock<TtlCache> = OnceLock::new();

fn cache() -> &'static TtlCache {
    CACHE.get_or_init(TtlCache::new)
}

pub fn cache_get_or_load<F>(key: &str, ttl: Duration, force: bool, loader: F) -> Value
where
    F: FnOnce() -> Value,
{
    cache().get_or_load(key, ttl, force, loader)
}

pub fn cache_invalidate(key: &str) {
    cache().invalidate(key);
}

pub fn cache_invalidate_prefix(prefix: &str) {
    cache().invalidate_prefix(prefix);
}

// ---------------------------------------------------------------------------
// Orca CLI Runner (no console flash, bounded timeout)
// ---------------------------------------------------------------------------

pub fn run_orca_json(args: &[String], timeout_secs: u64) -> Result<Value, String> {
    let cli = paths::orca_cli();
    if !cli.is_file() {
        return Err("ORCA_NOT_INSTALLED".to_string());
    }

    let mut child = Command::new(&cli)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| format!("Failed to start Orca CLI: {e}"))?;

    let mut stdout_pipe = child.stdout.take();
    let mut stderr_pipe = child.stderr.take();

    let out_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut p) = stdout_pipe.take() {
            let _ = p.read_to_end(&mut buf);
        }
        buf
    });
    let err_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut p) = stderr_pipe.take() {
            let _ = p.read_to_end(&mut buf);
        }
        buf
    });

    let deadline = Instant::now() + Duration::from_secs(timeout_secs);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("ORCA_TIMEOUT".to_string());
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(e) => return Err(format!("Orca CLI wait failed: {e}")),
        }
    }

    let stdout_bytes = out_handle.join().unwrap_or_default();
    let stderr_bytes = err_handle.join().unwrap_or_default();

    let text = String::from_utf8_lossy(&stdout_bytes)
        .trim_start_matches('\u{feff}')
        .trim()
        .to_string();

    if text.is_empty() {
        let err_txt = String::from_utf8_lossy(&stderr_bytes).trim().to_string();
        return Err(if err_txt.is_empty() {
            "ORCA_EMPTY_RESPONSE".to_string()
        } else {
            truncate_clean(&err_txt, 240)
        });
    }

    if let Ok(v) = serde_json::from_str::<Value>(&text) {
        return Ok(v);
    }
    if let (Some(start), Some(end)) = (text.find('{'), text.rfind('}')) {
        if end > start {
            if let Ok(v) = serde_json::from_str::<Value>(&text[start..=end]) {
                return Ok(v);
            }
        }
    }
    Err(truncate_clean(&text, 240))
}

pub fn unwrap_cli_result(data: Value) -> Result<Value, String> {
    let obj = data
        .as_object()
        .ok_or_else(|| "Unexpected Orca CLI response".to_string())?;
    if obj.get("ok").and_then(|v| v.as_bool()) == Some(false) {
        let msg = obj
            .get("error")
            .and_then(|e| e.get("message").or_else(|| e.get("code")))
            .and_then(|v| v.as_str())
            .unwrap_or("Orca rejected the command");
        return Err(msg.to_string());
    }
    Ok(obj.get("result").cloned().unwrap_or_else(|| json!({})))
}

// ---------------------------------------------------------------------------
// Orca Runtime Named Pipe RPC
// ---------------------------------------------------------------------------

const MAX_PARALLEL_RPC: usize = 8;
const ERROR_PIPE_BUSY: i32 = 231;

static RPC_ACTIVE: Mutex<usize> = Mutex::new(0);
static RPC_FREED: Condvar = Condvar::new();

/// Bounds parallel pipe connections. Slow lookups (model catalogs) stay outside the bound so they can
/// never hold up sending, streaming or Stop.
struct RpcSlot(bool);

impl RpcSlot {
    fn take(method: &str) -> Self {
        if method == "agentSession.modelCatalog" {
            return Self(false);
        }
        let mut active = RPC_ACTIVE.lock();
        while *active >= MAX_PARALLEL_RPC {
            RPC_FREED.wait(&mut active);
        }
        *active += 1;
        Self(true)
    }
}

impl Drop for RpcSlot {
    fn drop(&mut self) {
        if self.0 {
            *RPC_ACTIVE.lock() -= 1;
            RPC_FREED.notify_one();
        }
    }
}

fn open_pipe(pipe: &str) -> std::io::Result<std::fs::File> {
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        match OpenOptions::new().read(true).write(true).open(pipe) {
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY) && Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(15));
            }
            other => return other,
        }
    }
}

fn runtime_meta() -> Result<(String, String), String> {
    let meta_path = paths::orca_runtime_json();
    let raw = std::fs::read_to_string(&meta_path)
        .map_err(|_| "ORCA_NOT_RUNNING".to_string())?;
    let meta: Value = serde_json::from_str(&raw).map_err(|_| "ORCA_NOT_RUNNING".to_string())?;
    let mut pipe = String::new();
    if let Some(transports) = meta.get("transports").and_then(|v| v.as_array()) {
        for t in transports {
            if t.get("kind").and_then(|v| v.as_str()) == Some("named-pipe") {
                if let Some(ep) = t.get("endpoint").and_then(|v| v.as_str()) {
                    pipe = ep.to_string();
                    break;
                }
            }
        }
    }
    if pipe.is_empty() {
        return Err("ORCA_NOT_RUNNING".to_string());
    }
    let token = meta
        .get("authToken")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    Ok((pipe, token))
}

fn runtime_rpc_once(method: &str, params: &Value, timeout_ms: u64) -> Result<Value, (bool, String)> {
    let (pipe, token) = runtime_meta().map_err(|e| (false, e))?;
    let req = json!({
        "id": format!("ctl-{}", &Uuid::new_v4().simple().to_string()[..12]),
        "authToken": token,
        "orchestrationContractVersion": 1,
        "method": method,
        "params": params,
    });
    let mut payload = serde_json::to_string(&req).map_err(|e| (false, e.to_string()))?;
    payload.push('\n');

    let mut fh = open_pipe(&pipe).map_err(|e| (true, format!("Pipe open error: {e}")))?;

    fh.write_all(payload.as_bytes())
        .map_err(|e| (true, format!("Pipe write error: {e}")))?;
    let _ = fh.flush();

    let (tx, rx) = std::sync::mpsc::channel::<Result<Vec<u8>, String>>();
    std::thread::spawn(move || {
        let mut buf = Vec::with_capacity(4096);
        let mut chunk = [0u8; 32768];
        loop {
            match fh.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => {
                    buf.extend_from_slice(&chunk[..n]);
                    if buf.contains(&b'\n') {
                        break;
                    }
                }
                Err(e) => {
                    let _ = tx.send(Err(e.to_string()));
                    return;
                }
            }
        }
        let _ = tx.send(Ok(buf));
    });

    let raw_bytes = match rx.recv_timeout(Duration::from_millis(timeout_ms)) {
        Ok(Ok(b)) => b,
        Ok(Err(e)) => return Err((true, e)),
        Err(_) => return Err((false, "ORCA_TIMEOUT".to_string())),
    };

    if raw_bytes.is_empty() {
        return Err((true, "Empty RPC response".to_string()));
    }
    let line_end = raw_bytes
        .iter()
        .position(|&b| b == b'\n')
        .unwrap_or(raw_bytes.len());
    let resp: Value = serde_json::from_slice(&raw_bytes[..line_end])
        .map_err(|e| (false, format!("Invalid RPC JSON: {e}")))?;

    if resp.get("ok").and_then(|v| v.as_bool()) != Some(true) {
        let msg = resp
            .get("error")
            .and_then(|e| e.get("message").or_else(|| e.get("code")))
            .and_then(|v| v.as_str())
            .unwrap_or("Orca rejected the request");
        return Err((false, msg.to_string()));
    }
    Ok(resp.get("result").cloned().unwrap_or_else(|| json!({})))
}

pub fn runtime_rpc(method: &str, params: Value, timeout_ms: u64) -> Result<Value, String> {
    let _slot = RpcSlot::take(method);
    let mut last_err = String::new();
    for attempt in 0..3 {
        match runtime_rpc_once(method, &params, timeout_ms) {
            Ok(val) => return Ok(val),
            Err((retryable, err)) => {
                if !retryable {
                    return Err(err);
                }
                last_err = err;
                std::thread::sleep(Duration::from_millis(100 + attempt * 90));
            }
        }
    }
    if last_err.contains("Pipe open") || last_err.contains("os error 2") {
        Err("ORCA_NOT_RUNNING".to_string())
    } else {
        Err(format!("Orca runtime unreachable: {last_err}"))
    }
}

pub fn runtime_action(method: &str, params: Value, timeout_ms: u64) -> Result<Value, String> {
    let result = runtime_rpc(method, params, timeout_ms)?;
    if result.get("ok").and_then(|v| v.as_bool()) == Some(false) {
        let msg = result
            .get("refusal")
            .and_then(|r| r.get("message").or_else(|| r.get("code")))
            .and_then(|v| v.as_str())
            .unwrap_or("Orca refused the operation");
        return Err(msg.to_string());
    }
    Ok(result)
}

// ---------------------------------------------------------------------------
// Canonical Operation Fingerprints & Envelopes
// ---------------------------------------------------------------------------

fn canonicalize(val: &Value) -> Value {
    match val {
        Value::Array(arr) => Value::Array(arr.iter().map(canonicalize).collect()),
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            let mut out = Map::new();
            for k in keys {
                if let Some(v) = map.get(k) {
                    if !v.is_null() {
                        out.insert(k.clone(), canonicalize(v));
                    }
                }
            }
            Value::Object(out)
        }
        other => other.clone(),
    }
}

pub fn new_operation_id() -> String {
    format!("{}-{}", now_ms(), Uuid::new_v4().simple())
}

/// Orca server strictly requires clientOperationId in `<13-digit-ms>-<32-hex>` format.
pub fn is_valid_operation_id(raw: &str) -> bool {
    let Some((ts, hex_part)) = raw.trim().split_once('-') else {
        return false;
    };
    (10..=16).contains(&ts.len())
        && ts.bytes().all(|b| b.is_ascii_digit())
        && hex_part.len() == 32
        && hex_part.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Uses a caller-supplied operation ID only when it matches Orca's required format;
/// otherwise generates a fresh valid ID (idempotency for mobile retries is handled separately).
pub fn resolve_operation_id(client_id: Option<&str>) -> String {
    client_id
        .map(str::trim)
        .filter(|s| is_valid_operation_id(s))
        .map(str::to_string)
        .unwrap_or_else(new_operation_id)
}

pub fn operation_envelope(session_id: &str, fingerprint_method: &str, fields: Value) -> Value {
    operation_envelope_with_id(session_id, fingerprint_method, fields, &new_operation_id())
}

fn operation_envelope_with_id(
    session_id: &str,
    fingerprint_method: &str,
    fields: Value,
    operation_id: &str,
) -> Value {
    let payload = json!({
        "method": fingerprint_method,
        "sessionId": session_id,
        "fields": fields,
    });
    let canonical = canonicalize(&payload);
    let serialized = serde_json::to_string(&canonical).unwrap_or_default();
    let mut hasher = Sha256::new();
    hasher.update(serialized.as_bytes());
    let fingerprint = hex::encode(hasher.finalize());

    json!({
        "sessionId": session_id,
        "clientOperationId": operation_id,
        "expectedRuntimeFence": Value::Null,
        "payloadFingerprint": fingerprint,
    })
}

fn build_target_selection(agent: &str, model: Option<&str>, effort: Option<&str>) -> Value {
    let mut sel = Map::new();
    sel.insert("agent".to_string(), json!(agent));
    let mut opts = Map::new();
    if let Some(m) = model.filter(|s| !s.trim().is_empty()) {
        opts.insert("model".to_string(), json!(m.trim()));
    }
    if let Some(e) = effort.filter(|s| !s.trim().is_empty()) {
        opts.insert("effort".to_string(), json!(e.trim()));
    }
    if !opts.is_empty() {
        sel.insert("options".to_string(), Value::Object(opts));
    }
    Value::Object(sel)
}

pub fn set_target_selection(
    session_id: &str,
    agent: &str,
    model: Option<&str>,
    effort: Option<&str>,
) -> Result<Value, String> {
    let target_val = build_target_selection(agent, model, effort);
    let fields = json!({ "targetSelection": target_val });
    let envelope = operation_envelope(session_id, "agentSession.setTargetSelection", fields);
    runtime_action(
        "agentSession.setTargetSelection",
        json!({ "envelope": envelope, "targetSelection": target_val }),
        10_000,
    )
}

pub fn set_session_option(session_id: &str, key: &str, value: Value) -> Result<Value, String> {
    let fields = json!({ "key": key, "value": value });
    let envelope = operation_envelope(session_id, "agentSession.setOption", fields);
    runtime_action(
        "agentSession.setOption",
        json!({ "envelope": envelope, "key": key, "value": value }),
        10_000,
    )
}

/// Agents that read a new message in the middle of a turn and carry on. For any other, Orca would cut
/// the turn off to deliver it.
pub fn reads_messages_mid_turn(agent: &str) -> bool {
    matches!(agent, "codex" | "claude" | "antigravity" | "pi" | "omp")
}

/// Sends a message under an ID chosen by the caller. Sending the same ID again never posts twice, so
/// a lost answer is safe to retry, and the ID is what `turns` follows afterwards. If the chat is at
/// work the message joins its turn, or waits for its end when `agent` cannot take it without stopping.
pub fn send_text(session_id: &str, agent: &str, message_id: &str, text: &str) -> Result<(), String> {
    let body = json!({
        "kind": "message",
        "role": "user",
        "blocks": [{ "type": "text", "text": text }],
    });
    let mut last = String::new();
    for attempt in 0..3 {
        let mut fields = json!({ "body": body });
        if !reads_messages_mid_turn(agent) {
            fields["delivery"] = json!("queue-if-active");
        }
        let envelope = operation_envelope_with_id(session_id, "agentSession.send", fields.clone(), message_id);
        let mut params = fields;
        params["envelope"] = envelope;
        match runtime_action("agentSession.send", params, 25_000) {
            Ok(_) => return Ok(()),
            Err(e) if e == "ORCA_TIMEOUT" || e.starts_with("Orca runtime unreachable") => last = e,
            Err(e) => return Err(e),
        }
        std::thread::sleep(Duration::from_millis(300 * (attempt + 1)));
    }
    Err(last)
}

pub fn delete_queued_message(session_id: &str, message_id: &str) -> Result<Value, String> {
    let method = "agentSession.queuedMessageDelete";
    let envelope = operation_envelope(session_id, method, json!({ "messageId": message_id }));
    runtime_action(method, json!({ "envelope": envelope, "messageId": message_id }), 8_000)
}

/// Hands a waiting message over now, even if that cuts the running turn off.
/// If Orca refuses `queuedMessageSend` (for instance while paused on a prompt), falls back
/// cleanly by stopping the stuck turn and delivering the selected message directly.
pub fn send_queued_now(session_id: &str, message_id: &str) -> Result<Value, String> {
    let method = "agentSession.queuedMessageSend";
    let envelope = operation_envelope(session_id, method, json!({ "messageId": message_id }));
    match runtime_action(method, json!({ "envelope": envelope, "messageId": message_id }), 15_000) {
        Ok(res) => Ok(res),
        Err(orig_err) => {
            let page = history_page(session_id, 30, 6_000).map_err(|_| orig_err.clone())?;
            let text = page
                .get("queuedMessages")
                .and_then(|v| v.as_array())
                .and_then(|arr| {
                    arr.iter().find(|q| q.get("messageId").and_then(|v| v.as_str()) == Some(message_id))
                })
                .and_then(|q| q.pointer("/body/blocks/0/text"))
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .ok_or(orig_err)?;
            let _ = stop_session(session_id);
            send_text(session_id, "codex", &new_operation_id(), &text)?;
            Ok(json!({ "ok": true, "sentDirect": true }))
        }
    }
}

pub const HISTORY_PAGE_MAX: usize = 200;

pub fn history_page(session_id: &str, limit: usize, timeout_ms: u64) -> Result<Value, String> {
    let res = runtime_rpc(
        "agentSession.history",
        json!({ "sessionId": session_id, "direction": "tail", "limit": limit.min(HISTORY_PAGE_MAX) }),
        timeout_ms,
    )?;
    Ok(res.get("page").cloned().unwrap_or_else(|| json!({})))
}

const HISTORY_CACHE_ITEMS: usize = 4000;
const HISTORY_CACHE_SESSIONS: usize = 24;

struct CachedHistory {
    epoch: String,
    items: Vec<Value>,
    has_older: bool,
    used: Instant,
}

static HISTORY: OnceLock<Mutex<HashMap<String, CachedHistory>>> = OnceLock::new();

fn page_items(page: &Value) -> Vec<Value> {
    page.get("items").and_then(|v| v.as_array()).cloned().unwrap_or_default()
}

fn item_id(item: &Value) -> Option<&str> {
    item.get("itemId").and_then(|v| v.as_str())
}

/// Joins a fresh newest page onto items read earlier. `None` when the two do not touch.
fn join_history(known: &[Value], tail: &[Value]) -> Option<Vec<Value>> {
    let first = item_id(tail.first()?)?;
    let at = known.iter().position(|it| item_id(it) == Some(first))?;
    let mut joined = known[..at].to_vec();
    joined.extend_from_slice(tail);
    Some(joined)
}

/// Newest history of a chat, reaching back until `enough` is satisfied. Orca serves at most 200
/// entries at a time and counts every tool call, so one long turn can fill a page by itself; pages
/// read once are remembered and only the newest one is fetched again.
pub fn history_back_to<F>(session_id: &str, max_pages: usize, timeout_ms: u64, enough: F) -> Result<Value, String>
where
    F: Fn(&[Value]) -> bool,
{
    let mut page = history_page(session_id, HISTORY_PAGE_MAX, timeout_ms)?;
    let epoch = page.get("epoch").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let mut items = page_items(&page);
    let mut has_older = page.get("hasOlder").and_then(|v| v.as_bool()).unwrap_or(false);
    let mut cursor = page.pointer("/window/oldest").cloned().unwrap_or(Value::Null);
    let cache = HISTORY.get_or_init(|| Mutex::new(HashMap::new()));

    if has_older {
        if let Some(known) = cache.lock().get(session_id).filter(|c| c.epoch == epoch) {
            if let Some(joined) = join_history(&known.items, &items) {
                items = joined;
                has_older = known.has_older;
                cursor = Value::Null;
            }
        }
    }
    let mut pages = 1;
    while has_older && !cursor.is_null() && pages < max_pages && !enough(&items) {
        let older = runtime_rpc(
            "agentSession.history",
            json!({
                "sessionId": session_id, "direction": "before",
                "limit": HISTORY_PAGE_MAX, "cursor": cursor,
            }),
            timeout_ms,
        )?;
        let older = older.get("page").cloned().unwrap_or(Value::Null);
        let mut merged = page_items(&older);
        if merged.is_empty() {
            break;
        }
        merged.append(&mut items);
        items = merged;
        has_older = older.get("hasOlder").and_then(|v| v.as_bool()).unwrap_or(false);
        cursor = older.pointer("/window/oldest").cloned().unwrap_or(Value::Null);
        pages += 1;
    }
    if items.len() > HISTORY_CACHE_ITEMS {
        items.drain(..items.len() - HISTORY_CACHE_ITEMS);
        has_older = true;
    }
    if !items.is_empty() {
        let mut guard = cache.lock();
        guard.insert(
            session_id.to_string(),
            CachedHistory { epoch, items: items.clone(), has_older, used: Instant::now() },
        );
        if guard.len() > HISTORY_CACHE_SESSIONS {
            if let Some(oldest) = guard.iter().min_by_key(|(_, c)| c.used).map(|(k, _)| k.clone()) {
                guard.remove(&oldest);
            }
        }
    }
    page["items"] = Value::Array(items);
    page["hasOlder"] = Value::Bool(has_older);
    Ok(page)
}

/// Returns the last successfully loaded history page for a session when Orca temporarily reports
/// that the live journal is closed or replaced.
pub fn cached_history_page(session_id: &str) -> Option<Value> {
    let cache = HISTORY.get()?;
    let guard = cache.lock();
    let known = guard.get(session_id)?;
    Some(json!({
        "epoch": known.epoch,
        "working": false,
        "hasOlder": known.has_older,
        "items": known.items,
    }))
}

/// Calls off Orca's own "continue after the limit resets" for this chat. Rooms and stopped chats
/// decide for themselves when to resume; otherwise the work could start twice or come back to life.
pub fn cancel_limit_continue(session_id: &str, page: &Value) {
    if let Some((turn_item_id, resets_at)) = crate::turns::limit_cut(page) {
        let _ = runtime_rpc(
            "agentSession.cancelUsageLimitContinue",
            json!({ "sessionId": session_id, "turnItemId": turn_item_id, "resetsAt": resets_at }),
            6_000,
        );
    }
}

fn cancel_once(session_id: &str) -> Result<Value, String> {
    let envelope = operation_envelope(session_id, "agentSession.cancel", json!({}));
    runtime_action("agentSession.cancel", json!({ "envelope": envelope }), 10_000)
}

/// What Stop really did: whether the agent is idle now, and the texts of messages that were waiting.
#[derive(Debug, Default)]
pub struct StopResult {
    pub stopped: bool,
    pub dropped: Vec<String>,
}

/// Stops the running turn and removes every message waiting behind it. Orca only pauses that queue
/// on Stop and lets it run after the next message, which would bring stopped work back.
pub fn stop_session(session_id: &str) -> Result<StopResult, String> {
    let mut result = StopResult::default();
    let mut last_err: Option<String> = None;
    for attempt in 0..4u64 {
        let page = history_page(session_id, 30, 6_000)?;
        cancel_limit_continue(session_id, &page);
        for q in page.get("queuedMessages").and_then(|v| v.as_array()).into_iter().flatten() {
            let Some(id) = q.get("messageId").and_then(|v| v.as_str()) else { continue };
            if delete_queued_message(session_id, id).is_ok() {
                let text = q
                    .pointer("/body/blocks/0/text")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                if !text.is_empty() {
                    result.dropped.push(text);
                }
            }
        }
        if !page.get("working").and_then(|v| v.as_bool()).unwrap_or(false) {
            result.stopped = true;
            return Ok(result);
        }
        last_err = cancel_once(session_id).err();
        std::thread::sleep(Duration::from_millis(500 + attempt * 500));
    }
    let page = history_page(session_id, 5, 6_000)?;
    result.stopped = !page.get("working").and_then(|v| v.as_bool()).unwrap_or(false);
    match last_err {
        Some(e) if !result.stopped => Err(e),
        _ => Ok(result),
    }
}

/// Points Orca at an agent's executable while it runs, without a restart.
pub fn set_agent_command(agent: &str, command: &str) -> Result<Value, String> {
    runtime_rpc(
        "settings.mutateAgentLaunch",
        json!({ "type": "command", "agent": agent, "value": command }),
        8_000,
    )
}

/// True when Orca's security policy requires prompts to be answered inside Orca Desktop or Mobile.
pub fn is_orca_desktop_only_prompt_error(err: &str) -> bool {
    let low = err.to_ascii_lowercase();
    low.contains("only a person using orca") || low.contains("desktop or mobile can answer")
}

pub fn respond_to_approval(
    session_id: &str,
    item_id: &str,
    expected_revision: i64,
    option_id: &str,
) -> Result<Value, String> {
    let fields = json!({
        "itemId": item_id,
        "expectedRevision": expected_revision,
        "optionId": option_id,
    });
    let envelope = operation_envelope(session_id, "agentSession.respondTo:approval", fields);
    runtime_action(
        "agentSession.respondToApproval",
        json!({
            "envelope": envelope,
            "itemId": item_id,
            "expectedRevision": expected_revision,
            "optionId": option_id,
        }),
        10_000,
    )
    .map_err(|e| {
        if is_orca_desktop_only_prompt_error(&e) {
            "ORCA_PROMPT_DESKTOP_ONLY".to_string()
        } else {
            e
        }
    })
}

pub fn respond_to_question(
    session_id: &str,
    item_id: &str,
    expected_revision: i64,
    option_id: Option<&str>,
    answers: Option<Value>,
) -> Result<Value, String> {
    let mut fields = Map::new();
    fields.insert("itemId".to_string(), json!(item_id));
    fields.insert("expectedRevision".to_string(), json!(expected_revision));
    if let Some(o) = option_id.filter(|s| !s.is_empty()) {
        fields.insert("optionId".to_string(), json!(o));
    }
    if let Some(a) = answers {
        fields.insert("answers".to_string(), a);
    }
    let fields_val = Value::Object(fields.clone());
    let envelope = operation_envelope(session_id, "agentSession.respondTo:question", fields_val);
    let mut params = fields;
    params.insert("envelope".to_string(), envelope);
    runtime_action("agentSession.respondToQuestion", Value::Object(params), 10_000)
}

pub fn rename_session(session_id: &str, name: &str) -> Result<Value, String> {
    runtime_action(
        "agentSession.rename",
        json!({ "sessionId": session_id, "name": name }),
        8_000,
    )
}

pub fn reveal_session(session_id: &str) -> Result<Value, String> {
    runtime_action(
        "agentSession.reveal",
        json!({ "sessionId": session_id }),
        8_000,
    )
}

pub fn truncate_clean(s: &str, max_chars: usize) -> String {
    let collapsed: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = collapsed.chars();
    let taken: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{}…", taken.trim_end())
    } else {
        taken
    }
}

/// Shortens long agent text for another agent's prompt. Keeps line breaks and code intact, and keeps
/// both the start and the end, because conclusions and verdicts come last.
pub fn clip_middle(s: &str, max_chars: usize) -> String {
    let text = s.trim();
    let total = text.chars().count();
    if total <= max_chars {
        return text.to_string();
    }
    let head = max_chars * 3 / 5;
    let tail = max_chars - head;
    let start: String = text.chars().take(head).collect();
    let end: String = text.chars().skip(total - tail).collect();
    format!("{}\n\n[… {} characters omitted …]\n\n{}", start.trim_end(), total - max_chars, end.trim_start())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_selection_nests_model_and_effort_under_options() {
        assert_eq!(
            build_target_selection("antigravity", None, None),
            json!({ "agent": "antigravity" })
        );
        assert_eq!(
            build_target_selection("antigravity", Some("gemini-4-neon"), Some("xhigh")),
            json!({
                "agent": "antigravity",
                "options": { "model": "gemini-4-neon", "effort": "xhigh" }
            })
        );
        assert_eq!(
            build_target_selection("antigravity", Some("  "), Some("xhigh")),
            json!({
                "agent": "antigravity",
                "options": { "effort": "xhigh" }
            })
        );
    }

    #[test]
    fn clip_keeps_layout_and_both_ends() {
        let code = "fn main() {\n    run();\n}";
        assert_eq!(clip_middle(code, 100), code);
        let long = format!("START\n{}\nVERDICT: APPROVED", "x\n".repeat(5000));
        let cut = clip_middle(&long, 1000);
        assert!(cut.starts_with("START\n") && cut.ends_with("VERDICT: APPROVED"));
        assert!(cut.chars().count() < 1100);
    }

    #[test]
    fn long_history_joins_without_gaps_or_repeats() {
        let it = |n: usize, rev: usize| json!({ "itemId": format!("i{n}"), "revision": rev });
        let known: Vec<Value> = (0..400).map(|n| it(n, 0)).collect();
        let tail: Vec<Value> = (250..450).map(|n| it(n, 1)).collect();
        let joined = join_history(&known, &tail).unwrap();
        assert_eq!(joined.len(), 450);
        assert_eq!(joined[249]["revision"], 0);
        assert_eq!(joined[250]["revision"], 1);
        let far: Vec<Value> = (600..800).map(|n| it(n, 0)).collect();
        assert!(join_history(&known, &far).is_none());
    }

    #[test]
    fn cache_shares_one_load_and_forgets_failures_quickly() {
        let cache = Arc::new(TtlCache::new());
        let loads = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let threads: Vec<_> = (0..6)
            .map(|_| {
                let (c, n) = (cache.clone(), loads.clone());
                std::thread::spawn(move || {
                    c.get_or_load("k", Duration::from_secs(60), false, || {
                        n.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        std::thread::sleep(Duration::from_millis(150));
                        json!({ "ok": true })
                    })
                })
            })
            .collect();
        for t in threads {
            t.join().unwrap();
        }
        assert_eq!(loads.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    #[test]
    fn operation_id_validation_and_resolution_rejects_short_mobile_tags() {
        let valid = new_operation_id();
        assert!(is_valid_operation_id(&valid));
        assert_eq!(resolve_operation_id(Some(&valid)), valid);

        assert!(!is_valid_operation_id("m_4993bd0cc06442d5"));
        assert!(!is_valid_operation_id(""));
        assert!(!is_valid_operation_id("123-short"));

        let resolved = resolve_operation_id(Some("m_4993bd0cc06442d5"));
        assert!(is_valid_operation_id(&resolved));
        assert_ne!(resolved, "m_4993bd0cc06442d5");
    }
}
