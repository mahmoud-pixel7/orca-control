//! Native Rust client for Hex's owner-scoped local `/dictations` API.
//! Matches OpenCode Desktop's direct Hex integration:
//! - Re-reads `%APPDATA%\hex\local-api.json` on each recording (survives Hex restarts).
//! - Hex captures audio and transcribes locally; text returns directly to Orca Control
//!   without touching the clipboard or global pasting.
//! - Maintains a 3-second heartbeat and streams live audio levels for UI feedback.

use crate::paths;
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

const HEARTBEAT_SECS: u64 = 3;
const TAIL_MS: u64 = 250;
const DEFAULT_CONTROL_VERSION: i64 = 6;

struct ActiveRecording {
    id: i64,
    owner_token: String,
    port: u16,
    bearer: String,
    stop: Arc<AtomicBool>,
    lost_error: Arc<Mutex<Option<String>>>,
}

static ACTIVE_REC: OnceLock<Mutex<Option<ActiveRecording>>> = OnceLock::new();
static CONTROL_VER: OnceLock<Mutex<i64>> = OnceLock::new();

fn active_slot() -> &'static Mutex<Option<ActiveRecording>> {
    ACTIVE_REC.get_or_init(|| Mutex::new(None))
}

fn control_version() -> i64 {
    *CONTROL_VER
        .get_or_init(|| Mutex::new(DEFAULT_CONTROL_VERSION))
        .lock()
}

fn set_control_version(v: i64) {
    *CONTROL_VER
        .get_or_init(|| Mutex::new(DEFAULT_CONTROL_VERSION))
        .lock() = v;
}

fn read_hex_endpoint() -> Result<(u16, String), String> {
    let disc = paths::roaming_app_data().join("hex").join("local-api.json");
    let raw = std::fs::read_to_string(&disc).map_err(|_| "HEX_OFFLINE".to_string())?;
    let val: Value = serde_json::from_str(&raw).map_err(|_| "HEX_OFFLINE".to_string())?;
    let port = val
        .get("port")
        .and_then(|v| v.as_u64())
        .and_then(|p| u16::try_from(p).ok())
        .ok_or_else(|| "HEX_OFFLINE".to_string())?;
    let token = val
        .get("token")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "HEX_OFFLINE".to_string())?
        .to_string();
    Ok((port, token))
}

fn http_json(
    port: u16,
    bearer: &str,
    method: &str,
    path: &str,
    body: Option<&Value>,
    owner_token: Option<&str>,
    timeout_secs: u64,
) -> Result<(u16, Value), String> {
    let addr: SocketAddr = format!("127.0.0.1:{port}")
        .parse()
        .map_err(|_| "HEX_OFFLINE".to_string())?;
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(3))
        .map_err(|_| "HEX_OFFLINE".to_string())?;
    let dur = Duration::from_secs(timeout_secs);
    let _ = stream.set_read_timeout(Some(dur));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));

    let payload_bytes = match body {
        Some(v) => serde_json::to_vec(v).map_err(|e| e.to_string())?,
        None => Vec::new(),
    };

    let mut req = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {bearer}\r\nConnection: close\r\n"
    );
    if let Some(owner) = owner_token {
        req.push_str(&format!("X-Hex-Dictation-Token: {owner}\r\n"));
    }
    if body.is_some() {
        req.push_str("Content-Type: application/json\r\n");
        req.push_str(&format!("Content-Length: {}\r\n", payload_bytes.len()));
    } else if method == "POST" {
        req.push_str("Content-Length: 0\r\n");
    }
    req.push_str("\r\n");

    stream
        .write_all(req.as_bytes())
        .map_err(|_| "HEX_OFFLINE".to_string())?;
    if !payload_bytes.is_empty() {
        stream
            .write_all(&payload_bytes)
            .map_err(|_| "HEX_OFFLINE".to_string())?;
    }
    let _ = stream.flush();

    let mut raw = Vec::new();
    stream
        .read_to_end(&mut raw)
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::TimedOut || e.kind() == std::io::ErrorKind::WouldBlock {
                "HEX_TIMEOUT".to_string()
            } else {
                "HEX_OFFLINE".to_string()
            }
        })?;

    let split_pos = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| "HEX_BAD_RESPONSE".to_string())?;
    let header_str = String::from_utf8_lossy(&raw[..split_pos]);
    let status_code = header_str
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|c| c.parse::<u16>().ok())
        .unwrap_or(500);

    let is_chunked = header_str
        .lines()
        .any(|l| l.to_ascii_lowercase().starts_with("transfer-encoding:") && l.to_ascii_lowercase().contains("chunked"));
    let body_slice = &raw[split_pos + 4..];
    let decoded_body = if is_chunked {
        decode_chunked(body_slice)
    } else {
        body_slice.to_vec()
    };

    let parsed: Value = if decoded_body.is_empty() {
        json!({})
    } else {
        serde_json::from_slice(&decoded_body).unwrap_or_else(|_| json!({}))
    };

    if status_code >= 400 {
        let code = parsed
            .get("code")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| format!("http-{status_code}"));
        return Err(code);
    }
    Ok((status_code, parsed))
}

