use crate::paths;
use parking_lot::Mutex;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::OnceLock;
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

struct TtlCache {
    items: Mutex<HashMap<String, (Instant, Value)>>,
}

impl TtlCache {
    fn new() -> Self {
        Self {
            items: Mutex::new(HashMap::new()),
        }
    }

    pub fn get_or_load<F>(&self, key: &str, ttl: Duration, force: bool, loader: F) -> Value
    where
        F: FnOnce() -> Value,
    {
        if !force {
            let guard = self.items.lock();
            if let Some((at, val)) = guard.get(key) {
                if at.elapsed() < ttl {
                    return val.clone();
                }
            }
        }
        let fresh = loader();
        self.items
            .lock()
            .insert(key.to_string(), (Instant::now(), fresh.clone()));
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

static RPC_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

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

    let mut fh = OpenOptions::new()
        .read(true)
        .write(true)
        .open(&pipe)
        .map_err(|e| (true, format!("Pipe open error: {e}")))?;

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
    let lock = RPC_LOCK.get_or_init(|| Mutex::new(()));
    let _guard = lock.lock();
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

pub fn operation_envelope(session_id: &str, fingerprint_method: &str, fields: Value) -> Value {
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
        "clientOperationId": format!("{}-{}", now_ms(), Uuid::new_v4().simple()),
        "expectedRuntimeFence": Value::Null,
        "payloadFingerprint": fingerprint,
    })
}

pub fn set_target_selection(
    session_id: &str,
    agent: &str,
    model: Option<&str>,
    effort: Option<&str>,
) -> Result<Value, String> {
    let mut sel = Map::new();
    sel.insert("agent".to_string(), json!(agent));
    if let Some(m) = model.filter(|s| !s.trim().is_empty()) {
        sel.insert("model".to_string(), json!(m.trim()));
    }
    if let Some(e) = effort.filter(|s| !s.trim().is_empty()) {
        sel.insert("effort".to_string(), json!(e.trim()));
    }
    let target_val = Value::Object(sel);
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

pub fn cancel_session(session_id: &str) -> Result<Value, String> {
    let envelope = operation_envelope(session_id, "agentSession.cancel", json!({}));
    runtime_action("agentSession.cancel", json!({ "envelope": envelope }), 10_000)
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
}

pub fn respond_to_question(
    session_id: &str,
    item_id: &str,
    expected_revision: i64,
    option_id: Option<&str>,
    answers: Option<Value>,
    feedback: Option<&str>,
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
    if let Some(f) = feedback.filter(|s| !s.is_empty()) {
        fields.insert("feedback".to_string(), json!(f));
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
