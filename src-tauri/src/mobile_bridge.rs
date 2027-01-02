//! Secure local + Tailscale mobile remote bridge for Orca Control.
//!
//! - Accepts connections ONLY from loopback, LAN (RFC1918 / link-local), and Tailscale (100.64/10,
//!   fd7a:115c:a1e0::/48) IP addresses. Public internet IPs are always rejected.
//! - Pairing requires an explicit short-lived 6-digit code generated from the desktop UI (or its QR).
//! - Paired devices authenticate with a 256-bit random bearer token; only SHA-256(token) is stored on disk.

use crate::auto_continue::{self, AutoContinueInput};
use crate::hex_dictation;
use crate::notifications;
use crate::orca_control;
use crate::orca_rpc::{self, now_ms, CREATE_NO_WINDOW};
use crate::paths;
use crate::prefs;
use crate::rooms::{self, ParticipantSpec};
use crate::sessions;
use crate::storage;
use crate::visuals;
use base64::Engine;
use parking_lot::{Mutex, RwLock};
use qrcode::{render::svg, QrCode};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::Duration;
use tauri::{AppHandle, Emitter};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use uuid::Uuid;

const OFFER_TTL_MS: i64 = 10 * 60 * 1000;
const PAIR_WINDOW_MS: i64 = 5 * 60 * 1000;
const MAX_PAIR_FAILURES: u32 = 5;
const MAX_BODY_BYTES: usize = 24 * 1024 * 1024;
const LAST_SEEN_PERSIST_MS: i64 = 60_000;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairedDevice {
    pub id: String,
    pub name: String,
    pub token_hash: String,
    pub paired_at: i64,
    pub last_seen_at: i64,
    #[serde(default)]
    pub last_ip: Option<String>,
}

#[derive(Debug, Clone)]
struct PairingOffer {
    code: String,
    created_at: i64,
    expires_at: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TailscaleInfo {
    pub installed: bool,
    pub running: bool,
    pub needs_login: bool,
    pub ip: Option<String>,
    pub dns: Option<String>,
}

struct BridgeState {
    running: AtomicBool,
    bind_error: Mutex<Option<String>>,
    stop_tx: Mutex<Option<watch::Sender<bool>>>,
    offer: Mutex<Option<PairingOffer>>,
    pair_failures: Mutex<Vec<i64>>,
    last_persisted_seen: Mutex<HashMap<String, i64>>,
    app_handle: Mutex<Option<AppHandle>>,
}

impl BridgeState {
    fn new() -> Self {
        Self {
            running: AtomicBool::new(false),
            bind_error: Mutex::new(None),
            stop_tx: Mutex::new(None),
            offer: Mutex::new(None),
            pair_failures: Mutex::new(Vec::new()),
            last_persisted_seen: Mutex::new(HashMap::new()),
            app_handle: Mutex::new(None),
        }
    }
}

static STATE: OnceLock<BridgeState> = OnceLock::new();
static DEVICES: OnceLock<RwLock<Vec<PairedDevice>>> = OnceLock::new();

fn state() -> &'static BridgeState {
    STATE.get_or_init(BridgeState::new)
}

fn devices_file() -> PathBuf {
    paths::app_data_dir().join("mobile_devices.json")
}

fn devices_store() -> &'static RwLock<Vec<PairedDevice>> {
    DEVICES.get_or_init(|| {
        let loaded: Vec<PairedDevice> = storage::load_json(&devices_file()).unwrap_or_default();
        RwLock::new(loaded)
    })
}

fn save_devices(list: &[PairedDevice]) -> Result<(), String> {
    let body = serde_json::to_string_pretty(list).map_err(|e| e.to_string())?;
    storage::atomic_write(&devices_file(), &body)
}

fn emit_mobile_changed() {
    if let Some(app) = state().app_handle.lock().as_ref() {
        let _ = app.emit("mobile-changed", json!({}));
    }
}

// ---------------------------------------------------------------------------
// Security Helpers: IP Allowlist, Random Tokens, Constant-Time Comparison
// ---------------------------------------------------------------------------

pub fn is_allowed_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_allowed_v4(v4),
        IpAddr::V6(v6) => {
            if let Some(mapped) = v6.to_ipv4_mapped() {
                return is_allowed_v4(mapped);
            }
            is_allowed_v6(v6)
        }
    }
}

fn is_allowed_v4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    ip.is_loopback()
        || o[0] == 10
        || (o[0] == 172 && (16..=31).contains(&o[1]))
        || (o[0] == 192 && o[1] == 168)
        || (o[0] == 100 && (64..=127).contains(&o[1])) // Tailscale CGNAT 100.64.0.0/10
        || (o[0] == 169 && o[1] == 254)
}

fn is_allowed_v6(ip: Ipv6Addr) -> bool {
    let seg = ip.segments();
    ip.is_loopback()
        || (seg[0] & 0xfe00) == 0xfc00 // ULA fc00::/7 (includes Tailscale fd7a:115c:a1e0::/48)
        || (seg[0] & 0xffc0) == 0xfe80 // link-local fe80::/10
}

fn sha256_hex(input: &str) -> String {
    hex::encode(Sha256::digest(input.as_bytes()))
}

fn ct_eq(a: &str, b: &str) -> bool {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    if ab.len() != bb.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in ab.iter().zip(bb.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn generate_bearer_token() -> String {
    // Three v4 UUIDs draw from OS CSPRNG (BCryptGenRandom on Windows) -> >360 bits entropy -> 256-bit SHA-256 hex token.
    let mut h = Sha256::new();
    h.update(Uuid::new_v4().as_bytes());
    h.update(Uuid::new_v4().as_bytes());
    h.update(Uuid::new_v4().as_bytes());
    hex::encode(h.finalize())
}

fn generate_six_digit_code() -> String {
    let bytes = *Uuid::new_v4().as_bytes();
    let n = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) % 1_000_000;
    format!("{n:06}")
}

fn clean_device_name(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|c| !c.is_control())
        .take(48)
        .collect::<String>()
        .trim()
        .to_string();
    if cleaned.is_empty() {
        "Android Phone".to_string()
    } else {
        cleaned
    }
}

fn pc_hostname() -> String {
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_else(|_| "Orca PC".to_string())
}

// ---------------------------------------------------------------------------
// Tailscale & LAN Network Discovery
// ---------------------------------------------------------------------------

fn find_tailscale_exe() -> Option<PathBuf> {
    let default = PathBuf::from(r"C:\Program Files\Tailscale\tailscale.exe");
    if default.is_file() {
        return Some(default);
    }
    paths::find_on_path("tailscale.exe")
}