fn decode_chunked(mut src: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let Some(pos) = src.windows(2).position(|w| w == b"\r\n") else {
            break;
        };
        let len_str = String::from_utf8_lossy(&src[..pos]);
        let hex_part = len_str.split(';').next().unwrap_or("").trim();
        let Ok(chunk_len) = usize::from_str_radix(hex_part, 16) else {
            break;
        };
        src = &src[pos + 2..];
        if chunk_len == 0 || src.len() < chunk_len {
            break;
        }
        out.extend_from_slice(&src[..chunk_len]);
        src = &src[chunk_len..];
        if src.starts_with(b"\r\n") {
            src = &src[2..];
        }
    }
    out
}

fn query_control_status(port: u16, bearer: &str) -> Result<Value, String> {
    let ver = control_version();
    let (_, mut reply) = http_json(
        port,
        bearer,
        "POST",
        "/control",
        Some(&json!({ "version": ver, "command": "status" })),
        None,
        5,
    )?;
    if reply.get("status").and_then(|v| v.as_str()) == Some("error")
        && reply.get("code").and_then(|v| v.as_str()) == Some("version-mismatch")
    {
        if let Some(next_v) = reply.get("version").and_then(|v| v.as_i64()).filter(|&v| v > 0) {
            set_control_version(next_v);
            let (_, retry_reply) = http_json(
                port,
                bearer,
                "POST",
                "/control",
                Some(&json!({ "version": next_v, "command": "status" })),
                None,
                5,
            )?;
            reply = retry_reply;
        }
    }
    if reply.get("status").and_then(|v| v.as_str()) == Some("error") {
        let code = reply
            .get("code")
            .and_then(|v| v.as_str())
            .unwrap_or("control-error");
        return Err(code.to_string());
    }
    Ok(reply)
}

