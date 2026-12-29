//! Safe loader and renderer for inline interactive visuals (`::orca-visual{...}`,
//! `<agent-embed src="...">`) and local chat images for both desktop and mobile UIs.

use crate::orca_rpc;
use crate::paths;
use base64::Engine as _;
use percent_encoding::percent_decode_str;
use regex::Regex;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;

const MAX_HTML_BYTES: usize = 1024 * 1024; // 1 MiB (Orca spec is 512 KiB; allow headroom)
const MAX_IMAGE_BYTES: usize = 8 * 1024 * 1024; // 8 MiB per image
const MAX_TOTAL_IMAGE_BYTES: usize = 16 * 1024 * 1024; // 16 MiB total per visual
const MAX_IMAGES_PER_VISUAL: usize = 32;

pub const VISUAL_CSP: &str = "default-src 'none'; \
    script-src 'unsafe-inline' https://cdn.jsdelivr.net https://unpkg.com https://cdnjs.cloudflare.com https://esm.sh https://www.gstatic.com; \
    style-src 'unsafe-inline' https://cdn.jsdelivr.net https://unpkg.com https://cdnjs.cloudflare.com https://esm.sh https://fonts.googleapis.com https://www.gstatic.com; \
    img-src data: blob:; \
    font-src data: https://fonts.gstatic.com https://cdn.jsdelivr.net https://unpkg.com https://cdnjs.cloudflare.com; \
    connect-src 'none'; media-src 'none'; object-src 'none'; frame-src 'none'; form-action 'none'; base-uri 'none'";

/// Computes Orca's chat-scratch folder name: first 32 hex chars of SHA-256(sessionId).
pub fn scratch_folder_hash(session_id: &str) -> String {
    let digest = Sha256::digest(session_id.as_bytes());
    hex::encode(digest)[..32].to_string()
}

pub fn orca_chat_scratch_root() -> PathBuf {
    paths::roaming_app_data().join("orca").join("chat-scratch")
}

pub fn orca_session_scratch_dir(session_id: &str) -> PathBuf {
    orca_chat_scratch_root().join(scratch_folder_hash(session_id))
}