pub fn detect_tailscale() -> TailscaleInfo {
    let Some(exe) = find_tailscale_exe() else {
        return TailscaleInfo {
            installed: false,
            running: false,
            needs_login: false,
            ip: None,
            dns: None,
        };
    };
    let output = Command::new(&exe)
        .args(["status", "--json"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    let Ok(out) = output else {
        return TailscaleInfo {
            installed: true,
            running: false,
            needs_login: false,
            ip: None,
            dns: None,
        };
    };
    let Ok(val) = serde_json::from_slice::<Value>(&out.stdout) else {
        return TailscaleInfo {
            installed: true,
            running: false,
            needs_login: false,
            ip: None,
            dns: None,
        };
    };
    let backend = val
        .get("BackendState")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let running = backend.eq_ignore_ascii_case("Running");
    let needs_login = backend.eq_ignore_ascii_case("NeedsLogin")
        || backend.eq_ignore_ascii_case("NeedsMachineAuth");
    let ip = val
        .pointer("/TailscaleIPs")
        .and_then(|v| v.as_array())
        .and_then(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str())
                .find(|s| s.parse::<Ipv4Addr>().is_ok())
                .map(str::to_string)
        });
    let dns = val
        .pointer("/Self/DNSName")
        .and_then(|v| v.as_str())
        .map(|s| s.trim_end_matches('.').to_string())
        .filter(|s| !s.is_empty());
    TailscaleInfo {
        installed: true,
        running,
        needs_login,
        ip,
        dns,
    }
}

pub fn open_tailscale_gui() -> Result<Value, String> {
    let gui = PathBuf::from(r"C:\Program Files\Tailscale\tailscale-ipn.exe");
    if gui.is_file() {
        Command::new(&gui)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| e.to_string())?;
        return Ok(json!({ "ok": true }));
    }
    if let Some(cli) = find_tailscale_exe() {
        Command::new(&cli)
            .arg("up")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| e.to_string())?;
        return Ok(json!({ "ok": true }));
    }
    Err("TAILSCALE_NOT_INSTALLED".to_string())
}

fn is_virtual_adapter_name(header: &str) -> bool {
    let lower = header.to_ascii_lowercase();
    [
        "vethernet",
        "wsl",
        "hyper-v",
        "default switch",
        "docker",
        "vmware",
        "virtualbox",
        "vbox",
        "bluetooth",
        "loopback",
        "npcap",
        "teredo",
        "isatap",
        "tailscale",
    ]
    .iter()
    .any(|kw| lower.contains(kw))
}

fn parse_lan_ips_from_ipconfig(text: &str, tailscale_ip: Option<&str>) -> Vec<String> {
    let mut ips = Vec::new();
    let mut skip_adapter = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        // Adapter section header starts at column 0 and ends with ':'
        if !line.starts_with(' ') && !line.starts_with('\t') && trimmed.ends_with(':') {
            skip_adapter = is_virtual_adapter_name(trimmed);
            continue;
        }
        if skip_adapter || !trimmed.contains("IPv4") {
            continue;
        }
        if let Some((_, rhs)) = trimmed.split_once(':') {
            let cand = rhs
                .trim()
                .split(|c: char| !c.is_ascii_digit() && c != '.')
                .next()
                .unwrap_or("");
            if let Ok(v4) = cand.parse::<Ipv4Addr>() {
                let o = v4.octets();
                let is_lan = o[0] == 10
                    || (o[0] == 172 && (16..=31).contains(&o[1]))
                    || (o[0] == 192 && o[1] == 168);
                let s = v4.to_string();
                if is_lan && tailscale_ip != Some(s.as_str()) && !ips.contains(&s) {
                    ips.push(s);
                }
            }
        }
    }
    ips
}

fn detect_lan_ips(tailscale_ip: Option<&str>) -> Vec<String> {
    let mut ips = Vec::new();
    // Fast primary LAN IPv4 probe via UDP connect (does not transmit any packet).
    if let Ok(sock) = UdpSocket::bind("0.0.0.0:0") {
        if sock.connect("8.8.8.8:80").is_ok() {
            if let Ok(addr) = sock.local_addr() {
                if let IpAddr::V4(v4) = addr.ip() {
                    let s = v4.to_string();
                    if is_allowed_v4(v4)
                        && !v4.is_loopback()
                        && !(v4.octets()[0] == 100 && (64..=127).contains(&v4.octets()[1]))
                        && tailscale_ip != Some(s.as_str())
                    {
                        ips.push(s);
                    }
                }
            }
        }
    }
    // Parse `ipconfig` for physical LAN adapters only (skipping Hyper-V, WSL, Docker, VMware, etc.).
    if let Ok(out) = Command::new("ipconfig")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    {
        let text = String::from_utf8_lossy(&out.stdout);
        for s in parse_lan_ips_from_ipconfig(&text, tailscale_ip) {
            if !ips.contains(&s) {
                ips.push(s);
            }
        }
    }
    ips
}

/// Returns the clean, virtual-adapter-free list of reachable PC hosts (LAN + Tailscale), cached briefly
/// so frequent `get_app_state` calls can sync it to paired phones without spawning subprocesses each time.
pub fn clean_candidate_hosts() -> Vec<String> {
    static HOST_CACHE: OnceLock<Mutex<(i64, Vec<String>)>> = OnceLock::new();
    let cache = HOST_CACHE.get_or_init(|| Mutex::new((0, Vec::new())));
    let now = now_ms();
    {
        let guard = cache.lock();
        if now - guard.0 < 30_000 && !guard.1.is_empty() {
            return guard.1.clone();
        }
    }
    let ts = detect_tailscale();
    let lan = detect_lan_ips(ts.ip.as_deref());
    let hosts = candidate_hosts(&ts, &lan);
    *cache.lock() = (now, hosts.clone());
    hosts
}

fn candidate_hosts(ts: &TailscaleInfo, lan_ips: &[String]) -> Vec<String> {
    let mut hosts = Vec::new();
    // Put LAN first for fastest home latency, then Tailscale for anywhere-in-the-world reachability.
    for ip in lan_ips {
        if !hosts.contains(ip) {
            hosts.push(ip.clone());
        }
    }
    if let Some(ts_ip) = ts.ip.as_ref() {
        if !hosts.contains(ts_ip) {
            hosts.push(ts_ip.clone());
        }
    }
    hosts
}

fn build_qr_svg(payload: &str) -> Option<String> {
    let code = QrCode::new(payload.as_bytes()).ok()?;
    let svg_str = code
        .render::<svg::Color>()
        .min_dimensions(200, 200)
        .quiet_zone(true)
        .dark_color(svg::Color("#111317"))
        .light_color(svg::Color("#ffffff"))
        .build();
    Some(svg_str)
}

// ---------------------------------------------------------------------------
// Pairing Offer & Device Lifecycle
// ---------------------------------------------------------------------------

pub fn create_offer() -> Value {
    let now = now_ms();
    let offer = PairingOffer {
        code: generate_six_digit_code(),
        created_at: now,
        expires_at: now + OFFER_TTL_MS,
    };
    *state().offer.lock() = Some(offer);
    get_status()
}

pub fn revoke_device(device_id: &str) -> Result<Value, String> {
    let mut guard = devices_store().write();
    let before = guard.len();
    guard.retain(|d| d.id != device_id);
    if guard.len() != before {
        save_devices(&guard)?;
        emit_mobile_changed();
    }
    Ok(json!({ "ok": true }))
}