pub fn get_status() -> Value {
    let Ok((port, bearer)) = read_hex_endpoint() else {
        return json!({ "available": false, "listenerRunning": false, "recording": false, "reason": "offline" });
    };
    let recording = active_slot().lock().is_some();
    match query_control_status(port, &bearer) {
        Ok(st) => {
            let listening = st
                .get("listener")
                .and_then(|l| l.get("running"))
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let model_name = st
                .get("model")
                .and_then(|m| m.get("name"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            json!({
                "available": true,
                "listenerRunning": listening,
                "recording": recording,
                "model": model_name,
                "reason": if listening { Value::Null } else { json!("listener_off") },
            })
        }
        Err(code) => json!({
            "available": false,
            "listenerRunning": false,
            "recording": recording,
            "reason": code,
        }),
    }
}

pub fn start_dictation(app: AppHandle) -> Result<Value, String> {
    if active_slot().lock().is_some() {
        return Err("HEX_ALREADY_RECORDING".to_string());
    }

    let (port, bearer) = read_hex_endpoint()?;
    let st = query_control_status(port, &bearer)?;
    let listening = st
        .get("listener")
        .and_then(|l| l.get("running"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if !listening {
        return Err("HEX_LISTENER_OFF".to_string());
    }

    let (_, caps) = http_json(port, &bearer, "GET", "/capabilities", None, None, 4)?;
    if caps.get("serviceCapture").and_then(|v| v.as_bool()) != Some(true) {
        return Err("HEX_UNSUPPORTED".to_string());
    }

    let (_, created) = http_json(
        port,
        &bearer,
        "POST",
        "/dictations",
        Some(&json!({ "source": "orca-control" })),
        None,
        5,
    )?;
    let id = created
        .get("id")
        .and_then(|v| v.as_i64())
        .ok_or_else(|| "HEX_START_FAILED".to_string())?;
    let owner = created
        .get("ownerToken")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "HEX_START_FAILED".to_string())?
        .to_string();

    let stop = Arc::new(AtomicBool::new(false));
    let lost = Arc::new(Mutex::new(None::<String>));

    {
        let mut slot = active_slot().lock();
        *slot = Some(ActiveRecording {
            id,
            owner_token: owner.clone(),
            port,
            bearer: bearer.clone(),
            stop: stop.clone(),
            lost_error: lost.clone(),
        });
    }

    // Background 3-second heartbeat (Hex lease expires after 10s without heartbeat)
    {
        let stop_hb = stop.clone();
        let lost_hb = lost.clone();
        let bearer_hb = bearer.clone();
        let owner_hb = owner.clone();
        let app_hb = app.clone();
        std::thread::spawn(move || {
            let mut last_ok = Instant::now();
            while !stop_hb.load(Ordering::Relaxed) {
                for _ in 0..(HEARTBEAT_SECS * 10) {
                    if stop_hb.load(Ordering::Relaxed) {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
                if stop_hb.load(Ordering::Relaxed) {
                    return;
                }
                let path = format!("/dictations/{id}/heartbeat");
                match http_json(port, &bearer_hb, "POST", &path, None, Some(&owner_hb), 3) {
                    Ok(_) => {
                        last_ok = Instant::now();
                    }
                    Err(code) => {
                        let transient = matches!(
                            code.as_str(),
                            "HEX_TIMEOUT" | "service-capture-busy" | "service-capture-unavailable"
                        );
                        if !transient || last_ok.elapsed() > Duration::from_secs(9) {
                            if !stop_hb.load(Ordering::Relaxed) {
                                *lost_hb.lock() = Some(code.clone());
                                let _ = app_hb.emit("hex-lost", json!({ "code": code }));
                            }
                            return;
                        }
                    }
                }
            }
        });
    }

    // Background live audio levels SSE listener for subtle mic level feedback
    {
        let stop_lv = stop.clone();
        let bearer_lv = bearer.clone();
        let owner_lv = owner.clone();
        std::thread::spawn(move || {
            let Ok(addr) = format!("127.0.0.1:{port}").parse::<SocketAddr>() else {
                return;
            };
            let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_secs(3)) else {
                return;
            };
            let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
            let req = format!(
                "GET /dictations/{id}/levels HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {bearer_lv}\r\nX-Hex-Dictation-Token: {owner_lv}\r\nAccept: text/event-stream\r\n\r\n"
            );
            if stream.write_all(req.as_bytes()).is_err() {
                return;
            }
            let mut reader = BufReader::new(stream);
            let mut line = String::new();
            // Skip HTTP response headers
            loop {
                line.clear();
                match reader.read_line(&mut line) {
                    Ok(0) | Err(_) => return,
                    Ok(_) => {
                        if line == "\r\n" || line == "\n" {
                            break;
                        }
                    }
                }
            }
            while !stop_lv.load(Ordering::Relaxed) {
                line.clear();
                match reader.read_line(&mut line) {
                    Ok(0) => break,
                    Ok(_) => {
                        if let Some(data) = line.strip_prefix("data:") {
                            if let Ok(v) = serde_json::from_str::<Value>(data.trim()) {
                                let rms = v.get("rmsDb").and_then(|x| x.as_f64()).unwrap_or(-60.0);
                                let peak = v.get("peakDb").and_then(|x| x.as_f64()).unwrap_or(-60.0);
                                let _ = app.emit("hex-level", json!({ "rmsDb": rms, "peakDb": peak }));
                            }
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::TimedOut || e.kind() == std::io::ErrorKind::WouldBlock => {
                        continue;
                    }
                    Err(_) => break,
                }
            }
        });
    }

    Ok(json!({ "ok": true, "id": id }))
}

pub fn finish_dictation() -> Result<Value, String> {
    let rec = active_slot()
        .lock()
        .take()
        .ok_or_else(|| "HEX_NOT_RECORDING".to_string())?;

    // Brief tail so Hex does not clip the final syllable
    std::thread::sleep(Duration::from_millis(TAIL_MS));
    rec.stop.store(true, Ordering::Relaxed);

    if let Some(lost_code) = rec.lost_error.lock().clone() {
        return Err(lost_code);
    }

    let path = format!("/dictations/{}/finish", rec.id);
    let mut last_err = String::new();
    for attempt in 0..3 {
        match http_json(
            rec.port,
            &rec.bearer,
            "POST",
            &path,
            None,
            Some(&rec.owner_token),
            125,
        ) {
            Ok((_, res)) => {
                let transcript = res
                    .get("transcript")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let duration_ms = res.get("durationMs").and_then(|v| v.as_i64()).unwrap_or(0);
                return Ok(json!({
                    "ok": true,
                    "transcript": transcript,
                    "durationMs": duration_ms,
                }));
            }
            Err(code) => {
                let retryable = matches!(
                    code.as_str(),
                    "HEX_TIMEOUT" | "HEX_OFFLINE" | "dictation-timeout" | "service-capture-busy"
                );
                last_err = code;
                if !retryable || attempt == 2 {
                    break;
                }
                std::thread::sleep(Duration::from_millis(300));
            }
        }
    }
    Err(last_err)
}

pub fn cancel_dictation() -> Result<Value, String> {
    let Some(rec) = active_slot().lock().take() else {
        return Ok(json!({ "ok": true }));
    };
    rec.stop.store(true, Ordering::Relaxed);
    let path = format!("/dictations/{}/cancel", rec.id);
    let _ = http_json(
        rec.port,
        &rec.bearer,
        "POST",
        &path,
        None,
        Some(&rec.owner_token),
        4,
    );
    Ok(json!({ "ok": true }))
}