pub fn is_valid_visual_filename(name: &str) -> bool {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.len() > 255 {
        return false;
    }
    if !trimmed.to_ascii_lowercase().ends_with(".html") {
        return false;
    }
    if trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains("..")
        || trimmed.contains('\0')
        || trimmed.chars().any(|c| c.is_control())
    {
        return false;
    }
    let stem = trimmed.split('.').next().unwrap_or("").to_ascii_lowercase();
    if matches!(
        stem.as_str(),
        "" | "con"
            | "prn"
            | "aux"
            | "nul"
            | "com1"
            | "com2"
            | "com3"
            | "com4"
            | "com5"
            | "com6"
            | "com7"
            | "com8"
            | "com9"
            | "lpt1"
            | "lpt2"
            | "lpt3"
            | "lpt4"
            | "lpt5"
            | "lpt6"
            | "lpt7"
            | "lpt8"
            | "lpt9"
    ) {
        return false;
    }
    trimmed
        .chars()
        .all(|c| c.is_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

pub fn image_mime_for_path(path: &Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        "avif" => Some("image/avif"),
        "bmp" => Some("image/bmp"),
        "svg" => Some("image/svg+xml"),
        _ => None,
    }
}

pub fn decode_file_uri_or_path(raw: &str) -> PathBuf {
    let trimmed = raw.trim();
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("file://") {
        let rest = &trimmed[7..];
        let decoded = percent_decode_str(rest).decode_utf8_lossy().to_string();
        let cleaned = decoded.strip_prefix("localhost/").unwrap_or(&decoded);
        let bytes = cleaned.as_bytes();
        // `/C:/foo` -> `C:/foo`
        let win_path = if bytes.len() >= 3
            && bytes[0] == b'/'
            && bytes[1].is_ascii_alphabetic()
            && bytes[2] == b':'
        {
            &cleaned[1..]
        } else {
            cleaned
        };
        return PathBuf::from(win_path.replace('/', "\\"));
    }
    PathBuf::from(trimmed)
}

fn is_path_inside(candidate: &Path, root: &Path) -> bool {
    let Ok(canon_cand) = candidate.canonicalize() else {
        return false;
    };
    let Ok(canon_root) = root.canonicalize() else {
        return false;
    };
    canon_cand.starts_with(&canon_root)
}

fn safe_relative_join(base: &Path, rel: &str) -> Option<PathBuf> {
    let clean = rel.split(['?', '#']).next().unwrap_or(rel).trim();
    if clean.is_empty() {
        return None;
    }
    let p = Path::new(clean);
    if p.is_absolute() {
        return None;
    }
    for comp in p.components() {
        match comp {
            Component::Normal(_) | Component::CurDir => {}
            _ => return None,
        }
    }
    let joined = base.join(p);
    if is_path_inside(&joined, base) {
        Some(joined)
    } else {
        None
    }
}

fn read_bounded_utf8(path: &Path, max_bytes: usize) -> Result<String, String> {
    let meta = std::fs::metadata(path).map_err(|_| "VISUAL_NOT_FOUND".to_string())?;
    if !meta.is_file() {
        return Err("VISUAL_NOT_FOUND".to_string());
    }
    if meta.len() as usize > max_bytes {
        return Err("VISUAL_TOO_LARGE".to_string());
    }
    let bytes = std::fs::read(path).map_err(|e| format!("VISUAL_READ_ERROR: {e}"))?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn find_visual_across_scratch(file: &str) -> Option<(PathBuf, PathBuf)> {
    let root = orca_chat_scratch_root();
    let entries = std::fs::read_dir(&root).ok()?;
    let mut best: Option<(std::time::SystemTime, PathBuf, PathBuf)> = None;
    for entry in entries.flatten() {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let cand = dir.join(file);
        if cand.is_file() && is_path_inside(&cand, &dir) {
            let mtime = cand
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
            if best.as_ref().map_or(true, |(t, _, _)| mtime > *t) {
                best = Some((mtime, cand, dir));
            }
        }
    }
    best.map(|(_, f, d)| (f, d))
}

fn load_orca_visual_raw(
    session_id: Option<&str>,
    file: &str,
) -> Result<(String, Option<PathBuf>, Option<PathBuf>), String> {
    if !is_valid_visual_filename(file) {
        return Err("INVALID_VISUAL_FILE".to_string());
    }

    // 1. Direct lookup in this session's Orca chat-scratch folder (fast, works even when Orca is closed)
    if let Some(sid) = session_id.filter(|s| !s.trim().is_empty()) {
        let dir = orca_session_scratch_dir(sid.trim());
        let direct = dir.join(file);
        if direct.is_file() && is_path_inside(&direct, &dir) {
            let html = read_bounded_utf8(&direct, MAX_HTML_BYTES)?;
            return Ok((html, Some(dir), Some(direct)));
        }

        // 2. Ask live Orca RPC (handles forked session scratch inheritance chains)
        if let Ok(res) = orca_rpc::runtime_rpc(
            "agentSession.readVisual",
            json!({ "sessionId": sid.trim(), "file": file }),
            4_000,
        ) {
            if res.get("ok").and_then(|v| v.as_bool()) == Some(true) {
                if let Some(html) = res
                    .get("html")
                    .or_else(|| res.get("content"))
                    .and_then(|v| v.as_str())
                {
                    if html.len() <= MAX_HTML_BYTES {
                        return Ok((html.to_string(), Some(dir), None));
                    }
                }
            }
        }
    }

    // 3. Fallback search across chat-scratch folders for exact validated filename (e.g. legacy room messages)
    if let Some((found_file, found_dir)) = find_visual_across_scratch(file) {
        let html = read_bounded_utf8(&found_file, MAX_HTML_BYTES)?;
        return Ok((html, Some(found_dir), Some(found_file)));
    }

    Err("VISUAL_NOT_FOUND".to_string())
}

fn load_embed_visual_raw(src: &str) -> Result<(String, Option<PathBuf>, Option<PathBuf>), String> {
    let path = decode_file_uri_or_path(src);
    if path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.eq_ignore_ascii_case("html"))
        != Some(true)
    {
        return Err("INVALID_VISUAL_FILE".to_string());
    }
    let allowed_roots = [
        paths::home_dir()
            .join(".gemini")
            .join("antigravity")
            .join("brain"),
        orca_chat_scratch_root(),
    ];
    if !allowed_roots.iter().any(|r| is_path_inside(&path, r)) {
        return Err("VISUAL_PATH_DENIED".to_string());
    }
    let html = read_bounded_utf8(&path, MAX_HTML_BYTES)?;
    let parent = path.parent().map(Path::to_path_buf);
    Ok((html, parent, Some(path)))
}

fn resolve_local_image_path(
    raw_src: &str,
    scratch_dir: Option<&Path>,
    workspace_dir: Option<&Path>,
) -> Option<PathBuf> {
    let clean = raw_src.split(['?', '#']).next().unwrap_or(raw_src).trim();
    if clean.is_empty() {
        return None;
    }
    let lower = clean.to_ascii_lowercase();
    if lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("data:")
        || lower.starts_with("blob:")
        || lower.starts_with("javascript:")
        || lower.starts_with('#')
    {
        return None;
    }

    if lower.starts_with("file://")
        || (clean.len() >= 3
            && clean.as_bytes()[0].is_ascii_alphabetic()
            && clean.as_bytes()[1] == b':'
            && matches!(clean.as_bytes()[2], b'\\' | b'/'))
    {
        let decoded = decode_file_uri_or_path(clean);
        if decoded.is_file() && image_mime_for_path(&decoded).is_some() {
            return Some(decoded);
        }
        return None;
    }

    if let Some(dir) = scratch_dir {
        if let Some(joined) = safe_relative_join(dir, clean) {
            if joined.is_file() && image_mime_for_path(&joined).is_some() {
                return Some(joined);
            }
        }
    }
    if let Some(ws) = workspace_dir {
        if let Some(joined) = safe_relative_join(ws, clean) {
            if joined.is_file() && image_mime_for_path(&joined).is_some() {
                return Some(joined);
            }
        }
    }
    None
}

fn encode_image_data_url(path: &Path) -> Result<(String, &'static str, usize), String> {
    let mime = image_mime_for_path(path).ok_or_else(|| "UNSUPPORTED_IMAGE".to_string())?;
    let meta = std::fs::metadata(path).map_err(|_| "IMAGE_NOT_FOUND".to_string())?;
    if !meta.is_file() {
        return Err("IMAGE_NOT_FOUND".to_string());
    }
    let len = meta.len() as usize;
    if len > MAX_IMAGE_BYTES {
        return Err("IMAGE_TOO_LARGE".to_string());
    }
    let bytes = std::fs::read(path).map_err(|e| format!("IMAGE_READ_ERROR: {e}"))?;
    let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
    Ok((format!("data:{mime};base64,{b64}"), mime, bytes.len()))
}

fn inline_visual_images(html: &str, base_dir: Option<&Path>) -> String {
    static RE_ATTR: OnceLock<Regex> = OnceLock::new();
    static RE_CSS_URL: OnceLock<Regex> = OnceLock::new();
    static RE_FILE_URI: OnceLock<Regex> = OnceLock::new();

    let re_attr = RE_ATTR.get_or_init(|| {
        Regex::new(r#"(?i)\b(src|poster)\s*=\s*(?:"([^"]+)"|'([^']+)')"#).unwrap()
    });
    let re_css = RE_CSS_URL.get_or_init(|| {
        Regex::new(r#"(?i)url\(\s*(?:"([^"]+)"|'([^']+)'|([^)'"\s]+))\s*\)"#).unwrap()
    });
    let re_file = RE_FILE_URI.get_or_init(|| {
        Regex::new(r#"(?i)(?:"(file:///[^"]+)"|'(file:///[^']+)')"#).unwrap()
    });

    let mut cache: HashMap<String, String> = HashMap::new();
    let mut total_bytes: usize = 0;
    let mut image_count: usize = 0;

    let mut resolve_data = |raw: &str| -> Option<String> {
        if let Some(hit) = cache.get(raw) {
            return Some(hit.clone());
        }
        if image_count >= MAX_IMAGES_PER_VISUAL || total_bytes >= MAX_TOTAL_IMAGE_BYTES {
            return None;
        }
        let path = resolve_local_image_path(raw, base_dir, None)?;
        let (data_url, _, size) = encode_image_data_url(&path).ok()?;
        if total_bytes.saturating_add(size) > MAX_TOTAL_IMAGE_BYTES {
            return None;
        }
        total_bytes += size;
        image_count += 1;
        cache.insert(raw.to_string(), data_url.clone());
        Some(data_url)
    };

    let pass1 = re_attr.replace_all(html, |caps: &regex::Captures| {
        let attr = &caps[1];
        let quote = if caps.get(2).is_some() { '"' } else { '\'' };
        let val = caps
            .get(2)
            .or_else(|| caps.get(3))
            .map(|m| m.as_str())
            .unwrap_or("");
        if let Some(data_url) = resolve_data(val) {
            format!("{attr}={quote}{data_url}{quote}")
        } else {
            caps[0].to_string()
        }
    });

    let pass2 = re_css.replace_all(&pass1, |caps: &regex::Captures| {
        let val = caps
            .get(1)
            .or_else(|| caps.get(2))
            .or_else(|| caps.get(3))
            .map(|m| m.as_str())
            .unwrap_or("");
        if let Some(data_url) = resolve_data(val) {
            format!("url(\"{data_url}\")")
        } else {
            caps[0].to_string()
        }
    });

    let pass3 = re_file.replace_all(&pass2, |caps: &regex::Captures| {
        let (q, val) = if let Some(m) = caps.get(1) {
            ('"', m.as_str())
        } else if let Some(m) = caps.get(2) {
            ('\'', m.as_str())
        } else {
            return caps[0].to_string();
        };
        if let Some(data_url) = resolve_data(val) {
            format!("{q}{data_url}{q}")
        } else {
            caps[0].to_string()
        }
    });

    pass3.into_owned()
}

fn build_bridge_snippet(theme: &str, visual_id: &str, include_csp_meta: bool) -> String {
    let is_light = theme.eq_ignore_ascii_case("light");
    let theme_name = if is_light { "light" } else { "dark" };
    let safe_id = serde_json::to_string(visual_id).unwrap_or_else(|_| "\"\"".to_string());
    let csp_tag = if include_csp_meta {
        format!(r#"<meta http-equiv="Content-Security-Policy" content="{VISUAL_CSP}">"#)
    } else {
        String::new()
    };

    format!(
        r#"{csp_tag}
<style id="__orca_visual_theme">
:where(:root) {{
  --radius: 10px;
  --font-sans: "IBM Plex Sans Arabic", "Segoe UI", system-ui, -apple-system, sans-serif;
  --font-mono: Consolas, "Cascadia Mono", ui-monospace, monospace;
}}
:where(html[data-orca-theme="dark"]) {{
  color-scheme: dark;
  --background: #14171c;
  --content: #14171c;
  --sidebar: #14171b;
  --foreground: #edf0f2;
  --card: #1a1e23;
  --card-foreground: #edf0f2;
  --card-border: #2a3037;
  --popover: #1a1e23;
  --popover-foreground: #edf0f2;
  --primary: #edf0f2;
  --primary-foreground: #0e1013;
  --secondary: #22272d;
  --secondary-foreground: #edf0f2;
  --muted: #22272d;
  --muted-foreground: #9aa4ae;
  --placeholder: #87919b;
  --code-foreground: #edf0f2;
  --accent: #2c333c;
  --accent-foreground: #ffffff;
  --destructive: #ef5a4c;
  --destructive-foreground: #ffffff;
  --border: #2a3037;
  --input: #2a3037;
  --ring: #5b9dff;
  --link: #7db6f2;
  --success: #5fc08a;
  --warning: #e6ad4c;
  --error: #f07f73;
  --chart-1: #5b9dff;
  --chart-2: #5fc08a;
  --chart-3: #e6ad4c;
  --chart-4: #b39cf5;
  --chart-5: #ec9a74;
  --chart-6: #62cdb4;
}}
:where(html[data-orca-theme="light"]) {{
  color-scheme: light;
  --background: #ffffff;
  --content: #ffffff;
  --sidebar: #f1f3f3;
  --foreground: #15191d;
  --card: #f7f8f9;
  --card-foreground: #15191d;
  --card-border: #dde1e3;
  --popover: #ffffff;
  --popover-foreground: #15191d;
  --primary: #15191d;
  --primary-foreground: #ffffff;
  --secondary: #e8ebec;
  --secondary-foreground: #15191d;
  --muted: #e8ebec;
  --muted-foreground: #56606b;
  --placeholder: #66717b;
  --code-foreground: #15191d;
  --accent: #dde3e8;
  --accent-foreground: #15191d;
  --destructive: #d93a2c;
  --destructive-foreground: #ffffff;
  --border: #dde1e3;
  --input: #dde1e3;
  --ring: #1f6fe0;
  --link: #1f6fe0;
  --success: #1f7f4d;
  --warning: #8d5c00;
  --error: #b73227;
  --chart-1: #1f6fe0;
  --chart-2: #1f7f4d;
  --chart-3: #d98200;
  --chart-4: #6a45c9;
  --chart-5: #b4501f;
  --chart-6: #0d7a63;
}}
:where(html, body) {{
  margin: 0;
  padding: 0;
  background: var(--background);
  color: var(--foreground);
  font-family: var(--font-sans);
  overflow-x: auto;
}}
</style>
<script id="__orca_visual_bridge">
(function() {{
  var VID = {safe_id};
  function applyTheme(t) {{
    var mode = t === 'light' ? 'light' : 'dark';
    var root = document.documentElement;
    root.setAttribute('data-orca-theme', mode);
    root.classList.toggle('light', mode === 'light');
    root.classList.toggle('dark', mode === 'dark');
    try {{ window.dispatchEvent(new Event('themechange')); }} catch (e) {{}}
  }}
  applyTheme('{theme_name}');
  window.__orcaSetTheme = applyTheme;
  window.addEventListener('message', function(ev) {{
    if (ev && ev.data && ev.data.type === 'orca-theme') applyTheme(ev.data.theme);
  }});
  var lastH = 0;
  var raf = 0;
  function measure() {{
    raf = 0;
    var body = document.body;
    if (!body) return;
    var h = Math.ceil(Math.max(body.scrollHeight || 0, body.offsetHeight || 0));
    if (h < 40) h = Math.ceil(document.documentElement.scrollHeight || 0);
    if (h > 0 && Math.abs(h - lastH) >= 2) {{
      lastH = h;
      try {{
        if (window.parent && window.parent !== window) {{
          window.parent.postMessage({{ type: 'orca-visual-height', id: VID, height: h }}, '*');
        }}
      }} catch (e) {{}}
      try {{
        if (window.OrcaVisualBridge && typeof window.OrcaVisualBridge.onHeight === 'function') {{
          window.OrcaVisualBridge.onHeight(h);
        }}
      }} catch (e) {{}}
    }}
  }}
  function schedule() {{
    if (!raf) raf = requestAnimationFrame(measure);
  }}
  function startObserve() {{
    schedule();
    setTimeout(schedule, 80);
    setTimeout(schedule, 300);
    setTimeout(schedule, 900);
    if (typeof ResizeObserver !== 'undefined' && document.body) {{
      try {{ new ResizeObserver(schedule).observe(document.body); }} catch (e) {{}}
    }}
    if (typeof MutationObserver !== 'undefined' && document.body) {{
      try {{ new MutationObserver(schedule).observe(document.body, {{ childList: true, subtree: true, attributes: true }}); }} catch (e) {{}}
    }}
  }}
  if (document.readyState === 'loading') {{
    document.addEventListener('DOMContentLoaded', startObserve);
  }} else {{
    startObserve();
  }}
  window.addEventListener('load', schedule);
  window.addEventListener('resize', schedule);
}})();
</script>"#
    )
}

pub fn prepare_visual_html(
    raw_html: &str,
    theme: &str,
    visual_id: &str,
    include_csp_meta: bool,
) -> String {
    let snippet = build_bridge_snippet(theme, visual_id, include_csp_meta);
    static RE_HEAD: OnceLock<Regex> = OnceLock::new();
    let re_head = RE_HEAD.get_or_init(|| Regex::new(r"(?i)<head(\s[^>]*)?>").unwrap());
    if let Some(m) = re_head.find(raw_html) {
        let mut out = String::with_capacity(raw_html.len() + snippet.len() + 4);
        out.push_str(&raw_html[..m.end()]);
        out.push('\n');
        out.push_str(&snippet);
        out.push_str(&raw_html[m.end()..]);
        return out;
    }
    static RE_HTML: OnceLock<Regex> = OnceLock::new();
    let re_html = RE_HTML.get_or_init(|| Regex::new(r"(?i)<html(\s[^>]*)?>").unwrap());
    if let Some(m) = re_html.find(raw_html) {
        let mut out = String::with_capacity(raw_html.len() + snippet.len() + 20);
        out.push_str(&raw_html[..m.end()]);
        out.push_str("<head>");
        out.push_str(&snippet);
        out.push_str("</head>");
        out.push_str(&raw_html[m.end()..]);
        return out;
    }
    format!("<!DOCTYPE html><html><head><meta charset=\"utf-8\">{snippet}</head><body>{raw_html}</body></html>")
}

/// Loads and prepares an interactive visual document (either Orca `::orca-visual` or Antigravity `<agent-embed>`).
pub fn load_prepared_visual(
    kind: &str,
    session_id: Option<&str>,
    file: Option<&str>,
    src: Option<&str>,
    theme: &str,
    visual_id: &str,
    include_csp_meta: bool,
) -> Result<(String, Option<PathBuf>), String> {
    let (raw, base_dir, real_path) = match kind {
        "embed" => {
            let s = src
                .filter(|v| !v.trim().is_empty())
                .ok_or_else(|| "MISSING_VISUAL_SRC".to_string())?;
            load_embed_visual_raw(s)?
        }
        _ => {
            let f = file
                .filter(|v| !v.trim().is_empty())
                .ok_or_else(|| "MISSING_VISUAL_FILE".to_string())?;
            load_orca_visual_raw(session_id, f)?
        }
    };
    let with_images = inline_visual_images(&raw, base_dir.as_deref());
    let prepared = prepare_visual_html(&with_images, theme, visual_id, include_csp_meta);
    Ok((prepared, real_path))
}

/// JSON payload used by Tauri commands and the Mobile Bridge (`read_visual`).
pub fn read_visual_json(
    kind: &str,
    session_id: Option<&str>,
    file: Option<&str>,
    src: Option<&str>,
    theme: &str,
    visual_id: &str,
) -> Result<Value, String> {
    let (html, real_path) =
        load_prepared_visual(kind, session_id, file, src, theme, visual_id, true)?;
    Ok(json!({
        "ok": true,
        "html": html,
        "hasLocalFile": real_path.is_some(),
    }))
}

/// Resolves the saved HTML file path so the desktop UI can open it directly in the system browser.
pub fn resolve_visual_file_for_browser(
    kind: &str,
    session_id: Option<&str>,
    file: Option<&str>,
    src: Option<&str>,
) -> Result<PathBuf, String> {
    let (_, _, path) = match kind {
        "embed" => {
            let s = src
                .filter(|v| !v.trim().is_empty())
                .ok_or_else(|| "MISSING_VISUAL_SRC".to_string())?;
            load_embed_visual_raw(s)?
        }
        _ => {
            let f = file
                .filter(|v| !v.trim().is_empty())
                .ok_or_else(|| "MISSING_VISUAL_FILE".to_string())?;
            load_orca_visual_raw(session_id, f)?
        }
    };
    path.ok_or_else(|| "VISUAL_NOT_FOUND".to_string())
}

/// Reads a local image referenced inside a chat reply (markdown image or structured image block)
/// and returns a `data:<mime>;base64,...` URI for safe rendering on desktop and mobile.
pub fn read_chat_image_json(
    session_id: Option<&str>,
    src: &str,
    workspace_path: Option<&str>,
) -> Result<Value, String> {
    let scratch_dir = session_id
        .filter(|s| !s.trim().is_empty())
        .map(|s| orca_session_scratch_dir(s.trim()));
    let ws_dir = workspace_path
        .filter(|s| !s.trim().is_empty())
        .map(paths::expand_workspace_path);

    let Some(path) = resolve_local_image_path(src, scratch_dir.as_deref(), ws_dir.as_deref())
    else {
        return Err("IMAGE_NOT_FOUND".to_string());
    };
    let (data_url, mime, bytes) = encode_image_data_url(&path)?;
    Ok(json!({
        "ok": true,
        "dataUrl": data_url,
        "mime": mime,
        "bytes": bytes,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visual_filename_validation_blocks_traversal_and_reserved_names() {
        assert!(is_valid_visual_filename("mashwar-speed-gauge-v1.html"));
        assert!(is_valid_visual_filename("chart_2026.html"));
        assert!(!is_valid_visual_filename("../secret.html"));
        assert!(!is_valid_visual_filename("sub/page.html"));
        assert!(!is_valid_visual_filename("sub\\page.html"));
        assert!(!is_valid_visual_filename("script.js"));
        assert!(!is_valid_visual_filename("con.html"));
        assert!(!is_valid_visual_filename("nul.html"));
        assert!(!is_valid_visual_filename(""));
    }

    #[test]
    fn scratch_hash_matches_32_hex_chars() {
        let h = scratch_folder_hash("test-session-123");
        assert_eq!(h.len(), 32);
        assert!(h.chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn prepare_visual_html_injects_theme_and_resize_bridge() {
        let src = "<!DOCTYPE html><html><head><title>Test</title></head><body><div>Hi</div></body></html>";
        let out = prepare_visual_html(src, "light", "v-1", true);
        assert!(out.contains("Content-Security-Policy"));
        assert!(out.contains("orca-visual-height"));
        assert!(out.contains("applyTheme('light')"));
        assert!(out.contains("<div>Hi</div>"));
    }

    #[test]
    fn inline_images_replaces_relative_png_inside_scratch_dir() {
        let dir = std::env::temp_dir().join(format!("orca-vis-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let png = dir.join("dot.png");
        // Minimal 1x1 PNG header bytes
        std::fs::write(&png, b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR").unwrap();
        let html = r#"<img src="dot.png"><img src="../escape.png">"#;
        let out = inline_visual_images(html, Some(&dir));
        assert!(out.contains("data:image/png;base64,"));
        assert!(out.contains(r#"src="../escape.png""#));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