pub fn get_status() -> Value {
    let p = prefs::get_prefs();
    let ts = detect_tailscale();
    let lan_ips = detect_lan_ips(ts.ip.as_deref());
    let hosts = candidate_hosts(&ts, &lan_ips);
    let pc = pc_hostname();
    let now = now_ms();

    let offer_json = {
        let mut guard = state().offer.lock();
        if guard.as_ref().map_or(false, |o| o.expires_at <= now) {
            *guard = None;
        }
        guard.as_ref().map(|o| {
            let payload = json!({
                "v": 1,
                "p": p.mobile_port,
                "c": o.code,
                "h": hosts,
                "n": pc,
            })
            .to_string();
            let qr_svg = build_qr_svg(&payload);
            json!({
                "code": o.code,
                "createdAt": o.created_at,
                "expiresAt": o.expires_at,
                "payload": payload,
                "qrSvg": qr_svg,
            })
        })
    };

    let devices: Vec<Value> = devices_store()
        .read()
        .iter()
        .map(|d| {
            json!({
                "id": d.id,
                "name": d.name,
                "pairedAt": d.paired_at,
                "lastSeenAt": d.last_seen_at,
                "lastIp": d.last_ip,
            })
        })
        .collect();

    json!({
        "enabled": p.mobile_remote_enabled,
        "running": state().running.load(Ordering::Relaxed),
        "port": p.mobile_port,
        "bindError": state().bind_error.lock().clone(),
        "pcName": pc,
        "lanIps": lan_ips,
        "tailscale": ts,
        "hosts": hosts,
        "devices": devices,
        "offer": offer_json,
    })
}

fn verify_and_consume_pair_code(code: &str, device_name: &str, peer_ip: IpAddr) -> Result<(String, String), (u16, &'static str)> {
    let now = now_ms();
    {
        let mut fails = state().pair_failures.lock();
        fails.retain(|&t| now.saturating_sub(t) < PAIR_WINDOW_MS);
        if fails.len() >= MAX_PAIR_FAILURES as usize {
            return Err((429, "TOO_MANY_ATTEMPTS"));
        }
    }

    let trimmed = code.trim();
    let matched = {
        let mut guard = state().offer.lock();
        if let Some(offer) = guard.as_ref() {
            if offer.expires_at <= now {
                *guard = None;
                false
            } else if ct_eq(&offer.code, trimmed) {
                *guard = None;
                true
            } else {
                false
            }
        } else {
            false
        }
    };

    if !matched {
        state().pair_failures.lock().push(now);
        return Err((401, "INVALID_PAIR_CODE"));
    }

    let token = generate_bearer_token();
    let device = PairedDevice {
        id: Uuid::new_v4().to_string(),
        name: clean_device_name(device_name),
        token_hash: sha256_hex(&token),
        paired_at: now,
        last_seen_at: now,
        last_ip: Some(peer_ip.to_string()),
    };
    let id = device.id.clone();
    {
        let mut guard = devices_store().write();
        guard.push(device);
        let _ = save_devices(&guard);
    }
    emit_mobile_changed();
    Ok((id, token))
}

fn authenticate_bearer(token: &str, peer_ip: IpAddr) -> Option<String> {
    let trimmed = token.trim();
    if trimmed.len() < 32 {
        return None;
    }
    let hash = sha256_hex(trimmed);
    let device_id = {
        let guard = devices_store().read();
        guard
            .iter()
            .find(|d| ct_eq(&d.token_hash, &hash))
            .map(|d| d.id.clone())
    }?;

    // Throttle disk writes for last_seen_at to at most once per minute per device.
    let now = now_ms();
    let should_persist = {
        let mut seen = state().last_persisted_seen.lock();
        let prev = seen.get(&device_id).copied().unwrap_or(0);
        if now.saturating_sub(prev) >= LAST_SEEN_PERSIST_MS {
            seen.insert(device_id.clone(), now);
            true
        } else {
            false
        }
    };
    if should_persist {
        let mut guard = devices_store().write();
        if let Some(dev) = guard.iter_mut().find(|d| d.id == device_id) {
            dev.last_seen_at = now;
            dev.last_ip = Some(peer_ip.to_string());
            let _ = save_devices(&guard);
        }
    }
    Some(device_id)
}

// ---------------------------------------------------------------------------
// Server Lifecycle (Start / Stop / Toggle)
// ---------------------------------------------------------------------------

pub fn start_with_app(app: AppHandle) {
    *state().app_handle.lock() = Some(app);
    let p = prefs::get_prefs();
    if p.mobile_remote_enabled {
        start_server(p.mobile_port);
    }
}

pub fn set_enabled(enabled: bool) -> Result<Value, String> {
    let port = prefs::set_mobile_remote_enabled(enabled)?;
    if enabled {
        start_server(port);
    } else {
        stop_server();
    }
    emit_mobile_changed();
    Ok(get_status())
}

pub fn stop_server() {
    if let Some(tx) = state().stop_tx.lock().take() {
        let _ = tx.send(true);
    }
    state().running.store(false, Ordering::Relaxed);
    *state().bind_error.lock() = None;
}

pub fn start_server(port: u16) {
    stop_server();
    let (tx, mut rx) = watch::channel(false);
    *state().stop_tx.lock() = Some(tx);
    *state().bind_error.lock() = None;

    std::thread::spawn(move || {
        let Ok(rt) = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
        else {
            *state().bind_error.lock() = Some("Failed to start async runtime".to_string());
            return;
        };

        rt.block_on(async move {
            let bind_addr = SocketAddr::from(([0, 0, 0, 0], port));
            let listener = match TcpListener::bind(bind_addr).await {
                Ok(l) => l,
                Err(e) => {
                    *state().bind_error.lock() = Some(e.to_string());
                    state().running.store(false, Ordering::Relaxed);
                    emit_mobile_changed();
                    return;
                }
            };
            state().running.store(true, Ordering::Relaxed);
            emit_mobile_changed();

            loop {
                tokio::select! {
                    _ = rx.changed() => {
                        if *rx.borrow() {
                            break;
                        }
                    }
                    accepted = listener.accept() => {
                        match accepted {
                            Ok((stream, addr)) => {
                                tokio::spawn(async move {
                                    handle_connection(stream, addr).await;
                                });
                            }
                            Err(_) => {
                                tokio::time::sleep(Duration::from_millis(50)).await;
                            }
                        }
                    }
                }
            }
            state().running.store(false, Ordering::Relaxed);
            emit_mobile_changed();
        });
    });
}

// ---------------------------------------------------------------------------
// Minimal Hardened HTTP/1.1 Server
// ---------------------------------------------------------------------------

struct HttpRequest {
    method: String,
    path: String,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

async fn read_http_request(stream: &mut TcpStream) -> Result<HttpRequest, (u16, &'static str)> {
    let mut buf = Vec::with_capacity(4096);
    let mut chunk = [0u8; 4096];
    let header_end;
    loop {
        let n = tokio::time::timeout(Duration::from_secs(10), stream.read(&mut chunk))
            .await
            .map_err(|_| (408, "REQUEST_TIMEOUT"))?
            .map_err(|_| (400, "READ_ERROR"))?;
        if n == 0 {
            return Err((400, "EMPTY_REQUEST"));
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            header_end = pos + 4;
            break;
        }
        if buf.len() > 32 * 1024 {
            return Err((431, "HEADERS_TOO_LARGE"));
        }
    }

    let head_str = std::str::from_utf8(&buf[..header_end]).map_err(|_| (400, "BAD_ENCODING"))?;
    let mut lines = head_str.split("\r\n");
    let req_line = lines.next().ok_or((400, "BAD_REQUEST"))?;
    let mut parts = req_line.split_whitespace();
    let method = parts.next().ok_or((400, "BAD_REQUEST"))?.to_string();
    let raw_path = parts.next().ok_or((400, "BAD_REQUEST"))?;
    let path = raw_path.split('?').next().unwrap_or(raw_path).to_string();

    let mut headers = HashMap::new();
    for line in lines {
        if line.is_empty() {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }

    let content_len: usize = headers
        .get("content-length")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    if content_len > MAX_BODY_BYTES {
        return Err((413, "PAYLOAD_TOO_LARGE"));
    }

    let mut body = buf[header_end..].to_vec();
    while body.len() < content_len {
        let want = (content_len - body.len()).min(chunk.len());
        let n = tokio::time::timeout(Duration::from_secs(15), stream.read(&mut chunk[..want]))
            .await
            .map_err(|_| (408, "REQUEST_TIMEOUT"))?
            .map_err(|_| (400, "READ_ERROR"))?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..n]);
    }
    body.truncate(content_len);

    Ok(HttpRequest {
        method,
        path,
        headers,
        body,
    })
}

async fn write_json(stream: &mut TcpStream, status: u16, body: &Value) {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        413 => "Payload Too Large",
        429 => "Too Many Requests",
        503 => "Service Unavailable",
        _ => "Internal Server Error",
    };
    let payload = serde_json::to_vec(body).unwrap_or_else(|_| b"{\"ok\":false}".to_vec());
    let header = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        payload.len()
    );
    let _ = stream.write_all(header.as_bytes()).await;
    let _ = stream.write_all(&payload).await;
    let _ = stream.shutdown().await;
}

async fn handle_connection(mut stream: TcpStream, addr: SocketAddr) {
    if !is_allowed_ip(addr.ip()) {
        write_json(
            &mut stream,
            403,
            &json!({ "ok": false, "error": "FORBIDDEN_NETWORK" }),
        )
        .await;
        return;
    }

    let req = match read_http_request(&mut stream).await {
        Ok(r) => r,
        Err((code, msg)) => {
            write_json(&mut stream, code, &json!({ "ok": false, "error": msg })).await;
            return;
        }
    };

    match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/api/v1/health") => {
            let orca_running = tokio::task::spawn_blocking(|| {
                orca_control::get_status(false)
                    .get("running")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false)
            })
            .await
            .unwrap_or(false);
            write_json(
                &mut stream,
                200,
                &json!({
                    "ok": true,
                    "app": "orca-control",
                    "version": env!("CARGO_PKG_VERSION"),
                    "pcName": pc_hostname(),
                    "orcaRunning": orca_running,
                }),
            )
            .await;
        }
        ("POST", "/api/v1/pair") => {
            let body: Value = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(_) => {
                    write_json(&mut stream, 400, &json!({ "ok": false, "error": "INVALID_JSON" })).await;
                    return;
                }
            };
            let code = body.get("code").and_then(|v| v.as_str()).unwrap_or("");
            let name = body
                .get("deviceName")
                .and_then(|v| v.as_str())
                .unwrap_or("Android Phone");
            match verify_and_consume_pair_code(code, name, addr.ip()) {
                Ok((device_id, token)) => {
                    write_json(
                        &mut stream,
                        200,
                        &json!({
                            "ok": true,
                            "deviceId": device_id,
                            "token": token,
                            "pcName": pc_hostname(),
                            "version": env!("CARGO_PKG_VERSION"),
                        }),
                    )
                    .await;
                }
                Err((status, err)) => {
                    write_json(&mut stream, status, &json!({ "ok": false, "error": err })).await;
                }
            }
        }
        ("POST", "/api/v1/unpair") => {
            let Some(token) = bearer_from_headers(&req.headers) else {
                write_json(&mut stream, 401, &json!({ "ok": false, "error": "UNAUTHORIZED" })).await;
                return;
            };
            let Some(device_id) = authenticate_bearer(token, addr.ip()) else {
                write_json(&mut stream, 401, &json!({ "ok": false, "error": "UNAUTHORIZED" })).await;
                return;
            };
            let _ = revoke_device(&device_id);
            write_json(&mut stream, 200, &json!({ "ok": true })).await;
        }
        ("POST", "/api/v1/file") => {
            let Some(token) = bearer_from_headers(&req.headers) else {
                write_json(&mut stream, 401, &json!({ "ok": false, "error": "UNAUTHORIZED" })).await;
                return;
            };
            let Some(_device_id) = authenticate_bearer(token, addr.ip()) else {
                write_json(&mut stream, 401, &json!({ "ok": false, "error": "UNAUTHORIZED" })).await;
                return;
            };
            let body: Value = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(_) => {
                    write_json(&mut stream, 400, &json!({ "ok": false, "error": "INVALID_JSON" })).await;
                    return;
                }
            };
            let src = body.get("src").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let sid = body
                .get("sessionId")
                .or_else(|| body.get("session_id"))
                .and_then(|v| v.as_str())
                .map(str::to_string);
            let ws = body
                .get("workspacePath")
                .or_else(|| body.get("workspace_path"))
                .and_then(|v| v.as_str())
                .map(str::to_string);

            let resolved = tokio::task::spawn_blocking(move || {
                visuals::resolve_chat_local_file(sid.as_deref(), &src, ws.as_deref())
            })
            .await;

            let path = match resolved {
                Ok(Ok(p)) => p,
                Ok(Err(e)) => {
                    write_json(&mut stream, 404, &json!({ "ok": false, "error": e })).await;
                    return;
                }
                Err(e) => {
                    write_json(&mut stream, 500, &json!({ "ok": false, "error": e.to_string() })).await;
                    return;
                }
            };

            const MAX_DOWNLOAD_BYTES: u64 = 100 * 1024 * 1024;
            let meta_check = tokio::task::spawn_blocking({
                let p = path.clone();
                move || {
                    let meta = std::fs::metadata(&p).map_err(|_| (404u16, "FILE_NOT_FOUND"))?;
                    if !meta.is_file() {
                        return Err((404, "FILE_NOT_FOUND"));
                    }
                    if meta.len() > MAX_DOWNLOAD_BYTES {
                        return Err((413, "FILE_TOO_LARGE"));
                    }
                    Ok(meta.len())
                }
            })
            .await;

            let total_len = match meta_check {
                Ok(Ok(len)) => len,
                Ok(Err((code, msg))) => {
                    write_json(&mut stream, code, &json!({ "ok": false, "error": msg })).await;
                    return;
                }
                Err(e) => {
                    write_json(&mut stream, 500, &json!({ "ok": false, "error": e.to_string() })).await;
                    return;
                }
            };

            let (media_kind, mime) = visuals::file_mime_for_path(&path);
            let file_name = path
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "file".to_string());
            let encoded_name = percent_encoding::utf8_percent_encode(
                &file_name,
                percent_encoding::NON_ALPHANUMERIC,
            )
            .to_string();
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nContent-Length: {total_len}\r\nX-File-Name: {encoded_name}\r\nX-Media-Kind: {media_kind}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n"
            );
            if stream.write_all(header.as_bytes()).await.is_err() {
                return;
            }
            let (tx, mut rx) = tokio::sync::mpsc::channel::<Vec<u8>>(4);
            let reader_path = path.clone();
            tokio::task::spawn_blocking(move || {
                use std::io::Read as _;
                let Ok(mut f) = std::fs::File::open(&reader_path) else {
                    return;
                };
                let mut buf = vec![0u8; 64 * 1024];
                loop {
                    match f.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            if tx.blocking_send(buf[..n].to_vec()).is_err() {
                                break;
                            }
                        }
                        Err(_) => break,
                    }
                }
            });
            while let Some(chunk) = rx.recv().await {
                if stream.write_all(&chunk).await.is_err() {
                    break;
                }
            }
            let _ = stream.shutdown().await;
        }
        ("POST", "/api/v1/invoke") => {
            let Some(token) = bearer_from_headers(&req.headers) else {
                write_json(&mut stream, 401, &json!({ "ok": false, "error": "UNAUTHORIZED" })).await;
                return;
            };
            let Some(_device_id) = authenticate_bearer(token, addr.ip()) else {
                write_json(&mut stream, 401, &json!({ "ok": false, "error": "UNAUTHORIZED" })).await;
                return;
            };
            let body: Value = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(_) => {
                    write_json(&mut stream, 400, &json!({ "ok": false, "error": "INVALID_JSON" })).await;
                    return;
                }
            };
            let cmd = body
                .get("cmd")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let args = body.get("args").cloned().unwrap_or_else(|| json!({}));
            let cmd_for_log = cmd.clone();
            let outcome = tokio::task::spawn_blocking(move || dispatch_command(&cmd, &args)).await;
            match outcome {
                Ok(Ok(result)) => {
                    write_json(&mut stream, 200, &json!({ "ok": true, "result": result })).await;
                }
                Ok(Err((status, msg))) => {
                    log_bridge_error(&cmd_for_log, status, &msg);
                    write_json(&mut stream, status, &json!({ "ok": false, "error": msg })).await;
                }
                Err(e) => {
                    write_json(
                        &mut stream,
                        500,
                        &json!({ "ok": false, "error": e.to_string() }),
                    )
                    .await;
                }
            }
        }
        _ => {
            write_json(&mut stream, 404, &json!({ "ok": false, "error": "NOT_FOUND" })).await;
        }
    }
}

fn log_bridge_error(cmd: &str, status: u16, msg: &str) {
    use std::io::Write as _;
    let path = paths::app_data_dir().join("bridge_errors.log");
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(meta) = std::fs::metadata(&path) {
        if meta.len() > 256 * 1024 {
            let _ = std::fs::write(&path, "");
        }
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let ts = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
        let clean = msg.replace(['\r', '\n'], " ");
        let truncated: String = clean.chars().take(240).collect();
        let _ = writeln!(f, "[{ts}] cmd={cmd} status={status} err={truncated}");
    }
}

fn bearer_from_headers(headers: &HashMap<String, String>) -> Option<&str> {
    let raw = headers.get("authorization")?;
    raw.strip_prefix("Bearer ")
        .or_else(|| raw.strip_prefix("bearer "))
        .map(str::trim)
}

// ---------------------------------------------------------------------------
// Command Dispatcher (Shared Backend Core)
// ---------------------------------------------------------------------------

fn arg_str<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key).and_then(|v| v.as_str())
}

fn req_str<'a>(args: &'a Value, key: &str) -> Result<&'a str, (u16, String)> {
    arg_str(args, key)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| (400, format!("Missing required field: {key}")))
}

fn arg_bool(args: &Value, key: &str) -> Option<bool> {
    args.get(key).and_then(|v| v.as_bool())
}

fn dispatch_command(cmd: &str, args: &Value) -> Result<Value, (u16, String)> {
    let map_err = |e: String| (400u16, e);
    match cmd {
        "get_app_state" => Ok(sessions::build_app_state(arg_bool(args, "force").unwrap_or(false))),
        "get_sessions" => Ok(sessions::get_all_sessions(arg_bool(args, "force").unwrap_or(false))),
        "get_session_detail" => {
            let id = req_str(args, "id")?;
            let res = if id.starts_with("room:") {
                rooms::get_room_detail(id)
            } else if id.starts_with("orca:") {
                let sid = sessions::parse_orca_session_id(id).map_err(map_err)?;
                sessions::build_orca_detail(&sid)
            } else {
                sessions::build_archive_detail(id)
            };
            res.map_err(map_err)
        }
        "get_agent_models" => {
            let agent = req_str(args, "agent")?;
            let force = arg_bool(args, "force").unwrap_or(false);
            Ok(sessions::get_agent_models(agent, force))
        }
        "get_home_path" => Ok(json!(paths::home_dir().to_string_lossy().to_string())),
        "list_folders" => Ok(list_folders(arg_str(args, "path"))),
        "launch_session" => {
            let agent = req_str(args, "agent")?;
            let prompt = arg_str(args, "prompt").unwrap_or("");
            let workspace = arg_str(args, "workspace");
            let model = arg_str(args, "model");
            let effort = arg_str(args, "effort");
            let attachments: Vec<String> = args
                .get("attachments")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default();
            let client_msg_id = arg_str(args, "clientMessageId")
                .or_else(|| arg_str(args, "client_message_id"));
            if let Some(hit) = sessions::check_idempotent_send(client_msg_id) {
                return Ok(hit);
            }
            let full_prompt = sessions::format_prompt_with_attachments(prompt, &attachments, false);
            if full_prompt.trim().is_empty() {
                return Err((400, "EMPTY_PROMPT".to_string()));
            }
            let op_id = orca_rpc::resolve_operation_id(client_msg_id);
            let res = sessions::launch_orca_session(
                agent,
                workspace,
                &full_prompt,
                model,
                effort,
                &op_id,
            )
            .map_err(map_err)?;
            sessions::record_idempotent_send(client_msg_id, &res);
            if let Some(sid) = res.get("sessionId").and_then(|v| v.as_str()) {
                let title = orca_rpc::truncate_clean(full_prompt.trim(), 70);
                let msg_id = res
                    .get("messageId")
                    .and_then(|v| v.as_str())
                    .map(str::to_string);
                notifications::watch_started_chat(sid.to_string(), agent.to_string(), title, msg_id);
            }
            Ok(res)
        }
        "send_message" => {
            let id = req_str(args, "id")?;
            let text = arg_str(args, "text").unwrap_or("");
            let agent = arg_str(args, "agent");
            let model = arg_str(args, "model");
            let effort = arg_str(args, "effort");
            let attachments: Vec<String> = args
                .get("attachments")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default();
            let client_msg_id = arg_str(args, "clientMessageId")
                .or_else(|| arg_str(args, "client_message_id"));
            if let Some(hit) = sessions::check_idempotent_send(client_msg_id) {
                return Ok(hit);
            }
            if crate::codex_direct::is_codex_chat_id(id) {
                auto_continue::notify_user_took_over(id);
                let res = crate::codex_direct::send_direct_message_with_attachments(
                    id,
                    text,
                    model,
                    effort,
                    &attachments,
                )
                .map_err(map_err)?;
                sessions::record_idempotent_send(client_msg_id, &res);
                return Ok(res);
            }
            if let Ok(sid) = sessions::parse_orca_session_id(id) {
                auto_continue::notify_user_took_over(&sid);
            }
            let full_text = sessions::format_prompt_with_attachments(text, &attachments, false);
            if full_text.trim().is_empty() {
                return Err((400, "EMPTY_PROMPT".to_string()));
            }
            let op_id = orca_rpc::resolve_operation_id(client_msg_id);
            let res = sessions::send_orca_message(
                id,
                &full_text,
                agent,
                model,
                effort,
                &op_id,
            )
            .map_err(map_err)?;
            sessions::record_idempotent_send(client_msg_id, &res);
            if let Some(sid) = res.get("sessionId").and_then(|v| v.as_str()) {
                let ag = res
                    .get("agent")
                    .and_then(|v| v.as_str())
                    .unwrap_or("agent")
                    .to_string();
                let title = orca_rpc::truncate_clean(full_text.trim(), 70);
                let msg_id = res
                    .get("messageId")
                    .and_then(|v| v.as_str())
                    .map(str::to_string);
                notifications::watch_started_chat(sid.to_string(), ag, title, msg_id);
            }
            Ok(res)
        }
        "create_room" => {
            let participants: Vec<ParticipantSpec> = serde_json::from_value(
                args.get("participants").cloned().unwrap_or_else(|| json!([])),
            )
            .map_err(|e| (400, e.to_string()))?;
            let workspace = arg_str(args, "workspace").map(str::to_string);
            let prompt = arg_str(args, "prompt").unwrap_or("");
            let mode = arg_str(args, "mode").map(str::to_string);
            let auto_execute = arg_bool(args, "autoExecute").or_else(|| arg_bool(args, "auto_execute"));
            let attachments: Vec<String> = args
                .get("attachments")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default();
            let client_msg_id = arg_str(args, "clientMessageId")
                .or_else(|| arg_str(args, "client_message_id"));
            if let Some(hit) = sessions::check_idempotent_send(client_msg_id) {
                return Ok(hit);
            }
            let full_prompt = sessions::format_prompt_with_attachments(prompt, &attachments, false);
            if full_prompt.trim().is_empty() {
                return Err((400, "EMPTY_PROMPT".to_string()));
            }
            let res = rooms::create_room(participants, workspace, full_prompt, mode, auto_execute).map_err(map_err)?;
            sessions::record_idempotent_send(client_msg_id, &res);
            Ok(res)
        }
        "send_room_message" => {
            let room_id = arg_str(args, "roomId")
                .or_else(|| arg_str(args, "room_id"))
                .filter(|s| !s.is_empty())
                .ok_or_else(|| (400, "Missing roomId".to_string()))?;
            let text = arg_str(args, "text").unwrap_or("");
            let targets: Option<Vec<String>> = args
                .get("targetAgents")
                .or_else(|| args.get("target_agents"))
                .and_then(|v| serde_json::from_value(v.clone()).ok());
            let attachments: Vec<String> = args
                .get("attachments")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default();
            let client_msg_id = arg_str(args, "clientMessageId")
                .or_else(|| arg_str(args, "client_message_id"));
            if let Some(hit) = sessions::check_idempotent_send(client_msg_id) {
                return Ok(hit);
            }
            let full_text = sessions::format_prompt_with_attachments(text, &attachments, false);
            if full_text.trim().is_empty() {
                return Err((400, "EMPTY_PROMPT".to_string()));
            }
            let res = rooms::send_room_message(room_id, full_text, targets).map_err(map_err)?;
            sessions::record_idempotent_send(client_msg_id, &res);
            Ok(res)
        }
        "update_room_participant" => {
            let room_id = arg_str(args, "roomId")
                .or_else(|| arg_str(args, "room_id"))
                .ok_or_else(|| (400, "Missing roomId".to_string()))?;
            let action = req_str(args, "action")?;
            let agent = req_str(args, "agent")?;
            let model = arg_str(args, "model").map(str::to_string);
            let effort = arg_str(args, "effort").map(str::to_string);
            let active = arg_bool(args, "active");
            let role = arg_str(args, "role").map(str::to_string);
            rooms::update_room_participants(room_id, action, agent, model, effort, active, role)
                .map_err(map_err)
        }
        "set_room_mode" => {
            let room_id = arg_str(args, "roomId")
                .or_else(|| arg_str(args, "room_id"))
                .ok_or_else(|| (400, "Missing roomId".to_string()))?;
            let mode = arg_str(args, "mode");
            let auto_execute = arg_bool(args, "autoExecute").or_else(|| arg_bool(args, "auto_execute"));
            rooms::set_room_mode(room_id, mode, auto_execute).map_err(map_err)
        }
        "set_room_chain" => {
            let room_id = arg_str(args, "roomId")
                .or_else(|| arg_str(args, "room_id"))
                .ok_or_else(|| (400, "Missing roomId".to_string()))?;
            let enabled = arg_bool(args, "enabled").unwrap_or(false);
            let deputies: Vec<String> = args
                .get("deputies")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default();
            rooms::set_room_chain(room_id, enabled, deputies).map_err(map_err)
        }
        "room_discuss_round" => {
            let room_id = arg_str(args, "roomId")
                .or_else(|| arg_str(args, "room_id"))
                .ok_or_else(|| (400, "Missing roomId".to_string()))?;
            rooms::trigger_discuss_round(room_id).map_err(map_err)
        }
        "room_execute_lead" => {
            let room_id = arg_str(args, "roomId")
                .or_else(|| arg_str(args, "room_id"))
                .ok_or_else(|| (400, "Missing roomId".to_string()))?;
            rooms::trigger_execute_lead(room_id).map_err(map_err)
        }
        "room_review" => {
            let room_id = arg_str(args, "roomId")
                .or_else(|| arg_str(args, "room_id"))
                .ok_or_else(|| (400, "Missing roomId".to_string()))?;
            rooms::trigger_review(room_id).map_err(map_err)
        }
        "room_do_ideas" => {
            let room_id = arg_str(args, "roomId")
                .or_else(|| arg_str(args, "room_id"))
                .ok_or_else(|| (400, "Missing roomId".to_string()))?;
            let message_id = arg_str(args, "messageId")
                .or_else(|| arg_str(args, "message_id"))
                .ok_or_else(|| (400, "Missing messageId".to_string()))?;
            let picks: Vec<usize> = args
                .get("picks")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default();
            rooms::do_ideas(room_id, message_id, &picks).map_err(map_err)
        }
        "cancel_queued_message" => {
            let id = req_str(args, "id")?;
            let msg_id = arg_str(args, "msgId")
                .or_else(|| arg_str(args, "msg_id"))
                .ok_or_else(|| (400, "Missing msgId".to_string()))?;
            let sid = sessions::parse_orca_session_id(id).map_err(map_err)?;
            orca_rpc::delete_queued_message(&sid, msg_id).map_err(map_err)?;
            Ok(json!({ "ok": true }))
        }
        "send_queued_now" => {
            let id = req_str(args, "id")?;
            let msg_id = arg_str(args, "msgId")
                .or_else(|| arg_str(args, "msg_id"))
                .ok_or_else(|| (400, "Missing msgId".to_string()))?;
            let sid = sessions::parse_orca_session_id(id).map_err(map_err)?;
            orca_rpc::send_queued_now(&sid, msg_id).map_err(map_err)?;
            Ok(json!({ "ok": true }))
        }
        "promote_to_room" => {
            let orca_id = arg_str(args, "orcaId")
                .or_else(|| arg_str(args, "orca_id"))
                .ok_or_else(|| (400, "Missing orcaId".to_string()))?;
            let agent = req_str(args, "agent")?.to_string();
            let model = arg_str(args, "model").map(str::to_string);
            let effort = arg_str(args, "effort").map(str::to_string);
            rooms::promote_session_to_room(
                orca_id,
                ParticipantSpec {
                    agent,
                    model,
                    effort,
                    role: Some("advisor".to_string()),
                },
            )
            .map_err(map_err)
        }
        "cancel_chat" => {
            let id = req_str(args, "id")?;
            if id.starts_with("room:") {
                rooms::cancel_room(id).map_err(map_err)
            } else if crate::codex_direct::is_codex_chat_id(id) {
                auto_continue::notify_user_took_over(id);
                crate::codex_direct::cancel_direct_chat(id).map_err(map_err)
            } else {
                let sid = sessions::parse_orca_session_id(id).map_err(map_err)?;
                auto_continue::notify_user_took_over(&sid);
                let result = orca_rpc::stop_session(&sid).map_err(map_err)?;
                Ok(json!({ "ok": result.stopped, "dropped": result.dropped }))
            }
        }
        "set_session_pinned" => {
            let id = req_str(args, "id")?;
            let pinned = arg_bool(args, "pinned").unwrap_or(true);
            let pinned_sessions = prefs::set_session_pinned(id, pinned).map_err(map_err)?;
            Ok(json!({ "ok": true, "pinned": pinned, "pinnedSessions": pinned_sessions }))
        }
        "rename_chat" => {
            let id = req_str(args, "id")?;
            let title = req_str(args, "title")?;
            if id.starts_with("room:") {
                rooms::rename_room(id, title).map_err(map_err)
            } else {
                let sid = sessions::parse_orca_session_id(id).map_err(map_err)?;
                orca_rpc::rename_session(&sid, title).map_err(map_err)?;
                Ok(json!({ "ok": true }))
            }
        }
        "delete_room" => {
            let room_id = arg_str(args, "roomId")
                .or_else(|| arg_str(args, "room_id"))
                .ok_or_else(|| (400, "Missing roomId".to_string()))?;
            rooms::delete_room(room_id).map_err(map_err)
        }
        "respond_approval" => {
            let session_id = arg_str(args, "sessionId")
                .or_else(|| arg_str(args, "session_id"))
                .ok_or_else(|| (400, "Missing sessionId".to_string()))?;
            let item_id = arg_str(args, "itemId")
                .or_else(|| arg_str(args, "item_id"))
                .ok_or_else(|| (400, "Missing itemId".to_string()))?;
            let revision = args
                .get("revision")
                .and_then(|v| v.as_i64())
                .ok_or_else(|| (400, "Missing revision".to_string()))?;
            let option_id = arg_str(args, "optionId")
                .or_else(|| arg_str(args, "option_id"))
                .ok_or_else(|| (400, "Missing optionId".to_string()))?;
            orca_rpc::respond_to_approval(session_id, item_id, revision, option_id).map_err(map_err)?;
            Ok(json!({ "ok": true }))
        }
        "respond_question" => {
            let session_id = arg_str(args, "sessionId")
                .or_else(|| arg_str(args, "session_id"))
                .ok_or_else(|| (400, "Missing sessionId".to_string()))?;
            let item_id = arg_str(args, "itemId")
                .or_else(|| arg_str(args, "item_id"))
                .ok_or_else(|| (400, "Missing itemId".to_string()))?;
            let revision = args
                .get("revision")
                .and_then(|v| v.as_i64())
                .ok_or_else(|| (400, "Missing revision".to_string()))?;
            let option_id = arg_str(args, "optionId").or_else(|| arg_str(args, "option_id"));
            let answers = args.get("answers").cloned().filter(|v| !v.is_null());
            sessions::answer_question_or_fallback(session_id, item_id, revision, option_id, answers)
                .map_err(map_err)
        }
        "start_orca" => {
            let mode = arg_str(args, "mode")
                .map(str::to_string)
                .unwrap_or_else(|| prefs::get_prefs().orca_preferred_mode);
            orca_control::start_orca(&mode).map_err(map_err)
        }
        "stop_orca" => orca_control::stop_orca().map_err(map_err),
        "repair_and_optimize_orca" => {
            let repair_paths = arg_bool(args, "repairPaths")
                .or_else(|| arg_bool(args, "repair_paths"))
                .unwrap_or(false);
            let apply_low_ram = arg_bool(args, "applyLowRam")
                .or_else(|| arg_bool(args, "apply_low_ram"))
                .unwrap_or(false);
            orca_control::patch_orca_settings(repair_paths, apply_low_ram).map_err(map_err)
        }
        "save_auto_continue" => {
            let input_val = args.get("input").unwrap_or(args).clone();
            let input: AutoContinueInput =
                serde_json::from_value(input_val).map_err(|e| (400, e.to_string()))?;
            let saved = auto_continue::save_rule(input).map_err(map_err)?;
            serde_json::to_value(saved).map_err(|e| (500, e.to_string()))
        }
        "clear_auto_continue" => {
            let id = req_str(args, "id")?;
            auto_continue::clear_rule(id).map_err(map_err)
        }
        "voice_status" => Ok(hex_dictation::get_mobile_voice_status()),
        "read_visual" => {
            let kind = arg_str(args, "kind").unwrap_or("orca");
            let session_id = arg_str(args, "sessionId").or_else(|| arg_str(args, "session_id"));
            let file = arg_str(args, "file");
            let src = arg_str(args, "src");
            let theme = arg_str(args, "theme").unwrap_or("dark");
            let visual_id = arg_str(args, "id").unwrap_or("v");
            visuals::read_visual_json(kind, session_id, file, src, theme, visual_id)
                .map_err(|e| (404, e))
        }
        "read_chat_image" => {
            let session_id = arg_str(args, "sessionId").or_else(|| arg_str(args, "session_id"));
            let src = req_str(args, "src")?;
            let workspace_path = arg_str(args, "workspacePath").or_else(|| arg_str(args, "workspace_path"));
            visuals::read_chat_image_json(session_id, src, workspace_path).map_err(|e| (404, e))
        }
        "transcribe_audio" => {
            let b64 = req_str(args, "audioBase64")?;
            let ext = arg_str(args, "ext").unwrap_or("m4a");
            let lang = arg_str(args, "language");
            let audio_bytes = base64::engine::general_purpose::STANDARD
                .decode(b64.trim())
                .map_err(|_| (400, "INVALID_AUDIO_BASE64".to_string()))?;
            hex_dictation::transcribe_audio_bytes(&audio_bytes, ext, lang)
                .map_err(|e| (503, e))
        }
        "upload_attachment" => {
            let name = arg_str(args, "name").unwrap_or("attachment.bin");
            let b64 = arg_str(args, "dataBase64")
                .or_else(|| arg_str(args, "data_base64"))
                .filter(|s| !s.is_empty())
                .ok_or_else(|| (400, "Missing dataBase64".to_string()))?;
            sessions::save_attachment_base64(name, b64).map_err(map_err)
        }
        "get_session_files" => {
            let id = req_str(args, "id")?;
            sessions::get_session_files(id).map_err(map_err)
        }
        "read_session_file" => {
            let id = req_str(args, "id")?;
            let path = req_str(args, "path")?;
            sessions::read_session_file(id, path).map_err(|e| (404, e))
        }
        "get_workspaces" => {
            let force = arg_bool(args, "force").unwrap_or(false);
            Ok(crate::workspaces::list_workspaces(force))
        }
        "hide_workspace" => {
            let path = req_str(args, "path")?;
            prefs::hide_workspace(path).map_err(map_err)?;
            Ok(crate::workspaces::list_workspaces(true))
        }
        "unhide_workspace" => {
            let path = req_str(args, "path")?;
            prefs::unhide_workspace(path).map_err(map_err)?;
            Ok(crate::workspaces::list_workspaces(true))
        }
        "clear_hidden_workspaces" => {
            prefs::clear_hidden_workspaces().map_err(map_err)?;
            Ok(crate::workspaces::list_workspaces(true))
        }
        "set_workspace_sources" => {
            let mode = arg_str(args, "mode").unwrap_or("all");
            let agents: Vec<String> = args
                .get("agents")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default();
            prefs::set_workspace_sources(mode, agents).map_err(map_err)?;
            Ok(crate::workspaces::list_workspaces(true))
        }
        _ => Err((404, format!("Unknown command: {cmd}"))),
    }
}

fn list_folders(requested: Option<&str>) -> Value {
    let target = requested
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(paths::expand_workspace_path)
        .filter(|d| d.is_dir())
        .unwrap_or_else(paths::home_dir);

    let clean_target = paths::clean_windows_path(&target);
    let parent = clean_target
        .parent()
        .filter(|par| par.as_os_str() != clean_target.as_os_str())
        .map(|par| par.to_string_lossy().to_string());

    let mut folders: Vec<(String, String)> = std::fs::read_dir(&clean_target)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            if !path.is_dir() {
                return None;
            }
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with('.') || name.eq_ignore_ascii_case("node_modules") {
                return None;
            }
            Some((name, path.to_string_lossy().to_string()))
        })
        .collect();
    folders.sort_by(|a, b| a.0.to_ascii_lowercase().cmp(&b.0.to_ascii_lowercase()));
    folders.truncate(200);

    let drives: Vec<String> = (b'C'..=b'Z')
        .filter_map(|letter| {
            let root = format!("{}:\\", letter as char);
            Path::new(&root).is_dir().then_some(root)
        })
        .collect();

    json!({
        "current": clean_target.to_string_lossy().to_string(),
        "parent": parent,
        "home": paths::home_dir().to_string_lossy().to_string(),
        "recent": crate::workspaces::visible_recent_workspaces(),
        "drives": drives,
        "folders": folders.into_iter().map(|(name, path)| json!({ "name": name, "path": path })).collect::<Vec<_>>(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ip_allowlist_permits_lan_tailscale_and_loopback_only() {
        assert!(is_allowed_ip("127.0.0.1".parse().unwrap()));
        assert!(is_allowed_ip("192.168.1.42".parse().unwrap()));
        assert!(is_allowed_ip("10.0.0.5".parse().unwrap()));
        assert!(is_allowed_ip("172.16.4.9".parse().unwrap()));
        assert!(is_allowed_ip("100.64.0.1".parse().unwrap()));
        assert!(is_allowed_ip("100.127.255.254".parse().unwrap()));
        assert!(is_allowed_ip("::1".parse().unwrap()));
        assert!(is_allowed_ip("fd7a:115c:a1e0::1".parse().unwrap()));
        assert!(is_allowed_ip("::ffff:100.88.1.2".parse().unwrap()));

        // Public IPs must always be rejected
        assert!(!is_allowed_ip("8.8.8.8".parse().unwrap()));
        assert!(!is_allowed_ip("1.1.1.1".parse().unwrap()));
        assert!(!is_allowed_ip("172.32.0.1".parse().unwrap()));
        assert!(!is_allowed_ip("100.128.0.1".parse().unwrap()));
        assert!(!is_allowed_ip("2001:4860:4860::8888".parse().unwrap()));
        assert!(!is_allowed_ip("::ffff:8.8.8.8".parse().unwrap()));
    }

    #[test]
    fn pairing_code_is_single_use_and_revocation_invalidates_token() {
        state().pair_failures.lock().clear();
        let status = create_offer();
        let code = status["offer"]["code"].as_str().unwrap().to_string();
        assert_eq!(code.len(), 6);
        assert!(status["offer"]["qrSvg"].as_str().unwrap().contains("<svg"));

        let peer: IpAddr = "100.80.10.5".parse().unwrap();
        // Wrong code fails
        assert!(verify_and_consume_pair_code("000000", "Pixel", peer).is_err());

        // Correct code succeeds once
        let (dev_id, token) = verify_and_consume_pair_code(&code, "Pixel 7", peer).unwrap();
        assert_eq!(token.len(), 64);

        // Reusing the same code fails immediately
        assert!(verify_and_consume_pair_code(&code, "Other", peer).is_err());

        // Token authenticates properly
        assert_eq!(authenticate_bearer(&token, peer).as_deref(), Some(dev_id.as_str()));
        assert!(authenticate_bearer("wrong-token", peer).is_none());

        // Revoking removes access immediately
        revoke_device(&dev_id).unwrap();
        assert!(authenticate_bearer(&token, peer).is_none());
    }

    #[test]
    fn ipconfig_parser_skips_virtual_hyperv_and_wsl_adapters() {
        let sample = "\
Unknown adapter Tailscale:
   IPv4 Address. . . . . . . . . . . : 100.91.35.75
Ethernet adapter Ethernet:
   IPv4 Address. . . . . . . . . . . : 192.168.1.4
Ethernet adapter vEthernet (Default Switch):
   IPv4 Address. . . . . . . . . . . : 172.18.192.1
Ethernet adapter vEthernet (WSL (Hyper-V firewall)):
   IPv4 Address. . . . . . . . . . . : 172.29.48.1
Wireless LAN adapter Wi-Fi:
   IPv4 Address. . . . . . . . . . . : 192.168.1.25
";
        let ips = parse_lan_ips_from_ipconfig(sample, Some("100.91.35.75"));
        assert_eq!(ips, vec!["192.168.1.4".to_string(), "192.168.1.25".to_string()]);
    }

    #[test]
    fn list_folders_returns_current_and_drives() {
        let res = list_folders(None);
        assert!(res["current"].as_str().map_or(false, |s| !s.is_empty()));
        assert!(res["drives"].as_array().map_or(false, |a| !a.is_empty()));
    }
}
